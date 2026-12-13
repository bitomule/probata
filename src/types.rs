//! Second pass, once every file is read: resolves kinds (also across components,
//! as `<component>/<Name>`) and checks verbs, `across` values, types and literals.

use std::collections::{BTreeMap, BTreeSet};

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Tok, Token};
use crate::model::{Binding, Component, Extension, FactDef, Kind, Model};

pub const BUILTINS: &[&str] = &["Text", "Int", "Decimal", "Bool", "Size", "Duration", "Percent", "Time"];
const SIZE_UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB", "KiB", "MiB", "GiB", "TiB"];
const DURATION_UNITS: &[&str] = &["ms", "s", "min", "h", "d"];

#[derive(Debug, PartialEq)]
enum Type {
    Named(String),
    List(Box<Type>),
    Optional(Box<Type>),
}

fn parse_type(s: &str) -> Option<Type> {
    let s = s.trim();
    if let Some(inner) = s.strip_suffix('?') {
        return Some(Type::Optional(Box::new(parse_type(inner)?)));
    }
    if let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
        return Some(Type::List(Box::new(parse_type(inner)?)));
    }
    (!s.is_empty() && !s.contains([' ', '[', ']'])).then(|| Type::Named(s.to_string()))
}

#[derive(Debug)]
enum Value {
    Word(String),
    Str,
    List(Vec<Value>),
}

fn parse_value(tokens: &[Token]) -> Option<Value> {
    fn one(t: &[Token], i: &mut usize) -> Option<Value> {
        let tok = &t.get(*i)?.tok;
        *i += 1;
        match tok {
            Tok::Word(w) => Some(Value::Word(w.clone())),
            Tok::Str(_) => Some(Value::Str),
            Tok::Punct("[") => {
                let mut items = vec![];
                if t.get(*i).map(|x| &x.tok) == Some(&Tok::Punct("]")) {
                    *i += 1;
                    return Some(Value::List(items));
                }
                loop {
                    items.push(one(t, i)?);
                    match &t.get(*i)?.tok {
                        Tok::Punct(",") => *i += 1,
                        Tok::Punct("]") => {
                            *i += 1;
                            return Some(Value::List(items));
                        }
                        _ => return None,
                    }
                }
            }
            _ => None,
        }
    }
    let mut i = 0;
    let v = one(tokens, &mut i)?;
    (i == tokens.len()).then_some(v)
}

/// A unit of Size, Duration or Percent.
fn is_unit(u: &str) -> bool {
    SIZE_UNITS.contains(&u) || DURATION_UNITS.contains(&u) || u == "%"
}

/// `1.5GB` → ("1.5", "GB"); the number must be a plain non-negative decimal.
/// The type a literal says by itself: `"…"` Text, `true` Bool, `3` Int, `2.5` Decimal, `1GB` Size,
/// `15s` Duration, `10%` Percent, `09:58` Time, `[a, b]` a list of their common type. A bare word
/// (a kind value) says nothing: its kind must be written.
pub fn infer_type(tokens: &[Token]) -> Option<String> {
    fn one(v: &Value) -> Option<String> {
        match v {
            Value::Str => Some("Text".into()),
            Value::List(items) => {
                let types: Vec<String> = items.iter().map(one).collect::<Option<_>>()?;
                let first = types.first()?.clone();
                types.iter().all(|t| *t == first).then(|| format!("[{first}]"))
            }
            Value::Word(w) => {
                if w == "true" || w == "false" {
                    return Some("Bool".into());
                }
                if w.parse::<i64>().is_ok() {
                    return Some("Int".into());
                }
                if w.parse::<f64>().is_ok() && !w.contains(char::is_alphabetic) {
                    return Some("Decimal".into());
                }
                let p: Vec<&str> = w.split(':').collect();
                if p.len() == 2 && p.iter().all(|x| x.len() == 2 && x.chars().all(|c| c.is_ascii_digit())) {
                    return Some("Time".into());
                }
                let (_, unit) = split_unit(w)?;
                if SIZE_UNITS.contains(&unit) {
                    Some("Size".into())
                } else if DURATION_UNITS.contains(&unit) {
                    Some("Duration".into())
                } else if unit == "%" {
                    Some("Percent".into())
                } else {
                    None
                }
            }
        }
    }
    one(&parse_value(tokens)?)
}

fn split_unit(w: &str) -> Option<(&str, &str)> {
    let end = w.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (n, u) = w.split_at(end);
    let valid = !n.is_empty() && !n.starts_with('.') && !n.ends_with('.') && n.matches('.').count() <= 1;
    valid.then_some((n, u))
}

struct Ctx<'a> {
    model: &'a Model,
    comp: &'a Component,
    out: Vec<Diagnostic>,
}

impl<'a> Ctx<'a> {
    fn err(&mut self, file: &str, line: u32, code: &'static str, msg: String) {
        let mut d = Diagnostic::error(Pos { line, col: 1 }, code, msg);
        d.file = file.to_string();
        self.out.push(d);
    }

    /// `Name` in this component or `<component>/Name`.
    fn lookup<T>(&self, name: &str, get: impl Fn(&'a Component) -> &'a [T], id: impl Fn(&T) -> &str) -> Option<&'a T> {
        let (comp, local) = match name.split_once('/') {
            Some((c, n)) => (self.model.components.get(c)?, n),
            None => (self.comp, name),
        };
        get(comp).iter().find(|x| id(x) == local)
    }

