// implements: language
//! Rules: `rule "Title" { when: "…" then: "…" verify: [method] }`. A rule's title is the rule;
//! its methods say what proves it. Property values are text, numbers, true/false, names or lists.

use serde::Serialize;
use serde_json::{Value, json};

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Tok, Token};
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
    }
    v["properties"] = properties;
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
        Some(_) => err(out, file, line("given"), "P120", "`given` is a list of steps: `given: [\"…\", \"…\"]`".into()),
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
                err(out, file, line("examples"), "P121", "`examples` is a table: a header row and at least one more, each `| a | b |`".into());
                vec![]
            }
        },
        Some(_) => {
            err(out, file, line("examples"), "P121", "`examples` is a table between triple quotes".into());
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

/// A bare name: letters, digits, `-` and `_`, starting with a letter.
fn is_name(w: &str) -> bool {
    w.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The tokens of one value → the value. `None` when it is not one.
pub fn parse_value(tokens: &[Token]) -> Option<PValue> {
    fn one(t: &[Token], i: &mut usize) -> Option<PValue> {
        let tok = &t.get(*i)?.tok;
        *i += 1;
        match tok {
            Tok::Str(s) | Tok::Raw(s) => Some(PValue::Text(s.clone())),
            Tok::Word(w) if w == "true" => Some(PValue::Bool(true)),
            Tok::Word(w) if w == "false" => Some(PValue::Bool(false)),
            Tok::Word(w) if w.parse::<i64>().is_ok() => Some(PValue::Int(w.parse().unwrap())),
            Tok::Word(w) if is_name(w) => Some(PValue::Name(w.clone())),
            Tok::Punct("[") => {
                let mut items = vec![];
                if t.get(*i).map(|x| &x.tok) == Some(&Tok::Punct("]")) {
                    *i += 1;
                    return Some(PValue::List(items));
                }
                loop {
                    items.push(one(t, i)?);
                    match &t.get(*i)?.tok {
                        Tok::Punct(",") => *i += 1,
                        Tok::Punct("]") => {
                            *i += 1;
                            return Some(PValue::List(items));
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

/// Checks every rule's properties and methods, every machine's methods and every runner.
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
            if m.verify.is_empty() {
                err(&mut out, &m.loc.file, m.loc.line, "P113", format!("machine `{}` needs `verify: [method];`: the methods that prove its events", m.id));
            }
            for n in m.verify.iter().filter(|n| !model.methods.contains_key(*n)) {
                err(&mut out, &m.loc.file, m.verify_line, "P119", format!("unknown verification method `{n}`: declare `method {n};`"));
            }
            for n in m.verify.iter().filter(|n| model.judged.contains_key(*n)) {
                err(&mut out, &m.loc.file, m.verify_line, "P119", format!("`{n}` is a judgment method: a machine's events are proved by tests"));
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
    /// The methods the rule lists in `verify`; none for a parent that only groups its children.
    pub fn methods(&self) -> Option<impl Iterator<Item = &str>> {
        let PValue::List(names) = &self.props.iter().find(|p| p.name == "verify")?.value else { return None };
        Some(names.iter().filter_map(|v| match v {
            PValue::Name(n) => Some(n.as_str()),
            _ => None,
        }))
    }
}

fn check_methods(model: &Model, r: &Rule, out: &mut Vec<Diagnostic>) {
    let file = &r.loc.file;
    check_steps(r, out);
    if r.has_children && r.props.iter().all(|p| p.name == "given") { return; }
    for key in ["when", "then", "verify"] {
        if !r.props.iter().any(|p| p.name == key) {
            err(out, file, r.loc.line, "P113", format!("rule `{}` needs `{key}`", r.id));
        }
    }
    for p in &r.props {
        match (p.name.as_str(), &p.value) {
            ("when" | "then", PValue::Text(s)) if !s.trim().is_empty() => {}
            ("when" | "then", PValue::List(steps)) if !steps.is_empty() && steps.iter().all(|i| matches!(i, PValue::Text(t) if !t.trim().is_empty())) => {}
            ("rests on" | "given" | "examples" | "crosses", _) => {}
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
                        PValue::Name(n) if !model.methods.contains_key(n) => format!("unknown verification method `{n}`: declare `method {n};`"),
                        PValue::Name(n) if !seen.insert(n) => format!("repeated verification method `{n}`"),
                        PValue::Name(_) => continue,
                        _ => "verify expects unquoted method names".into(),
                    };
                    err(out, file, p.line, "P119", message);
                }
            }
            ("verify", _) => err(out, file, p.line, "P119", "verify needs a non-empty list of method names".into()),
            _ => err(out, file, p.line, "P112", format!("unknown property `{}`: expected given, when, then, examples, verify, criteria, evidence, assets, crosses or rests on", p.name)),
        }
    }
    let judged: Vec<&crate::model::Judging> = r.methods().into_iter().flatten().filter_map(|m| model.judged.get(m)).collect();
    let has = |name: &str| r.props.iter().find(|p| p.name == name).map(|p| p.line);
    match (judged.is_empty(), has("criteria")) {
        (false, None) => err(out, file, r.loc.line, "P123", format!("rule `{}` is judged: give `criteria`, what the judge checks", r.id)),
        (true, Some(line)) => err(out, file, line, "P123", "criteria is for rules a judgment method verifies".into()),
        _ => {}
    }
    match (judged.iter().any(|j| j.looks_at_files()), has("evidence")) {
        (true, None) => err(out, file, r.loc.line, "P124", format!("rule `{}` is judged on a capture or a video: give `evidence`, the files to look at", r.id)),
        (false, Some(line)) => err(out, file, line, "P124", "evidence is for rules a capture or a video method verifies".into()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/titles-yield-readable-references [unit]
    #[test]
    fn titles_slug_into_ids() {
        assert_eq!(slug("A logged-out user logs in before the chatbot opens"), "a-logged-out-user-logs-in-before-the-chatbot-opens");
        assert_eq!(slug("Opens the chatbot with source, sourceInfo and message"), "opens-the-chatbot-with-source-sourceinfo-and-message");
        assert_eq!(slug("  Ignores unknown keys!  "), "ignores-unknown-keys");
        assert_eq!(slug("Pagar en línea: ÁRBOL, señal y Straße"), "pagar-en-linea-arbol-senal-y-strasse");
        assert_eq!(slug("Zahlung über 50 €"), "zahlung-uber-50");
        assert_eq!(slug("買い物"), "");
    }

    const STEPS: &str = r#"component shop;
method unit;

rule "Shipping" {
  given: ["a basket", """
    | item | kg |
    | lamp | 31 |
  """, "the buyer lives abroad"]

  rule "Heavy" {
    given: ["the parcel weighs <kg> kg"]
    when: "it is checked out"
    then: "shipping costs <price>"
    verify: [unit]
    examples: """
      | kg | price |
      | 31 | 12 €  |
      | 45 | 18 €  |
    """
  }
}
"#;

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples [unit]
    #[test]
    fn steps_keep_their_order_and_tables_and_parents_give_the_background() {
        let (model, diags) = crate::analyze(&[("shop.probata".into(), STEPS.into())]);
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

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples [unit]
    #[test]
    fn misplaced_tables_uneven_rows_and_unknown_placeholders_are_reported() {
        let codes = |src: String| -> Vec<String> {
            let (_, diags) = crate::analyze(&[("shop.probata".into(), src)]);
            diags.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect()
        };
        let edit = |from: &str, to: &str| codes(STEPS.replacen(from, to, 1));
        assert_eq!(edit(r#"given: ["a basket", ""#, r#"given: [""#), ["P120@5"]);
        assert_eq!(edit("| lamp | 31 |", "| lamp | 31 | x |"), ["P121@5"]);
        assert_eq!(edit("| 45 | 18 €  |", "| 45 |"), ["P121@15"]);
        assert_eq!(edit("<price>", "<cost>"), ["P122@15"]);
        assert_eq!(edit("      | 31 | 12 €  |\n      | 45 | 18 €  |\n", ""), ["P121@15", "P122@15", "P122@15"]);
        assert_eq!(edit("given: [\"the parcel", "given: [5, \"the parcel"), ["P120@11"]);
        let plain: Vec<String> = vec![];
        assert_eq!(edit("    examples: \"\"\"\n      | kg | price |\n      | 31 | 12 €  |\n      | 45 | 18 €  |\n    \"\"\"\n", ""), plain);
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples [unit]
    #[test]
    fn a_parent_s_steps_are_part_of_what_its_children_mean() {
        use crate::rename::tests::{SHOP, fingerprints};
        let with = |steps: &str| SHOP.replace("rule \"Price\" {\n", &format!("rule \"Price\" {{\n  given: [\"{steps}\"]\n"));
        let root = crate::verify::tests::repo("background", &[("specs/shop.probata", &with("a basket")), ("run.sh", "#!/bin/sh\n"), ("tests/heavy.rs", "// spe\x63: shop/price/heavy [unit]\n")]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/price/heavy");
        std::fs::write(root.join("specs/shop.probata"), with("an empty basket")).unwrap();
        assert_ne!(fingerprints(&root, &specs, "shop/price/heavy"), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_machine_names_the_methods_of_its_events() {
        let src = "component x;\nmethod unit;\n\nmachine Order {\n  verify: [unit, e2e];\n  states placed*, paid!;\n  pay: placed -> paid;\n}\n\nmachine Cart {\n  states open*, closed!;\n  close: open -> closed;\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert_eq!(model.components["x"].machines[0].verify, ["unit", "e2e"]);
        let got: Vec<String> = diags.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect();
        assert_eq!(got, ["P119@5", "P113@10"]);
    }

    const JUDGED: &str = "component x;\nmethod unit;\nmethod look judged capture;\nmethod film judged video by person;\nmethod read judged agent;\nmethod ask judged person;\n";

    fn codes(src: &str) -> Vec<String> {
        let (_, diags) = crate::analyze(&[("x.probata".into(), format!("{JUDGED}{src}"))]);
        diags.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect()
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/declare-judgment-methods [unit]
    #[test]
    fn judgment_methods_name_what_they_look_at_and_their_judge() {
        let (model, diags) = crate::analyze(&[("x.probata".into(), JUDGED.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        let got: Vec<(&str, &str, &str, bool)> = model.judged.iter()
            .map(|(m, j)| (m.as_str(), j.kind.as_str(), j.by.as_str(), j.looks_at_files())).collect();
        assert_eq!(got, [
            ("ask", "person", "person", false),
            ("film", "video", "person", true),
            ("look", "capture", "agent", true),
            ("read", "agent", "agent", false),
        ]);
        for wrong in ["method m judged;", "method m judged capture by;", "method m judged person by agent;", "method m judged capture uses bazel/test;", "method manual judged agent;"] {
            assert_eq!(codes(wrong), ["P119@7"], "{wrong}");
        }
        assert_eq!(codes("machine M {\n  verify: [unit, look];\n  states a*, b!;\n  go: a -> b;\n}\n"), ["P119@8"]);
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/rules-say-what-is-judged-and-on-what [unit]
    #[test]
    fn judged_rules_say_what_is_judged_and_on_what() {
        let rule = |verify: &str, extra: &str| format!("rule \"R\" {{\n  when: \"w\"\n  then: \"t\"\n  verify: [{verify}]\n{extra}}}\n");
        let criteria = "  criteria: [\"c\"]\n";
        let evidence = "  evidence: [\"shots/*.png\"]\n";
        assert!(codes(&rule("unit, look", &format!("{criteria}{evidence}"))).is_empty());
        assert!(codes(&rule("ask", criteria)).is_empty());
        assert_eq!(codes(&rule("read", "")), ["P123@7"]);
        assert_eq!(codes(&rule("film", criteria)), ["P124@7"]);
        assert_eq!(codes(&rule("unit", &format!("{criteria}{evidence}"))), ["P123@11", "P124@12"]);
        assert_eq!(codes(&rule("read", &format!("{criteria}{evidence}"))), ["P124@12"]);
        assert_eq!(codes(&rule("read", "  criteria: []\n")), ["P123@11"]);
        assert_eq!(codes(&rule("look", &format!("{criteria}  evidence: [\"../x.png\", \"/y.png\"]\n"))), ["P124@12", "P124@12"]);
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets [unit]
    #[test]
    fn assets_are_paths_inside_the_root() {
        let rule = |assets: &str| format!("rule \"R\" {{\n  when: \"w\"\n  then: \"t\"\n  verify: [unit]\n  assets: {assets}\n}}\n");
        assert!(codes(&rule("[\"design/r.png\", \"design/**/*.svg\"]")).is_empty());
        for wrong in ["[]", "[\"\"]", "[\"../r.png\"]", "[\"/r.png\"]", "\"design/r.png\"", "[design]"] {
            assert_eq!(codes(&rule(wrong)), ["P126@11"], "{wrong}");
        }
    }

    #[test]
    fn units_whose_ledger_paths_differ_only_by_case_are_refused() {
        let spec = |machine: &str| format!("component x;\n\nmethod unit;\n\nrule \"Order\" {{\n  when: \"w\"\n  then: \"t\"\n  verify: [unit]\n\n  rule \"Pay\" {{\n    when: \"w\"\n    then: \"t\"\n    verify: [unit]\n  }}\n}}\n\nmachine {machine} {{\n  verify: [unit];\n  states a*, b;\n  pay: a -> b;\n}}\n");
        let found = |machine: &str| crate::analyze(&[("x.probata".into(), spec(machine))]).1.iter().filter(|d| d.code == "P127").map(|d| format!("{}@{}", d.code, d.pos.line)).collect::<Vec<_>>();
        assert_eq!(found("Order"), ["P127@17"]);
        assert!(found("Basket").is_empty());
    }

    // spec: language/a-rule-s-when-and-then-may-be-lists-of-steps [unit]
    #[test]
    fn when_and_then_may_be_lists_of_steps() {
        let rule = |when: &str, then: &str| format!("component x;\n\nmethod unit;\n\nrule \"R\" {{\n  given: [\"a basket\"]\n  when: {when}\n  then: {then}\n  verify: [unit]\n  examples: \"\"\"\n    | kg |\n    | 31 |\n  \"\"\"\n}}\n");
        let codes = |src: String| crate::analyze(&[("x.probata".into(), src)]).1.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect::<Vec<_>>();
        assert_eq!(codes(rule("[\"it weighs <kg> kg\", \"it is boxed\"]", "[\"shipping costs 12\", \"a label is printed\"]")), Vec::<String>::new());
        assert_eq!(codes(rule("[]", "\"x\"")), ["P114@7"]);
        assert_eq!(codes(rule("[\"a\", \"\"]", "\"x\"")), ["P114@7"]);
        assert_eq!(codes(rule("[\"a\", 3]", "\"x\"")), ["P114@7"]);
        assert_eq!(codes(rule("[\"it weighs <kilos> kg\"]", "\"x\"")), ["P122@10"]);
    }
}
