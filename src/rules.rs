// implements: language
//! Rules: a scenario with its `When` and `Then` steps and the tags that say how it is proved. A
//! rule's title is the rule. Property values are
//! text, numbers, true/false, names or lists.

use serde::Serialize;
use serde_json::{Value, json};

use crate::diag::{Diagnostic, Pos};
use crate::model::{Component, Loc, Model, Rule};
use std::collections::{BTreeMap, BTreeSet};

/// A value written in a property: text, a whole number, true/false, a bare name, or a list.
#[derive(Debug, Clone, PartialEq)]
pub enum PValue {
    Text(String),
    Int(i64),
    Bool(bool),
    Name(String),
    List(Vec<PValue>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    pub name: String,
    pub value: PValue,
    pub line: u32,
}

impl PValue {
    pub fn to_json(&self) -> Value {
        match self {
            PValue::Text(s) | PValue::Name(s) => json!(s),
            PValue::Int(n) => json!(n),
            PValue::Bool(b) => json!(b),
            PValue::List(v) => Value::Array(v.iter().map(PValue::to_json).collect()),
        }
    }

    /// What kind of value it is, for messages.
    pub fn describe(&self) -> &'static str {
        match self {
            PValue::Text(_) => "a text",
            PValue::Int(_) => "a number",
            PValue::Bool(_) => "true or false",
            PValue::Name(_) => "a name",
            PValue::List(_) => "a list",
        }
    }
}

impl Serialize for Prop {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        json!({ "name": self.name, "value": self.value.to_json() }).serialize(s)
    }
}

/// Properties as one JSON object, name → value.
pub fn props_json(props: &[Prop]) -> Value {
    Value::Object(props.iter().map(|p| (p.name.clone(), p.value.to_json())).collect())
}

/// The id of a title: lowercase ASCII letters and digits, accented Latin letters without their
/// accent, every other run of characters one `-`.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        let plain = unaccented(c);
        if !plain.is_empty() {
            out.push_str(&plain.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// A letter or digit in ASCII: itself, or an accented Latin letter without its accent; empty
/// for anything else.
fn unaccented(c: char) -> String {
    if c.is_ascii_alphanumeric() {
        return c.to_string();
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    let plain = match lower {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ğ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ł' | 'ľ' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ŕ' | 'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        _ => "",
    };
    plain.to_string()
}

/// A table written as one `| a | b |` row per line: its rows of cells.
pub fn table(text: &str) -> Option<Vec<Vec<String>>> {
    let rows: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if rows.is_empty() || !rows.iter().all(|l| l.len() >= 2 && l.starts_with('|') && l.ends_with('|')) {
        return None;
    }
    Some(rows.iter().map(|l| l[1..l.len() - 1].split('|').map(|c| c.trim().to_string()).collect()).collect())
}

/// The `<name>`s a text uses as placeholders for a column of the examples.
fn placeholders(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let name = &rest[..close];
        if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-')) {
            out.push(name);
        }
        rest = &rest[close..];
    }
    out
}

fn prop<'a>(r: &'a Rule, name: &str) -> Option<&'a PValue> {
    r.props.iter().find(|p| p.name == name).map(|p| &p.value)
}

/// A rule's own steps, in order: `{text}`, with the `table` written after it when there is one.
pub fn steps(r: &Rule) -> Vec<Value> {
    let Some(PValue::List(items)) = prop(r, "given") else { return vec![] };
    let mut out: Vec<Value> = vec![];
    for item in items {
        let PValue::Text(text) = item else { continue };
        match (table(text), out.last_mut()) {
            (Some(rows), Some(step)) if step.get("table").is_none() => step["table"] = json!(rows),
            (Some(_), _) => {}
            (None, _) => out.push(json!({ "text": text })),
        }
    }
    out
}

/// The steps of a rule's ancestors, the farthest first: the background each of its runs starts from.
pub fn background(c: &crate::model::Component, r: &Rule) -> Vec<Value> {
    let mut chain = vec![];
    let mut parent = r.parent.as_deref();
    while let Some(reference) = parent {
        let Some(p) = c.rules.iter().find(|x| format!("{}/{}", c.id, x.id) == reference) else { break };
        chain.push(p);
        parent = p.parent.as_deref();
    }
    chain.iter().rev().flat_map(|p| steps(p)).collect()
}