    fn kind(&self, name: &str) -> Option<&'a Kind> {
        self.lookup(name, |c| &c.kinds, |k| &k.id)
    }

    fn known_kinds(&self) -> String {
        let mut names: Vec<String> = self.comp.kinds.iter().map(|k| k.id.clone()).collect();
        for c in self.model.components.values().filter(|c| c.id != self.comp.id) {
            names.extend(c.kinds.iter().map(|k| format!("{}/{}", c.id, k.id)));
        }
        if names.is_empty() { "none declared".into() } else { names.join(", ") }
    }

    fn check_type(&mut self, file: &str, line: u32, ty: &str) -> Option<Type> {
        let Some(t) = parse_type(ty) else {
            self.err(file, line, "P085", format!("`{ty}` is not a type: use a name, `[T]` or `T?`"));
            return None;
        };
        fn names(t: &Type) -> &str {
            match t {
                Type::Named(n) => n,
                Type::List(i) | Type::Optional(i) => names(i),
            }
        }
        let n = names(&t);
        if !BUILTINS.contains(&n) && self.kind(n).is_none() {
            self.err(
                file,
                line,
                "P085",
                format!("unknown type `{n}`: use {}, or a kind ({})", BUILTINS.join(", "), self.known_kinds()),
            );
            return None;
        }
        Some(t)
    }

    /// Why `v` is not a valid `t`, if it is not.
    fn mismatch(&self, t: &Type, v: &Value) -> Option<String> {
        match (t, v) {
            (Type::Optional(_), Value::Word(w)) if w == "none" => None,
            (Type::Optional(i), v) => self.mismatch(i, v),
            (Type::List(i), Value::List(items)) => items.iter().find_map(|x| self.mismatch(i, x)),
            (Type::List(_), _) => Some("expected a list like `[a, b]`".into()),
            (Type::Named(_), Value::List(_)) => Some("a list is not a single value".into()),
            (Type::Named(n), v) => {
                let w = match v {
                    Value::Str if n == "Text" => return None,
                    Value::Str => return Some(format!("a quoted text is not a {n}; only Text is quoted")),
                    Value::Word(w) => w.as_str(),
                    Value::List(_) => unreachable!(),
                };
                let ok = match n.as_str() {
                    "Text" => return Some("Text values are quoted: `\"…\"`".into()),
                    "Int" => w.parse::<i64>().is_ok(),
                    "Decimal" => w.parse::<f64>().is_ok() && !w.contains(char::is_alphabetic),
                    "Bool" => w == "true" || w == "false",
                    "Size" => split_unit(w).is_some_and(|(_, u)| SIZE_UNITS.contains(&u)),
                    "Duration" => split_unit(w).is_some_and(|(_, u)| DURATION_UNITS.contains(&u)),
                    "Percent" => split_unit(w).is_some_and(|(_, u)| u == "%"),
                    "Time" => {
                        let p: Vec<&str> = w.split(':').collect();
                        p.len() == 2
                            && p.iter().all(|x| x.len() == 2 && x.chars().all(|c| c.is_ascii_digit()))
                            && p[0].parse::<u32>().unwrap() < 24
                            && p[1].parse::<u32>().unwrap() < 60
                    }
                    other => match self.kind(other) {
                        Some(k) => {
                            return (!k.values.iter().any(|x| x == w))
                                .then(|| format!("`{w}` is not a {other} ({})", k.values.join(", ")));
                        }
                        None => return None, // an unknown type is reported where the type is read
                    },
                };
                (!ok).then(|| match n.as_str() {
                    "Size" => format!("`{w}` is not a Size: a number glued to {}, like `1.5GB`", SIZE_UNITS.join(", ")),
                    "Duration" => format!("`{w}` is not a Duration: a number glued to {}, like `15s`", DURATION_UNITS.join(", ")),
                    "Percent" => format!("`{w}` is not a Percent: like `10%`"),
                    "Time" => format!("`{w}` is not a Time: like `09:58`"),
                    _ => format!("`{w}` is not a {n}"),
                })
            }
        }
    }

    fn check_value(&mut self, file: &str, line: u32, name: &str, ty: &str, tokens: &[Token]) {
        let Some(t) = self.check_type(file, line, ty) else { return };
        if tokens.is_empty() {
            return;
        }
        match parse_value(tokens) {
            None => {
                let msg = match tokens {
                    [Token { tok: Tok::Word(n), .. }, Token { tok: Tok::Word(u), .. }]
                        if n.parse::<f64>().is_ok() && is_unit(u) =>
                    {
                        format!("`{name}`: write `{n}{u}` without a space; a unit is glued to its number")
                    }
                    _ => format!("`{name}` has a value that is not a literal or a list `[a, b]`"),
                };
                self.err(file, line, "P086", msg)
            }
            Some(v) => {
                if let Some(why) = self.mismatch(&t, &v) {
                    self.err(file, line, "P086", format!("`{name}: {ty}`: {why}"));
                }
            }
        }
    }
}

/// `[[component/rule]]`-style references inside an explanation text.
pub fn text_refs(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else { break };
        out.push(after[..close].trim().to_string());
        rest = &after[close + 2..];
    }
    out
}

