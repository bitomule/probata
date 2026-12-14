//! Rules: `rule "Title" { when: "…" then: "…" verify: [method] }`. A rule's title is the rule;
//! its methods say what proves it. Property values are text, numbers, true/false, names or lists.

use serde::Serialize;
use serde_json::{Value, json};

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Tok, Token};
use crate::model::{Model, Rule};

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
            Tok::Str(s) => Some(PValue::Text(s.clone())),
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
        }
    }
    out
}

fn err(out: &mut Vec<Diagnostic>, file: &str, line: u32, code: &'static str, msg: String) {
    let mut d = Diagnostic::error(Pos { line, col: 1 }, code, msg);
    d.file = file.to_string();
    out.push(d);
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
    if r.has_children && r.props.is_empty() { return; }
    for key in ["when", "then", "verify"] {
        if !r.props.iter().any(|p| p.name == key) {
            err(out, file, r.loc.line, "P113", format!("rule `{}` needs `{key}`", r.id));
        }
    }
    for p in &r.props {
        match (p.name.as_str(), &p.value) {
            ("when" | "then", PValue::Text(s)) if !s.trim().is_empty() => {}
            ("rests on", _) => {}
            ("when" | "then", _) => err(out, file, p.line, "P114", format!("`{}` needs non-empty text", p.name)),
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
            _ => err(out, file, p.line, "P112", format!("unknown property `{}`: expected when, then, verify or rests on", p.name)),
        }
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

    #[test]
    fn a_machine_names_the_methods_of_its_events() {
        let src = "component x;\nmethod unit;\n\nmachine Order {\n  verify: [unit, e2e];\n  states placed*, paid!;\n  pay: placed -> paid;\n}\n\nmachine Cart {\n  states open*, closed!;\n  close: open -> closed;\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert_eq!(model.components["x"].machines[0].verify, ["unit", "e2e"]);
        let got: Vec<String> = diags.iter().map(|d| format!("{}@{}", d.code, d.pos.line)).collect();
        assert_eq!(got, ["P119@5", "P113@10"]);
    }
}