/// A rule as clients read it: its properties without its steps and examples, and, when it has
/// them, its `background`, its `given` steps and its `examples`, tables as rows of cells.
pub fn described(c: &crate::model::Component, r: &Rule, mut v: Value) -> Value {
    let mut properties = props_json(&r.props);
    if let Some(p) = properties.as_object_mut() {
        p.remove("given");
        p.remove("examples");
        if let Some(methods) = r.methods() {
            p.insert("verify".into(), json!(methods.collect::<Vec<_>>()));
        }
    }
    v["properties"] = properties;
    if let Some(description) = &r.description {
        v["description"] = json!(description);
    }
    for (key, value) in [("background", json!(background(c, r))), ("given", json!(steps(r))), ("examples", json!(examples(r)))] {
        if !value.is_null() && value.as_array().is_none_or(|a| !a.is_empty()) {
            v[key] = value;
        }
    }
    v
}

/// A rule's examples: the header row as `columns`, the other rows as `rows`.
pub fn examples(r: &Rule) -> Option<Value> {
    let Some(PValue::Text(text)) = prop(r, "examples") else { return None };
    let mut rows = table(text)?;
    let columns = rows.remove(0);
    Some(json!({ "columns": columns, "rows": rows }))
}

fn check_steps(r: &Rule, out: &mut Vec<Diagnostic>) {
    let file = &r.loc.file;
    let line = |name: &str| r.props.iter().find(|p| p.name == name).map_or(r.loc.line, |p| p.line);
    let mut texts: Vec<&str> = vec![];
    let mut cells: Vec<String> = vec![];
    let well_formed = |rows: &[Vec<String>]| rows.iter().all(|row| row.len() == rows[0].len());
    match prop(r, "given") {
        None => {}
        Some(PValue::List(items)) if !items.is_empty() => {
            let mut after_text = false;
            for item in items {
                let PValue::Text(text) = item else {
                    err(out, file, line("given"), "P120", "each step of `given` is a text or a table".into());
                    continue;
                };
                match table(text) {
                    Some(rows) => {
                        if !after_text {
                            err(out, file, line("given"), "P120", "a table in `given` follows the step it belongs to".into());
                        }
                        if !well_formed(&rows) {
                            err(out, file, line("given"), "P121", "every row of a table has the same number of cells".into());
                        }
                        cells.extend(rows.into_iter().flatten());
                        after_text = false;
                    }
                    None if text.trim().is_empty() => err(out, file, line("given"), "P120", "a step of `given` needs text".into()),
                    None => {
                        texts.push(text);
                        after_text = true;
                    }
                }
            }
        }
        Some(_) => err(out, file, line("given"), "P120", "`Given` steps are a list of texts, each with an optional data table".into()),
    }
    for key in ["when", "then"] {
        match prop(r, key) {
            Some(PValue::Text(t)) => texts.push(t),
            Some(PValue::List(items)) => texts.extend(items.iter().filter_map(|i| match i {
                PValue::Text(t) => Some(t.as_str()),
                _ => None,
            })),
            _ => {}
        }
    }
    let columns: Vec<String> = match prop(r, "examples") {
        None => vec![],
        Some(PValue::Text(text)) => match table(text) {
            Some(rows) if rows.len() >= 2 && well_formed(&rows) => rows[0].clone(),
            Some(rows) if rows.len() >= 2 => {
                err(out, file, line("examples"), "P121", "every row of a table has the same number of cells".into());
                rows[0].clone()
            }
            _ => {
                err(out, file, line("examples"), "P121", "`Examples:` is a table: a header row and at least one more, each `| a | b |`".into());
                vec![]
            }
        },
        Some(_) => {
            err(out, file, line("examples"), "P121", "`Examples:` is a table of rows `| a | b |`".into());
            vec![]
        }
    };
    if prop(r, "examples").is_none() {
        return;
    }
    let used: std::collections::BTreeSet<&str> = texts.iter().copied().chain(cells.iter().map(String::as_str)).flat_map(placeholders).collect();
    for name in used.into_iter().filter(|name| !columns.iter().any(|c| c == name)) {
        err(out, file, line("examples"), "P122", format!("`<{name}>` names no column of the rule's `examples`"));
    }
}