/// Every explanation text of a component, with the line to report it at.
fn explanations(comp: &Component) -> Vec<(&str, &str, u32)> {
    let mut out: Vec<(&str, &str, u32)> = vec![];
    for t in &comp.terms {
        out.push((&t.says, &t.loc.file, t.loc.line));
    }
    for e in &comp.extensions {
        if let Some(s) = &e.says {
            out.push((s, &e.loc.file, e.loc.line));
        }
    }
    for d in comp.decisions.iter().filter(|d| !d.adr) {
        // ADR bodies are opaque Markdown, including code samples with [[brackets]].
        let (f, l) = (d.loc.file.as_str(), d.loc.line);
        out.extend([d.says.as_str(), d.because.as_str()].into_iter().chain(d.considered.iter().map(String::as_str)).map(|t| (t, f, l)));
    }
    for r in &comp.rules {
        let (f, l) = (r.loc.file.as_str(), r.loc.line);
        out.extend(r.trigger.iter().map(|t| (t.text.as_str(), f, l)));
        out.extend(r.does.iter().map(|d| (d.as_str(), f, l)));
        out.extend(r.says.iter().map(|d| (d.as_str(), f, l)));
        out.extend(r.because.iter().map(|d| (d.as_str(), f, l)));
        for c in &r.cases {
            out.extend(c.trigger.iter().map(|t| (t.text.as_str(), f, c.loc.line)));
        }
        for e in &r.examples {
            for b in e.given.iter().chain(&e.expect) {
                if let Binding::Prose { text } = b {
                    out.push((text, f, e.loc.line));
                }
            }
            out.extend(e.on.iter().map(|o| (o.as_str(), f, e.loc.line)));
        }
        if let Some(j) = &r.judged {
            out.extend(j.criteria.iter().map(|c| (c.as_str(), f, l)));
        }
    }
    out
}

/// Resolves a reference from `comp`: `id`, `rule/part`, `Machine/event`, `component/id`,
/// `component/rule/part` or `component/Machine/event`. Returns the full reference.
pub fn resolve_ref(model: &Model, comp: &Component, r: &str) -> Result<String, String> {
    let parts: Vec<&str> = r.split('/').collect();
    let (c, rest): (&Component, &[&str]) = match parts.as_slice() {
        [first, tail @ ..] if !tail.is_empty() && model.components.contains_key(*first) => (&model.components[*first], tail),
        _ => (comp, &parts[..]),
    };
    let found = match rest {
        [id] => {
            c.terms.iter().any(|x| x.id == *id)
                || c.kinds.iter().any(|x| x.id == *id)
                || c.rules.iter().any(|x| x.id == *id)
                || c.machines.iter().any(|x| x.id == *id)
                || c.extensions.iter().any(|x| x.id == *id)
                || c.decisions.iter().any(|x| x.id == *id)
        }
        [owner, part] => {
            c.rules.iter().find(|x| x.id == *owner).is_some_and(|rl| {
                rl.cases.iter().any(|x| x.id == *part) || rl.examples.iter().any(|x| x.id == *part)
            }) || c.machines.iter().find(|m| m.id == *owner).is_some_and(|m| m.transitions.iter().any(|t| t.event == *part))
        }
        _ => false,
    };
    if found { Ok(format!("{}/{}", c.id, rest.join("/"))) } else { Err(format!("`[[{r}]]` names nothing declared in `{}`", c.id)) }
}

/// Names (`comp/Name`) this component cites from other components, with where.
fn cross_refs(comp: &Component) -> Vec<(String, String, u32)> {
    fn type_names(t: &Type, out: &mut Vec<String>) {
        match t {
            Type::Named(n) => out.push(n.clone()),
            Type::List(i) | Type::Optional(i) => type_names(i, out),
        }
    }
    let mut refs: Vec<(String, String, u32)> = vec![];
    let add_type = |ty: &str, file: &str, line: u32, refs: &mut Vec<(String, String, u32)>| {
        if let Some(t) = parse_type(ty) {
            let mut names = vec![];
            type_names(&t, &mut names);
            refs.extend(names.into_iter().map(|n| (n, file.to_string(), line)));
        }
    };
    for r in &comp.rules {
        if let Some(k) = &r.decides {
            refs.push((k.clone(), r.loc.file.clone(), r.decides_line));
        }
        for a in r.judged.iter().flat_map(|j| &j.across) {
            refs.push((a.kind.clone(), r.loc.file.clone(), a.line));
        }
        for b in r.examples.iter().flat_map(|e| e.given.iter().chain(&e.expect)) {
            if let Binding::Typed { ty, line, .. } = b {
                add_type(ty, &r.loc.file, *line, &mut refs);
            }
        }
    }
    for u in &comp.uses {
        refs.push((u.component.clone(), u.loc.file.clone(), u.loc.line));
    }
    // `[[other/rule]]` in texts depends on `other` too (a local `[[rule/case]]` does not).
    for (text, file, line) in explanations(comp) {
        for r in text_refs(text) {
            let first = r.split('/').next().unwrap_or_default();
            let local = comp.rules.iter().any(|x| x.id == first) || comp.machines.iter().any(|x| x.id == first);
            if !local {
                refs.push((r, file.to_string(), line));
            }
        }
    }
    refs.retain(|(n, _, _)| n.contains('/'));
    refs
}

