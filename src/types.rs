//! Second pass, once every file is read: resolves kinds and shapes (also across components,
//! as `<component>/<Name>`) and checks verbs, `across` values, types and literals.

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Tok, Token};
use crate::model::{Binding, Component, Extension, FactDef, Kind, Model, Shape};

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
    Str(String),
    List(Vec<Value>),
}

fn parse_value(tokens: &[Token]) -> Option<Value> {
    fn one(t: &[Token], i: &mut usize) -> Option<Value> {
        let tok = &t.get(*i)?.tok;
        *i += 1;
        match tok {
            Tok::Word(w) => Some(Value::Word(w.clone())),
            Tok::Str(s) => Some(Value::Str(s.clone())),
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
            Value::Str(_) => Some("Text".into()),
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

    fn shape(&self, name: &str) -> Option<&'a Shape> {
        self.lookup(name, |c| &c.shapes, |s| &s.id)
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
        if !BUILTINS.contains(&n) && self.kind(n).is_none() && self.shape(n).is_none() {
            self.err(
                file,
                line,
                "P085",
                format!("unknown type `{n}`: use {}, or a kind or shape ({})", BUILTINS.join(", "), self.known_kinds()),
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
                    Value::Str(_) if n == "Text" => return None,
                    Value::Str(_) => return Some(format!("a quoted text is not a {n}; only Text is quoted")),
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
                        None => return None, // shapes have no literal yet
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
    for r in &comp.rules {
        let (f, l) = (r.loc.file.as_str(), r.loc.line);
        out.extend(r.trigger.iter().map(|t| (t.text.as_str(), f, l)));
        out.extend(r.does.iter().map(|d| (d.as_str(), f, l)));
        out.extend(r.says.iter().map(|d| (d.as_str(), f, l)));
        out.extend(r.because.iter().map(|d| (d.as_str(), f, l)));
        out.extend(r.laws.iter().map(|d| (d.as_str(), f, l)));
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
        for j in &r.judged {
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
                || c.shapes.iter().any(|x| x.id == *id)
                || c.rules.iter().any(|x| x.id == *id)
                || c.machines.iter().any(|x| x.id == *id)
                || c.extensions.iter().any(|x| x.id == *id)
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
    let mut add_type = |ty: &str, file: &str, line: u32, refs: &mut Vec<(String, String, u32)>| {
        if let Some(t) = parse_type(ty) {
            let mut names = vec![];
            type_names(&t, &mut names);
            refs.extend(names.into_iter().map(|n| (n, file.to_string(), line)));
        }
    };
    for s in &comp.shapes {
        for f in &s.fields {
            add_type(&f.ty, &s.loc.file, f.line, &mut refs);
        }
    }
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
    let refs = cross_refs(comp);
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

pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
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
        for s in &comp.shapes {
            for f in &s.fields {
                cx.check_value(&s.loc.file, f.line, &f.name, &f.ty, &f.default_tokens);
            }
        }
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
        let src = "component x;\n\nshape S {\n  a: Size = 1 GB;\n  b: Int = 1 2;\n}\n";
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
}