/// Says what runs the tests of each rule and event: the one its tag names, or the only one there is.
pub fn assign(model: &mut Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    if model.before {
        return out;
    }
    let known: Vec<String> = model.methods.keys().cloned().collect();
    let all = known.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    let mut one = |what: String, how: &str, tagged: &[String], loc: (&str, u32)| -> Option<String> {
        match (tagged, known.as_slice()) {
            ([only], _) | ([], [only]) => Some(only.clone()),
            ([], []) => Some(crate::model::TESTS.into()),
            ([], _) => {
                err(&mut out, loc.0, loc.1, "P119", format!("{what} does not say what runs its tests, and the project has {all}: {how}"));
                None
            }
            ([first, second, ..], _) => {
                err(&mut out, loc.0, loc.1, "P119", format!("{what} has its tests run by `{first}` and by `{second}`: one runs them, so split it in two"));
                None
            }
        }
    };
    for c in model.components.values_mut() {
        for r in &mut c.rules {
            let contract = !r.has_children || r.props.iter().any(|p| matches!(p.name.as_str(), "when" | "then"));
            let judged = r.props.iter().any(|p| p.name == "verify");
            if contract && !(judged && r.tagged.is_empty()) {
                r.runner = one(format!("rule `{}`", r.id), "name one in a tag of the scenario or its feature", &r.tagged, (&r.loc.file, r.loc.line));
            }
        }
        for m in &mut c.machines {
            let (tagged, rest): (Vec<String>, Vec<String>) = std::mem::take(&mut m.verify).into_iter().partition(|name| known.contains(name));
            m.verify = rest;
            if m.verify.is_empty() || !tagged.is_empty() {
                m.runner = one(format!("machine `{}`", m.id), "name one in `verify`", &tagged, (&m.loc.file, m.verify_line.max(m.loc.line)));
            }
        }
    }
    out
}

/// Checks every rule's properties and how it is proved, every machine's, and every runner.
pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    for d in model.runners.values() {
        if let Err(message) = crate::methods::check_runner(model, d) {
            err(&mut out, &d.loc.file, d.loc.line, "P119", message);
        }
    }
    for comp in model.components.values() {
        ledger_collisions(comp, &mut out);
        for r in &comp.rules {
            check_methods(model, r, &mut out);
        }
        for m in &comp.machines {
            if model.before && m.verify.is_empty() {
                err(&mut out, &m.loc.file, m.loc.line, "P113", format!("machine `{}` needs `verify = [...]`: the methods that prove its events", m.id));
            }
            for n in m.verify.iter().filter(|n| !model.proves(n)) {
                err(&mut out, &m.loc.file, m.verify_line, "P119", format!("`{n}` is no installed extension and no `[runner.{n}]`: leave `verify` out when only one thing runs the tests"));
            }
            for n in m.verify.iter().filter(|n| model.judged.contains_key(*n)) {
                err(&mut out, &m.loc.file, m.verify_line, "P119", format!("`{n}` is a judgment: a machine's events are proved by tests"));
            }
        }
    }
    out
}

/// P127: two units of a component whose ledger paths differ only by letter case, one rule `order/pay`
/// and one event `Order/pay`: on a file system that ignores case they would share a ledger file.
fn ledger_collisions(comp: &Component, out: &mut Vec<Diagnostic>) {
    let rules = comp.rules.iter().map(|r| (r.id.clone(), r.loc.clone()));
    let events = comp.machines.iter().flat_map(|m| {
        let mut seen = BTreeSet::new();
        m.transitions.iter().filter(move |t| seen.insert(t.event.clone())).map(|t| (format!("{}/{}", m.id, t.event), m.loc.clone())).collect::<Vec<_>>()
    });
    let mut by_lowercase: BTreeMap<String, (String, Loc)> = BTreeMap::new();
    for (id, loc) in rules.chain(events) {
        match by_lowercase.get(&id.to_lowercase()) {
            Some((earlier, _)) if *earlier != id => {
                let message = format!("`{}/{id}` and `{}/{earlier}` differ only by letter case: their ledger files would be one file on a file system that ignores case", comp.id, comp.id);
                err(out, &loc.file, loc.line, "P127", message);
            }
            Some(_) => {}
            None => {
                by_lowercase.insert(id.to_lowercase(), (id, loc));
            }
        }
    }
}

fn err(out: &mut Vec<Diagnostic>, file: &str, line: u32, code: &'static str, msg: String) {
    let mut d = Diagnostic::error(Pos { line, col: 1 }, code, msg);
    d.file = file.to_string();
    out.push(d);
}