/// The extension a `uses` names: local, or `component/extension`.
pub fn find_extension<'a>(model: &'a Model, comp: &'a Component, name: &str) -> Option<(&'a Component, &'a Extension)> {
    let (c, local) = match name.split_once('/') {
        Some((c, n)) => (model.components.get(c)?, n),
        None => (comp, name),
    };
    c.extensions.iter().find(|e| e.id == local).map(|e| (c, e))
}

fn check_extension_uses(model: &Model, comp: &Component, out: &mut Vec<Diagnostic>) {
    let err = |out: &mut Vec<Diagnostic>, file: &str, line: u32, code: &'static str, msg: String| {
        let mut d = Diagnostic::error(Pos { line, col: 1 }, code, msg);
        d.file = file.to_string();
        out.push(d);
    };
    let mut used = vec![];
    for u in &comp.uses {
        match find_extension(model, comp, &u.component) {
            Some(x) => used.push(x),
            None => {
                let known: Vec<String> = model
                    .components
                    .values()
                    .flat_map(|c| c.extensions.iter().map(move |e| if c.id == comp.id { e.id.clone() } else { format!("{}/{}", c.id, e.id) }))
                    .collect();
                let known = if known.is_empty() { "none declared".to_string() } else { known.join(", ") };
                err(out, &u.loc.file, u.loc.line, "P103", format!("there is no extension `{}` (known: {known})", u.component));
            }
        }
    }
    for r in &comp.rules {
        for f in &r.facts {
            let defs: Vec<(&Component, &Extension, &FactDef)> = used
                .iter()
                .flat_map(|(c, e)| e.facts.iter().filter(|d| d.name == f.name).map(move |d| (*c, *e, d)))
                .collect();
            let (ext_comp, ext, def) = match defs.as_slice() {
                [one] => *one,
                [] => {
                    let names: Vec<String> = used.iter().flat_map(|(_, e)| e.facts.iter().map(|d| d.name.clone())).collect();
                    let hint = if names.is_empty() {
                        "this component uses no extension (`uses <extension>;`)".to_string()
                    } else {
                        format!("facts from the extensions it uses: {}", names.join(", "))
                    };
                    err(out, &r.loc.file, f.line, "P101", format!("`{}` is not a rule fact here: {hint}", f.name));
                    continue;
                }
                many => {
                    let exts: Vec<&str> = many.iter().map(|(_, e, _)| e.id.as_str()).collect();
                    err(out, &r.loc.file, f.line, "P101", format!("`{}` is declared by several extensions used here: {}", f.name, exts.join(", ")));
                    continue;
                }
            };
            let mut cx = Ctx { model, comp: ext_comp, out: vec![] };
            let mut seen = vec![];
            for a in &f.args {
                if seen.contains(&a.name) {
                    err(out, &r.loc.file, f.line, "P102", format!("`{}` is given twice", a.name));
                }
                seen.push(a.name.clone());
                match def.fields.iter().find(|fl| fl.name == a.name) {
                    Some(fl) => cx.check_value(&r.loc.file, f.line, &a.name, &fl.ty, &a.tokens),
                    None => {
                        let fields: Vec<&str> = def.fields.iter().map(|x| x.name.as_str()).collect();
                        err(out, &r.loc.file, f.line, "P102", format!("`{}` has no field `{}` (fields of `{}/{}`: {})", f.name, a.name, ext.id, def.name, fields.join(", ")));
                    }
                }
            }
            for fl in &def.fields {
                let optional = fl.ty.trim().ends_with('?') || fl.default.is_some();
                if !optional && !f.args.iter().any(|a| a.name == fl.name) {
                    err(out, &r.loc.file, f.line, "P102", format!("`{}` needs `{}: {}`", f.name, fl.name, fl.ty));
                }
            }
            out.extend(cx.out);
        }
    }
}

fn check_dependencies(model: &Model, comp: &Component, out: &mut Vec<Diagnostic>) {
    let mut err = |file: &str, line: u32, code: &'static str, msg: String, warn: bool| {
        let pos = Pos { line, col: 1 };
        let mut d = if warn { Diagnostic::warning(pos, code, msg) } else { Diagnostic::error(pos, code, msg) };
        d.file = file.to_string();
        out.push(d);
    };
    for d in &comp.depends {
        if !model.components.contains_key(&d.component) {
            let known: Vec<&str> = model.components.keys().map(String::as_str).filter(|c| *c != comp.id).collect();
            err(&d.loc.file, d.loc.line, "P092", format!("there is no component `{}` (known: {})", d.component, known.join(", ")), false);
        }
    }
    let mut refs = cross_refs(comp);
    // `rests on other/decision` and `superseded by other/decision` need
    // `depends on other` (one naming no component is reported by its own check).
    let known = |l: &&crate::model::Link| l.path.split('/').next().is_some_and(|c| model.components.contains_key(c));
    for r in &comp.rules {
        for l in r.rests_on.iter().filter(known) {
            refs.push((l.path.clone(), r.loc.file.clone(), l.line));
        }
    }
    for d in &comp.decisions {
        // An inferred reverse edge places no new dependency on the old file.
        let me = format!("{}/{}", comp.id, d.id);
        let explicit = d.superseded_by.iter().filter(|l| !derived_link(model, &me, &l.path));
        for l in d.supersedes.iter().chain(explicit).filter(known) {
            refs.push((l.path.clone(), d.loc.file.clone(), l.line));
        }
    }
    for (name, file, line) in &refs {
        let other = name.split('/').next().unwrap_or_default();
        if other != comp.id && !comp.depends.iter().any(|d| d.component == other) {
            err(file, *line, "P091", format!("`{name}` belongs to `{other}`: add `depends on {other};` to `{}`", comp.id), false);
        }
    }
    for d in &comp.depends {
        let used = refs.iter().any(|(n, _, _)| n.split('/').next() == Some(d.component.as_str()));
        if !used && model.components.contains_key(&d.component) {
            err(&d.loc.file, d.loc.line, "W106", format!("`depends on {}` is never used: nothing here cites it", d.component), true);
        }
    }
}