/// A non-blank path relative to the root that stays inside it.
fn relative(t: &str) -> bool {
    !t.trim().is_empty() && !t.starts_with('/') && !t.split('/').any(|part| part == "..")
}

/// The texts of a list property, such as `criteria` or `evidence`.
pub fn texts(r: &Rule, name: &str) -> Vec<String> {
    match prop(r, name) {
        Some(PValue::List(items)) => items.iter().filter_map(|i| match i {
            PValue::Text(t) => Some(t.clone()),
            _ => None,
        }).collect(),
        _ => vec![],
    }
}

/// A `when` or `then` as one text: the steps of a list, one per line.
pub fn step_text(props: &Value, key: &str) -> String {
    match &props[key] {
        Value::String(s) => s.clone(),
        Value::Array(steps) => steps.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

impl Rule {
    /// What proves the rule: what runs its tests, then its judgments and its reminder. None for a
    /// parent that only groups its children.
    pub fn methods(&self) -> Option<impl Iterator<Item = &str>> {
        let listed = match self.props.iter().find(|p| p.name == "verify").map(|p| &p.value) {
            Some(PValue::List(names)) => Some(names.as_slice()),
            _ => None,
        };
        if self.runner.is_none() && listed.is_none() {
            return None;
        }
        Some(self.runner.as_deref().into_iter().chain(listed.into_iter().flatten().filter_map(|v| match v {
            PValue::Name(n) => Some(n.as_str()),
            _ => None,
        })))
    }
}

impl crate::model::Machine {
    /// What proves its events, as `Rule::methods` says it.
    pub fn methods(&self) -> impl Iterator<Item = &str> {
        self.runner.iter().chain(&self.verify).map(String::as_str)
    }
}

fn check_methods(model: &Model, r: &Rule, out: &mut Vec<Diagnostic>) {
    let file = &r.loc.file;
    check_steps(r, out);
    if r.has_children && r.props.iter().all(|p| p.name == "given") { return; }
    let needed: &[&str] = if model.before { &["when", "then", "verify"] } else { &["when", "then"] };
    for key in needed.iter().copied() {
        if !r.props.iter().any(|p| p.name == key) {
            err(out, file, r.loc.line, "P113", if key == "verify" { format!("rule `{}` needs a method: tag its scenario with a declared method, such as `@unit`", r.id) } else { format!("rule `{}` needs a `{}`", r.id, key) });
        }
    }
    for p in &r.props {
        match (p.name.as_str(), &p.value) {
            ("when" | "then", PValue::Text(s)) if !s.trim().is_empty() => {}
            ("when" | "then", PValue::List(steps)) if !steps.is_empty() && steps.iter().all(|i| matches!(i, PValue::Text(t) if !t.trim().is_empty())) => {}
            ("rests on" | "applies to" | "given" | "examples" | "crosses", _) => {}
            ("criteria" | "evidence", PValue::List(items)) if !items.is_empty() && items.iter().all(|i| matches!(i, PValue::Text(t) if !t.trim().is_empty())) => {
                if p.name == "evidence" {
                    for t in items.iter().filter_map(|i| match i { PValue::Text(t) => Some(t), _ => None }) {
                        if !relative(t) {
                            err(out, file, p.line, "P124", format!("evidence `{t}` must be a path relative to the root, without `..`"));
                        }
                    }
                }
            }
            ("assets", PValue::List(items)) if !items.is_empty() && items.iter().all(|i| matches!(i, PValue::Text(t) if relative(t))) => {}
            ("assets", _) => err(out, file, p.line, "P126", "assets needs a non-empty list of paths or globs relative to the root, without `..`".into()),
            ("criteria", _) => err(out, file, p.line, "P123", "criteria needs a non-empty list of texts: what the judge checks".into()),
            ("evidence", _) => err(out, file, p.line, "P124", "evidence needs a non-empty list of file paths or patterns relative to the root".into()),
            ("when" | "then", _) => err(out, file, p.line, "P114", format!("`{}` needs non-empty text, or a list of them: one per step", p.name)),
            ("verify", PValue::List(names)) if !names.is_empty() => {
                let mut seen = std::collections::BTreeSet::new();
                for name in names {
                    let message = match name {
                        PValue::Name(n) if !model.proves(n) => format!("unknown verification method `{n}`: declare `[method.{n}]` in probata.toml"),
                        PValue::Name(n) if !seen.insert(n) => format!("repeated verification method `{n}`"),
                        PValue::Name(_) => continue,
                        _ => "verify expects unquoted method names".into(),
                    };
                    err(out, file, p.line, "P119", message);
                }
            }
            ("verify", _) => err(out, file, p.line, "P119", "verify needs a non-empty list of method names".into()),
            _ => err(out, file, p.line, "P112", format!("unknown property `{}`: expected given, when, then, examples, verify, criteria, evidence, assets, crosses, rests on or applies to", p.name)),
        }
    }
    let judged: Vec<&crate::model::Judging> = r.methods().into_iter().flatten().filter_map(|m| model.judged.get(m)).collect();
    let has = |name: &str| r.props.iter().find(|p| p.name == name).map(|p| p.line);
    match (judged.is_empty(), has("criteria")) {
        (false, None) => err(out, file, r.loc.line, "P123", format!("rule `{}` is judged: give `criteria`, what the judge checks", r.id)),
        (true, Some(line)) => err(out, file, line, "P123", "criteria is for rules a judgment proves".into()),
        _ => {}
    }
    match (judged.iter().any(|j| j.looks_at_files()), has("evidence")) {
        (true, None) => err(out, file, r.loc.line, "P124", format!("rule `{}` is judged on a capture or a video: give `evidence`, the files to look at", r.id)),
        (false, Some(line)) => err(out, file, line, "P124", "evidence is for rules a capture or a video proves".into()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/titles-yield-readable-references
    #[test]
    fn titles_slug_into_ids() {
        assert_eq!(slug("A logged-out user logs in before the chatbot opens"), "a-logged-out-user-logs-in-before-the-chatbot-opens");
        assert_eq!(slug("Opens the chatbot with source, sourceInfo and message"), "opens-the-chatbot-with-source-sourceinfo-and-message");
        assert_eq!(slug("  Ignores unknown keys!  "), "ignores-unknown-keys");
        assert_eq!(slug("Pagar en línea: ÁRBOL, señal y Straße"), "pagar-en-linea-arbol-senal-y-strasse");
        assert_eq!(slug("Zahlung über 50 €"), "zahlung-uber-50");
        assert_eq!(slug("買い物"), "");
    }

    /// The project file of the specs below: the method `unit`.
    const UNIT: &str = "[runner.unit]\n";

    fn analyze(files: &[(&str, &str)]) -> (crate::model::Model, Vec<crate::diag::Diagnostic>) {
        let sources: Vec<(String, String)> = files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
        crate::analyze(&sources)
    }

    const STEPS: &str = "Feature: Shop\n\n  Rule: Shipping\n    Background:\n      Given a basket\n        | item | kg |\n        | lamp | 31 |\n      And the buyer lives abroad\n\n    @unit\n    Scenario Outline: Heavy\n      Given the parcel weighs <kg> kg\n      When it is checked out\n      Then shipping costs <price>\n\n      Examples:\n        | kg | price |\n        | 31 | 12 €  |\n        | 45 | 18 €  |\n";

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples
    #[test]
    fn steps_keep_their_order_and_tables_and_parents_give_the_background() {
        let (model, diags) = analyze(&[("probata.toml", UNIT), ("shop.feature", STEPS)]);
        assert!(diags.is_empty(), "{diags:?}");
        let c = &model.components["shop"];
        let (parent, heavy) = (&c.rules[0], &c.rules[1]);
        let first = json!([
            { "text": "a basket", "table": [["item", "kg"], ["lamp", "31"]] },
            { "text": "the buyer lives abroad" }
        ]);
        assert_eq!(json!(steps(parent)), first);
        assert_eq!(json!(background(c, heavy)), first);
        assert_eq!(json!(steps(heavy)), json!([{ "text": "the parcel weighs <kg> kg" }]));
        assert_eq!(examples(heavy), Some(json!({ "columns": ["kg", "price"], "rows": [["31", "12 €"], ["45", "18 €"]] })));
        let v = described(c, heavy, json!({}));
        assert_eq!(v["properties"], json!({ "when": "it is checked out", "then": "shipping costs <price>", "verify": ["unit"] }));
        assert_eq!(v["background"], first);
        assert!(described(c, parent, json!({})).get("background").is_none());
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples
    #[test]
    fn uneven_rows_and_unknown_placeholders_are_reported() {
        let codes = |src: String| -> Vec<String> {
            let (_, diags) = analyze(&[("probata.toml", UNIT), ("shop.feature", &src)]);
            diags.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect()
        };
        let edit = |from: &str, to: &str| codes(STEPS.replacen(from, to, 1));
        // The Gherkin reader refuses a row shorter than the header before the rules see it.
        for short in [edit("| lamp | 31 |", "| lamp |"), edit("| 45 | 18 €  |", "| 45 |")] {
            assert!(short.len() == 1 && short[0].starts_with("G001@"), "{short:?}");
        }
        assert_eq!(edit("<price>", "<cost>"), ["P122@16"]);
        assert_eq!(edit("        | 31 | 12 €  |\n        | 45 | 18 €  |\n", ""), ["P121@16", "P122@16", "P122@16"]);
        let plain: Vec<String> = vec![];
        assert_eq!(edit("\n      Examples:\n        | kg | price |\n        | 31 | 12 €  |\n        | 45 | 18 €  |\n", ""), plain);
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples
    #[test]
    fn a_parent_s_steps_are_part_of_what_its_children_mean() {
        use crate::rename::tests::{PROJECT, SHOP, fingerprints};
        let with = |steps: &str| SHOP.replace("    Scenario: Heavy", &format!("    Background:\n      Given {steps}\n\n    Scenario: Heavy"));
        let root = crate::verify::tests::repo("background", &[("specs/probata.toml", PROJECT), ("specs/shop.feature", &with("a basket")), ("run.sh", "#!/bin/sh\n"), ("tests/heavy.rs", "// spe\x63: shop/price/heavy\n")]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/price/heavy");
        std::fs::write(root.join("specs/shop.feature"), with("an empty basket")).unwrap();
        assert_ne!(fingerprints(&root, &specs, "shop/price/heavy"), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_machine_names_the_methods_of_its_events() {
        let toml = "[machine.Order]\nverify = [\"unit\", \"e2e\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n\n[machine.Cart]\nstates = [\"open*\", \"closed!\"]\ntransitions = [{ event = \"close\", from = \"open\", to = \"closed\" }]\n";
        let (model, diags) = analyze(&[("probata.toml", UNIT), ("x.feature", "Feature: X\n"), ("x.toml", toml)]);
        assert_eq!(model.components["x"].machines[0].verify, ["e2e"]);
        let got: Vec<String> = diags.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect();
        assert_eq!(got, ["P119@2"]);
    }

    const JUDGED: &str = "[runner.unit]\n\n[judge.video]\nby = \"person\"\n";

    /// The diagnostics of the feature `x` with `JUDGED` and `project` as `probata.toml`, and
    /// `toml` as the file beside the feature.
    fn codes_in(project: &str, feature: &str, toml: &str) -> Vec<String> {
        let project = format!("{JUDGED}{project}");
        let mut files = vec![("probata.toml", project.as_str()), ("x.feature", feature)];
        if !toml.is_empty() {
            files.push(("x.toml", toml));
        }
        analyze(&files).1.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect()
    }

    fn codes(feature: &str) -> Vec<String> {
        codes_in("", feature, "")
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/four-judgments-are-built-in
    #[test]
    fn each_kind_of_judgment_says_what_it_looks_at_and_who_judges_it() {
        let (model, diags) = analyze(&[("probata.toml", JUDGED)]);
        assert!(diags.is_empty(), "{diags:?}");
        let got: Vec<(&str, &str, &str, bool)> = model.judged.iter()
            .map(|(m, j)| (m.as_str(), j.kind.as_str(), j.by.as_str(), j.looks_at_files())).collect();
        assert_eq!(got, [
            ("agent", "agent", "agent", false),
            ("capture", "capture", "agent", true),
            ("person", "person", "person", false),
            ("video", "video", "person", true),
        ]);
        let line = JUDGED.lines().count() + 2;
        for wrong in ["[judge.bogus]\n", "[judge.capture]\nby = \"\"\n", "[judge.person]\nby = \"agent\"\n", "[judge.capture]\nuses = \"bazel/test\"\n", "[judge.manual]\n", "[method.m]\njudged = \"agent\"\n"] {
            let got = codes_in(&format!("\n{wrong}"), "Feature: X\n", "");
            assert_eq!(got, [format!("G011@{line}")], "{wrong}");
        }
        let toml = "[machine.M]\nverify = [\"unit\", \"capture\"]\nstates = [\"a*\", \"b!\"]\ntransitions = [{ event = \"go\", from = \"a\", to = \"b\" }]\n";
        assert_eq!(codes_in("", "Feature: X\n", toml), ["P119@2"]);
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/rules-say-what-is-judged-and-on-what
    #[test]
    fn judged_rules_say_what_is_judged_and_on_what() {
        let rule = |verify: &str, extra: &str| {
            let tags: Vec<String> = verify.split(", ").map(|m| format!("@{m}")).collect();
            format!("Feature: X\n\n  {}\n  Scenario: R\n{extra}    When w\n    Then t\n", tags.join(" "))
        };
        let criteria = "    Criteria: c\n";
        let evidence = "    Evidence: shots/*.png\n";
        assert!(codes(&rule("unit, capture", &format!("{criteria}{evidence}"))).is_empty());
        assert!(codes(&rule("person", criteria)).is_empty());
        assert_eq!(codes(&rule("agent", "")), ["P123@4"]);
        assert_eq!(codes(&rule("video", criteria)), ["P124@4"]);
        assert_eq!(codes(&rule("unit", &format!("{criteria}{evidence}"))), ["P123@5", "P124@6"]);
        assert_eq!(codes(&rule("agent", &format!("{criteria}{evidence}"))), ["P124@6"]);
        assert_eq!(codes(&rule("capture", &format!("{criteria}    Evidence: ../x.png\n    Evidence: /y.png\n"))), ["P124@6", "P124@6"]);
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets
    #[test]
    fn assets_are_paths_inside_the_root() {
        let rule = |assets: &str| format!("Feature: X\n\n  @unit\n  Scenario: R\n{assets}    When w\n    Then t\n");
        assert!(codes(&rule("    Assets: design/r.png\n    Assets: design/**/*.svg\n")).is_empty());
        for wrong in ["../r.png", "/r.png"] {
            assert_eq!(codes(&rule(&format!("    Assets: {wrong}\n"))), ["P126@5"], "{wrong}");
        }
    }

    #[test]
    fn units_whose_ledger_paths_differ_only_by_case_are_refused() {
        let feature = "Feature: X\n\n  @unit\n  Rule: Order\n    When w\n    Then t\n\n    Scenario: Pay\n      When w\n      Then t\n";
        let toml = |machine: &str| format!("[machine.{machine}]\nverify = [\"unit\"]\nstates = [\"a*\", \"b\"]\ntransitions = [{{ event = \"pay\", from = \"a\", to = \"b\" }}]\n");
        let found = |machine: &str| codes_in("", feature, &toml(machine)).into_iter().filter(|c| c.starts_with("P127")).collect::<Vec<_>>();
        assert_eq!(found("Order"), ["P127@1"]);
        assert!(found("Basket").is_empty());
    }

    // spec: language/a-typo-in-a-tag-or-a-key-is-a-warning
    #[test]
    fn a_key_one_typo_away_from_a_description_key_is_a_warning() {
        let feature = "Feature: X\n\n  @unit\n  Scenario: R\n    Evidnce: shots/a.png\n    When w\n    Then t\n";
        assert_eq!(codes(feature), ["W116@5"]);
        assert!(codes(&feature.replace("Evidnce", "Prose")).is_empty(), "any other line is prose");
    }

    // spec: language/a-rule-s-when-and-then-may-be-lists-of-steps
    #[test]
    fn when_and_then_may_be_lists_of_steps() {
        let rule = |when: &str, then: &str| format!("Feature: X\n\n  @unit\n  Scenario Outline: R\n    Given a basket\n{when}{then}\n    Examples:\n      | kg |\n      | 31 |\n");
        let ok_when = "    When it weighs <kg> kg\n    And it is boxed\n";
        let ok_then = "    Then shipping costs 12\n    And a label is printed\n";
        assert_eq!(codes(&rule(ok_when, ok_then)), Vec::<String>::new());
        assert_eq!(codes(&rule("    When it weighs <kilos> kg\n", ok_then)), ["P122@10"]);
    }
}