/// The decision a `rests on` or `superseded by` names, if it names one.
pub fn find_decision<'a>(model: &'a Model, reference: &str) -> Option<&'a crate::model::Decision> {
    let [c, d] = reference.split('/').collect::<Vec<_>>()[..] else { return None };
    model.components.get(c)?.decisions.iter().find(|x| x.id == d)
}

/// Resolve append-only replacements after all files have loaded. Store immediate
/// successors, so a client can follow the whole history without editing old ADRs.
pub fn resolve_adrs(model: &mut Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    let mut successors = BTreeMap::new();
    for comp in model.components.values() {
        for d in &comp.decisions {
            let Some(link) = &d.supersedes else { continue };
            let me = format!("{}/{}", comp.id, d.id);
            let mut reject = |msg: String| {
                let mut error = Diagnostic::error(Pos { line: link.line, col: 1 }, "P095", msg);
                error.file = d.loc.file.clone();
                out.push(error);
            };
            let old = &link.path;
            match find_decision(model, old) {
                None => reject(format!("ADR `{me}` supersedes unknown decision `{old}`")),
                Some(_) if *old == me => reject(format!("ADR `{me}` cannot supersede itself")),
                Some(prior) if prior.status == "rejected" || prior.status == "superseded" => {
                    reject(format!("ADR `{me}` cannot supersede `{old}` because it is already {}", prior.status));
                }
                Some(_) => {
                    if let Some(first) = successors.get(old) {
                        reject(format!("ADR `{me}` conflicts with `{first}`: both replace `{old}`"));
                    } else {
                        successors.insert(old.clone(), me);
                    }
                }
            }
        }
    }
    let mut visited = BTreeSet::new();
    for start in successors.keys() {
        let mut current = start;
        let mut chain = BTreeSet::new();
        while let Some(next) = successors.get(current) {
            if !chain.insert(current) {
                let d = find_decision(model, current).unwrap();
                let mut error = Diagnostic::error(Pos { line: d.loc.line, col: 1 }, "P095",
                    format!("cyclic ADR replacement at `{current}`"));
                error.file = d.loc.file.clone();
                out.push(error);
                break;
            }
            if !visited.insert(current) {
                break;
            }
            current = next;
        }
    }
    for comp in model.components.values_mut() {
        for d in &mut comp.decisions {
            if let Some(path) = successors.remove(&format!("{}/{}", comp.id, d.id)) {
                d.status = "superseded".into();
                d.superseded_by = Some(crate::model::Link { path, line: d.loc.line });
            }
        }
    }
    out
}

fn derived_link(model: &Model, prior: &str, target: &str) -> bool {
    find_decision(model, target).and_then(|next| next.supersedes.as_ref())
        .is_some_and(|link| link.path == prior)
}

/// Classic replacements must stand unless retired later by an append-only ADR.
/// A rule can only rest on a standing decision (P096 and P097).
/// W109: a decision that stands and that no rule rests on or cites.
fn check_decisions(model: &Model, out: &mut Vec<Diagnostic>) {
    let diag = |out: &mut Vec<Diagnostic>, file: &str, line: u32, code: &'static str, msg: String, warn: bool| {
        let pos = Pos { line, col: 1 };
        let mut d = if warn { Diagnostic::warning(pos, code, msg) } else { Diagnostic::error(pos, code, msg) };
        d.file = file.to_string();
        out.push(d);
    };
    let mut cited: BTreeSet<String> = BTreeSet::new();
    for comp in model.components.values() {
        for (text, _, _) in explanations(comp) {
            cited.extend(text_refs(text).iter().filter_map(|r| resolve_ref(model, comp, r).ok()));
        }
        for d in &comp.decisions {
            let me = format!("{}/{}", comp.id, d.id);
            let Some(l) = &d.superseded_by else { continue };
            if derived_link(model, &me, &l.path) {
                continue;
            }
            match find_decision(model, &l.path) {
                _ if l.path == me => diag(out, &d.loc.file, l.line, "P095", format!("decision `{}` cannot be superseded by itself", d.id), false),
                None => diag(out, &d.loc.file, l.line, "P095", format!("`superseded by {}` names no decision", l.path), false),
                Some(n) if n.superseded_by.as_ref().is_some_and(|link| derived_link(model, &l.path, &link.path)) => {}
                Some(n) if n.status == "superseded" || n.status == "rejected" => diag(
                    out,
                    &d.loc.file,
                    l.line,
                    "P095",
                    format!("`{}` replaces `{}` but is {} itself: name the decision that stands now", l.path, d.id, n.status),
                    false,
                ),
                Some(_) => {}
            }
        }
        for r in &comp.rules {
            for l in &r.rests_on {
                cited.insert(l.path.clone());
                match find_decision(model, &l.path) {
                    None => diag(out, &r.loc.file, l.line, "P096", format!("`rests on {}` names no decision", l.path), false),
                    Some(d) if d.status == "rejected" || d.status == "superseded" => {
                        let instead = d.superseded_by.as_ref().map(|s| format!(": rest on `{}` instead", s.path)).unwrap_or_default();
                        diag(out, &r.loc.file, l.line, "P097", format!("rule `{}` rests on `{}`, which is {}{instead}", r.id, l.path, d.status), false)
                    }
                    Some(_) => {}
                }
            }
        }
    }
    for comp in model.components.values() {
        for d in comp.decisions.iter().filter(|d| d.status == "proposed" || d.status == "accepted") {
            if !d.adr && !cited.contains(&format!("{}/{}", comp.id, d.id)) {
                diag(out, &d.loc.file, d.loc.line, "W109", format!("decision `{}` is {} but no rule rests on it: add `rests on {};` to the rules it explains, or drop it", d.id, d.status, d.id), true);
            }
        }
    }
}

pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    check_decisions(model, &mut out);
    for comp in model.components.values() {
        check_dependencies(model, comp, &mut out);
        check_extension_uses(model, comp, &mut out);
        for (text, file, line) in explanations(comp) {
            for r in text_refs(text) {
                if let Err(msg) = resolve_ref(model, comp, &r) {
                    let mut d = Diagnostic::error(Pos { line, col: 1 }, "P093", msg);
                    d.file = file.to_string();
                    out.push(d);
                }
            }
        }
        // An extension's own field types and defaults.
        for e in &comp.extensions {
            let mut cx = Ctx { model, comp, out: vec![] };
            for d in &e.facts {
                for f in &d.fields {
                    cx.check_value(&e.loc.file, f.line, &f.name, &f.ty, &f.default_tokens);
                }
            }
            out.extend(cx.out);
        }
        let mut cx = Ctx { model, comp, out: vec![] };
        for r in &comp.rules {
            let file = r.loc.file.as_str();
            if let Some(kname) = &r.decides {
                match cx.kind(kname) {
                    None => {
                        let known = cx.known_kinds();
                        cx.err(file, r.decides_line, "P082", format!("unknown kind `{kname}` (known: {known})"));
                    }
                    Some(k) => {
                        let outcomes = r.cases.iter().filter_map(|c| c.outcome.as_ref()).chain(r.otherwise.as_ref());
                        for o in outcomes {
                            if !k.values.contains(&o.verb) {
                                let msg = format!("`{}` is not a {kname} ({})", o.verb, k.values.join(", "));
                                cx.err(file, o.line, "P083", msg);
                            }
                        }
                    }
                }
            }
            if let Some(j) = &r.judged {
                let mut seen = vec![];
                for a in &j.across {
                    if seen.contains(&a.kind) {
                        cx.err(file, a.line, "P084", format!("`across {}` is listed twice", a.kind));
                    }
                    seen.push(a.kind.clone());
                    match cx.kind(&a.kind) {
                        None => {
                            let known = cx.known_kinds();
                            cx.err(file, a.line, "P082", format!("unknown kind `{}` (known: {known})", a.kind));
                        }
                        Some(k) => {
                            for v in &a.values {
                                if !k.values.contains(v) {
                                    cx.err(file, a.line, "P083", format!("`{v}` is not a {} ({})", a.kind, k.values.join(", ")));
                                }
                            }
                        }
                    }
                    let local = a.kind.rsplit('/').next().unwrap_or(&a.kind);
                    let slot = format!("{{{local}}}");
                    if !j.evidence.is_empty() && !j.evidence.iter().any(|e| e.contains(&slot)) {
                        cx.err(
                            file,
                            a.line,
                            "P087",
                            format!("`across {}` needs a capture per value, so an `evidence` path must say where each goes: `{slot}`, like `evidence \"captures/name-{slot}.png\";`", a.kind),
                        );
                    }
                }
            }
            for ex in &r.examples {
                for b in ex.given.iter().chain(&ex.expect) {
                    if let Binding::Typed { name, ty, value_tokens, line, .. } = b {
                        cx.check_value(file, *line, name, ty, value_tokens);
                    }
                }
            }
        }
        out.extend(cx.out);
    }
    out.extend(unused(model));
    out
}

/// Terms nothing cites and kind values no rule decides: things a reader is asked to learn that
/// no rule, test or judge uses.
fn unused(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    let mut cited: BTreeSet<String> = BTreeSet::new();
    // A kind used as a type or `across` is a domain: all its values are in play.
    let mut domains: BTreeSet<String> = BTreeSet::new();
    let mut decided: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let full = |comp: &Component, name: &str| if name.contains('/') { name.to_string() } else { format!("{}/{name}", comp.id) };
    for comp in model.components.values() {
        for (text, _, _) in explanations(comp) {
            cited.extend(text_refs(text).iter().filter_map(|r| resolve_ref(model, comp, r).ok()));
        }
        let mut types: Vec<String> = vec![];
        for e in &comp.extensions {
            types.extend(e.facts.iter().flat_map(|d| d.fields.iter().map(|f| f.ty.clone())));
        }
        for r in &comp.rules {
            if let Some(k) = &r.decides {
                let verbs = r.cases.iter().filter_map(|c| c.outcome.as_ref()).chain(r.otherwise.as_ref()).map(|o| o.verb.clone());
                decided.entry(full(comp, k)).or_default().extend(verbs);
            }
            for a in r.judged.iter().flat_map(|j| &j.across) {
                domains.insert(full(comp, &a.kind));
            }
            for b in r.examples.iter().flat_map(|e| e.given.iter().chain(&e.expect)) {
                if let Binding::Typed { ty, .. } = b {
                    types.push(ty.clone());
                }
            }
        }
        for ty in types {
            let name = ty.trim_start_matches('[').trim_end_matches([']', '?']);
            domains.insert(full(comp, name));
        }
    }
    let warn = |out: &mut Vec<Diagnostic>, file: &str, line: u32, code: &'static str, msg: String| {
        let mut d = Diagnostic::warning(Pos { line, col: 1 }, code, msg);
        d.file = file.to_string();
        out.push(d);
    };
    for comp in model.components.values() {
        for t in &comp.terms {
            if !cited.contains(&format!("{}/{}", comp.id, t.id)) {
                warn(&mut out, &t.loc.file, t.loc.line, "W107", format!("term `{}` is cited by no `[[{}]]`: say where it applies, or drop it", t.id, t.id));
            }
        }
        for k in &comp.kinds {
            let name = format!("{}/{}", comp.id, k.id);
            if domains.contains(&name) {
                continue;
            }
            match decided.get(&name) {
                None => warn(&mut out, &k.loc.file, k.loc.line, "W108", format!("kind `{}` is used by nothing: no rule decides it, and no example, fact or `across` takes it", k.id)),
                Some(used) => {
                    let idle: Vec<&String> = k.values.iter().filter(|v| !used.contains(*v)).collect();
                    if !idle.is_empty() {
                        let list = idle.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(", ");
                        warn(&mut out, &k.loc.file, k.loc.line, "W108", format!("kind `{}`: no rule decides {list}", k.id));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_in_text_are_checked() {
        let src = "component veto;\n\nkind Verdict {\n  refuse;\n  allow;\n}\n\nrule never {\n  does \"refuse\";\n  decides Verdict;\n  case disk-walk {\n    when \"walks the disk\";\n    refuse \"No.\";\n  }\n  otherwise allow;\n}\n\nrule monitor {\n  does \"refuse like [[never/disk-walk]] and [[veto/never]], not like [[never/nope]]\";\n}\n";
        let (_, diags) = crate::analyze(&[("v.probata".into(), src.into())]);
        let msgs: Vec<String> = diags.iter().map(|d| format!("{}: {}", d.code, d.message)).collect();
        assert_eq!(msgs, ["P093: `[[never/nope]]` names nothing declared in `veto`"], "{msgs:?}");
    }

    #[test]
    fn unit_advice_only_for_known_units() {
        let src = "component x;\n\nrule r {\n  does \"r\";\n  example e {\n    given a: Size = 1 GB;\n    given b: Int = 1 2;\n    expect \"done\";\n  }\n}\n";
        let (_, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        let msgs: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            msgs,
            ["`a`: write `1GB` without a space; a unit is glued to its number", "`b` has a value that is not a literal or a list `[a, b]`"]
        );
    }

    #[test]
    fn units() {
        assert_eq!(split_unit("1.5GB"), Some(("1.5", "GB")));
        assert_eq!(split_unit("10%"), Some(("10", "%")));
        assert_eq!(split_unit("GB"), None);
        assert_eq!(split_unit(".5GB"), None);
    }

    #[test]
    fn types() {
        assert_eq!(parse_type("[[Size]]"), Some(Type::List(Box::new(Type::List(Box::new(Type::Named("Size".into())))))));
        assert_eq!(parse_type("Plan?"), Some(Type::Optional(Box::new(Type::Named("Plan".into())))));
    }

    fn diags(src: &str) -> Vec<String> {
        let (_, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        diags.iter().map(|d| format!("{}@{}: {}", d.code, d.pos.line, d.message)).collect()
    }

    #[test]
    fn across_needs_its_place_in_an_evidence_path() {
        let judged = |evidence: &str| {
            format!("component x;\n\nkind Lang {{\n  es;\n  it;\n}}\n\nrule r {{\n  says \"r\";\n  judged by capture;\n  evidence {evidence};\n  across Lang;\n  criteria {{\n    \"It reads well.\";\n  }}\n}}\n")
        };
        let got = diags(&judged("shots/*.png"));
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P087@12: `across Lang` needs a capture per value") && got[0].contains("`{Lang}`"), "{got:?}");
        assert_eq!(diags(&judged("\"shots/total-{Lang}.png\"")), Vec::<String>::new());
    }

    #[test]
    fn decisions_have_a_status_and_rules_rest_on_the_ones_that_stand() {
        let src = "component x;\n\ndecision old-way {\n  status superseded;\n  superseded by new-way;\n  says \"Pay at once.\";\n  because \"simple\";\n}\n\ndecision new-way {\n  status accepted;\n  says \"Hold the payment.\";\n  because \"trust\";\n  considered \"pay at once\";\n}\n\ndecision maybe {\n  status proposed;\n  says \"Hold for a week.\";\n  because \"returns\";\n}\n\nrule r {\n  does \"hold\";\n  rests on new-way;\n  rests on maybe;\n}\n";
        assert_eq!(diags(src), Vec::<String>::new());
        // Resting on a superseded decision, or on nothing.
        let bad = src.replace("rests on maybe;", "rests on old-way;\n  rests on nope;");
        assert_eq!(
            diags(&bad),
            [
                "P097@26: rule `r` rests on `x/old-way`, which is superseded: rest on `x/new-way` instead",
                "P096@27: `rests on x/nope` names no decision",
                "W109@17: decision `maybe` is proposed but no rule rests on it: add `rests on maybe;` to the rules it explains, or drop it",
            ]
        );
        // Supersession: a superseded decision names a replacement that stands.
        let src2 = src.replace("  superseded by new-way;\n", "");
        assert!(diags(&src2).iter().any(|d| d.starts_with("P095@3: decision `old-way` is superseded: name the decision")), "{:?}", diags(&src2));
        let src3 = src.replace("status accepted;", "status rejected;").replace("rests on new-way;\n", "");
        assert!(diags(&src3).iter().any(|d| d.starts_with("P095@5: `x/new-way` replaces `old-way` but is rejected itself")), "{:?}", diags(&src3));
        let src4 = src.replace("status proposed;", "status proposed;\n  superseded by new-way;");
        assert!(diags(&src4).iter().any(|d| d.starts_with("P095@19: decision `maybe` is proposed, not superseded")), "{:?}", diags(&src4));
        // Shape: status, says and because are required.
        let src5 = "component x;\n\ndecision d {\n  says \"x\";\n  status maybe;\n  colour \"red\";\n}\n\nrule r {\n  does \"r\";\n  rests on d;\n}\n";
        let got: Vec<String> = diags(src5).into_iter().map(|d| d.split(':').next().unwrap().to_string()).collect();
        assert_eq!(got, ["P094@5", "P094@6", "P094@3", "P094@3"]);
    }

    #[test]
    fn watches_takes_one_relative_path() {
        let src = "component x;\n\nrule r {\n  does \"r\";\n  watches app/routes.rs;\n  watches \"app/**/*.json\";\n  watches /etc/passwd;\n  watches a b;\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        let codes: Vec<(&str, u32)> = diags.iter().map(|d| (d.code, d.pos.line)).collect();
        assert_eq!(codes, [("P010", 7), ("P010", 8)]);
        let w: Vec<&str> = model.components["x"].rules[0].watches.iter().map(|l| l.path.as_str()).collect();
        assert_eq!(w, ["app/routes.rs", "app/**/*.json"]);
    }

    #[test]
    fn every_diagnostic_code_is_documented_once() {
        let mut in_src: BTreeSet<String> = BTreeSet::new();
        for f in std::fs::read_dir("src").unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
            let text = std::fs::read_to_string(f.path()).unwrap();
            for (i, _) in text.match_indices('"') {
                let code = text.get(i + 1..i + 5).unwrap_or_default();
                let tail = text.get(i + 5..i + 6).unwrap_or_default();
                if tail == "\"" && code.starts_with(['P', 'W', 'C']) && code[1..].chars().all(|c| c.is_ascii_digit()) {
                    in_src.insert(code.to_string());
                }
            }
        }
        let doc = std::fs::read_to_string("docs/reference.md").unwrap();
        let from = doc.find("## 15. Diagnostics").unwrap();
        let table = &doc[from..from + doc[from..].find("\n## 16.").unwrap_or(doc.len() - from)];
        let mut in_doc: Vec<String> = table.lines().filter_map(|l| l.strip_prefix("| `")).filter_map(|l| l.split('`').next()).map(str::to_string).collect();
        in_doc.sort();
        let unique: BTreeSet<String> = in_doc.iter().cloned().collect();
        assert_eq!(unique.len(), in_doc.len(), "a code is documented twice");
        assert_eq!(unique, in_src);
    }

    #[test]
    fn a_term_no_text_cites_is_reported() {
        let src = "component x;\n\nterm plan {\n  says \"A plan.\";\n}\n\nterm unused {\n  says \"Nothing cites it.\";\n}\n\nrule r {\n  does \"make a [[plan]]\";\n}\n";
        assert_eq!(diags(src), ["W107@7: term `unused` is cited by no `[[unused]]`: say where it applies, or drop it"]);
    }

    #[test]
    fn a_kind_or_a_value_nothing_uses_is_reported() {
        let src = "component x;\n\nkind Idle {\n  a;\n}\n\nkind Verdict {\n  allow;\n  refuse;\n  defer;\n}\n\nrule r {\n  does \"decide\";\n  decides Verdict;\n  case c {\n    when \"bad\";\n    refuse \"No.\";\n  }\n  otherwise allow;\n}\n";
        assert_eq!(
            diags(src),
            [
                "W108@3: kind `Idle` is used by nothing: no rule decides it, and no example, fact or `across` takes it",
                "W108@7: kind `Verdict`: no rule decides `defer`",
            ]
        );
        // A kind used as a type is a domain: every value is in play.
        let typed = "component x;\n\nkind Plan {\n  free;\n  pro;\n}\n\nrule r {\n  does \"r\";\n  example e {\n    given plan: Plan = free;\n    expect \"done\";\n  }\n}\n";
        assert_eq!(diags(typed), Vec::<String>::new());
    }
}
