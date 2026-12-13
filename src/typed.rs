//! Typed rules: `rule "Title": type { name: value … }`. A rule's type is what proves it: it says
//! which properties the rule may and must have, and their value types. Types are built in
//! (`judge`, `person`) or offered by an extension through `describe` (see `extension.rs`).
//! Properties say what is claimed and under which conditions, never how. Domain values (a link,
//! a date) are text to the core: what makes one valid is the extension's to check (decision 35).

use serde::Serialize;
use serde_json::{Value, json};

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Tok, Token};
use crate::model::{Model, Rule};

/// A value written in a property: text, a whole number, true/false, a bare name (an enum
/// member), or a list.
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

/// The id of a title: lowercase ASCII letters and digits, every other run of characters one `-`.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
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

// ---------- types ----------

/// A property's value type: `Text`, `Bool`, `Int`, `[T]` or `enum{a, b}`. The core knows no
/// domain types: a link is `Text`, and the extension that needs it to be a link checks it
/// (decision 35).
#[derive(Debug, Clone, PartialEq)]
pub enum PType {
    Text,
    Bool,
    Int,
    List(Box<PType>),
    Enum(Vec<String>),
}

impl PType {
    pub fn parse(s: &str) -> Result<PType, String> {
        let s = s.trim();
        match s {
            "Text" => return Ok(PType::Text),
            "Bool" => return Ok(PType::Bool),
            "Int" => return Ok(PType::Int),
            _ => {}
        }
        if let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            return Ok(PType::List(Box::new(PType::parse(inner)?)));
        }
        if let Some(inner) = s.strip_prefix("enum{").and_then(|x| x.strip_suffix('}')) {
            let members: Vec<String> = inner.split(',').map(|m| m.trim().to_string()).filter(|m| !m.is_empty()).collect();
            if members.is_empty() || members.iter().any(|m| !matches!(parse_value(&[word(m)]), Some(PValue::Name(_)))) {
                return Err(format!("`{s}`: an enum lists names, like `enum{{loggedIn, loggedOut}}`"));
            }
            return Ok(PType::Enum(members));
        }
        Err(format!("`{s}` is not a property type: Text, Bool, Int, [T] or enum{{a, b}}"))
    }

    pub fn show(&self) -> String {
        match self {
            PType::Text => "Text".into(),
            PType::Bool => "Bool".into(),
            PType::Int => "Int".into(),
            PType::List(t) => format!("[{}]", t.show()),
            PType::Enum(m) => format!("enum{{{}}}", m.join(", ")),
        }
    }
}

fn word(s: &str) -> Token {
    Token { tok: Tok::Word(s.to_string()), pos: Pos::default() }
}

#[derive(Debug, Clone)]
pub struct PropSchema {
    pub name: String,
    pub ty: PType,
    pub required: bool,
    pub says: String,
}

/// A rule type: what a rule of it may and must say, and where its evidence lives.
#[derive(Debug, Clone)]
pub struct TypeSchema {
    pub name: String,
    pub says: String,
    pub properties: Vec<PropSchema>,
    /// Globs of the files that can be its evidence (each must also cite the rule).
    pub evidence: Vec<String>,
    /// The extension that offers it; `None` for a built-in type.
    pub extension: Option<String>,
    /// Whether a passing run needs an adequate judgement of what `check` leaves undecided
    /// (`"adequate": "required"` in `describe`, the default) or only allows one (`"optional"`).
    pub adequate_required: bool,
}

fn prop(name: &str, ty: PType, required: bool, says: &str) -> PropSchema {
    PropSchema { name: name.into(), ty, required, says: says.into() }
}

/// The built-in types: `judge` (an agent judges evidence) and `person` (a person checks it).
pub fn builtins() -> Vec<TypeSchema> {
    let texts = || PType::List(Box::new(PType::Text));
    vec![
        TypeSchema {
            name: "judge".into(),
            says: "An agent judges the rule on its evidence, against its criteria.".into(),
            properties: vec![
                prop("looks at", PType::Text, true, "What the judge looks at."),
                prop("evidence", texts(), true, "Versioned files or globs the judge reads."),
                prop("criteria", texts(), true, "What must hold for the rule to be met."),
            ],
            evidence: vec![],
            extension: None,
            adequate_required: true,
        },
        TypeSchema {
            name: "person".into(),
            says: "A person checks the rule by hand.".into(),
            properties: vec![
                prop("looks at", PType::Text, true, "What the person looks at."),
                prop("across", texts(), false, "Each variant the person looks at it in (languages, devices…)."),
                prop("criteria", texts(), false, "What must hold for the rule to be met."),
            ],
            evidence: vec![],
            extension: None,
            adequate_required: true,
        },
    ]
}

/// The judgement a built-in typed rule asks for, in the terms of the core's judged rules.
pub fn builtin_judgement(ty: &str, props: &[Prop]) -> Option<crate::model::Judgement> {
    let texts = |name: &str| -> Vec<String> {
        props
            .iter()
            .filter(|p| p.name == name)
            .flat_map(|p| match &p.value {
                PValue::List(v) => v.iter().filter_map(|x| if let PValue::Text(t) = x { Some(t.clone()) } else { None }).collect(),
                _ => vec![],
            })
            .collect()
    };
    let by = match ty {
        "judge" => "agent",
        "person" => "person",
        _ => return None,
    };
    Some(crate::model::Judgement { by: by.into(), evidence: if by == "agent" { texts("evidence") } else { vec![] }, across: vec![], criteria: texts("criteria") })
}

// ---------- checking ----------

/// Type-checks every typed rule of the model against the schema of its type.
pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    for d in model.runners.values() {
        if let Err(message) = crate::methods::check_runner(model, d) {
            err(&mut out, &d.loc.file, d.loc.line, "P119", message);
        }
    }
    for comp in model.components.values() {
        for r in &comp.rules {
            if r.ty.is_some() {
                check_rule(model, r, &mut out);
            } else if r.title.is_some() {
                check_methods(model, r, &mut out);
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
    /// Only titled rules without a type use project methods.
    pub fn methods(&self) -> Option<impl Iterator<Item = &str>> {
        if self.title.is_none() || self.ty.is_some() {
            return None;
        }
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
            ("rests on", _) => {} // Parsed into rule links and checked alongside classic rules.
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

fn check_rule(model: &Model, r: &Rule, out: &mut Vec<Diagnostic>) {
    let ty = r.ty.as_deref().unwrap_or_default();
    let file = r.loc.file.as_str();
    let Some(schema) = model.types.get(ty) else {
        let known: Vec<&str> = model.types.keys().map(String::as_str).collect();
        err(out, file, r.loc.line, "P111", format!("unknown rule type `{ty}` (known: {}): declare the extension that offers it with `extension <name> \"<path>\"`", known.join(", ")));
        return;
    };
    let allowed = || schema.properties.iter().map(|p| format!("`{}`", p.name)).collect::<Vec<_>>().join(", ");
    for p in &r.props {
        let Some(ps) = schema.properties.iter().find(|s| s.name == p.name) else {
            err(out, file, p.line, "P112", format!("a `{ty}` rule has no property `{}` (it has {})", p.name, allowed()));
            continue;
        };
        value(&p.name, &ps.ty, &p.value, file, p.line, out);
    }
    for ps in schema.properties.iter().filter(|s| s.required) {
        if !r.props.iter().any(|p| p.name == ps.name) {
            err(out, file, r.loc.line, "P113", format!("a `{ty}` rule needs `{}: {}`: {}", ps.name, ps.ty.show(), ps.says));
        }
    }
}

fn value(name: &str, ty: &PType, v: &PValue, file: &str, line: u32, out: &mut Vec<Diagnostic>) {
    match (ty, v) {
        (PType::Text, PValue::Text(_)) | (PType::Int, PValue::Int(_)) | (PType::Bool, PValue::Bool(_)) => {}
        (PType::Enum(members), PValue::Name(n)) => {
            if !members.contains(n) {
                err(out, file, line, "P115", format!("`{n}` is not a value of `{name}` ({})", members.join(", ")));
            }
        }
        (PType::List(t), PValue::List(items)) => {
            for i in items {
                value(name, t, i, file, line, out);
            }
        }
        _ => err(out, file, line, "P114", format!("`{name}` is {}, and {} was written", ty.show(), v.describe())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: language/titles-yield-readable-references [unit]
    #[test]
    fn titles_slug_into_ids() {
        assert_eq!(slug("A logged-out user logs in before the chatbot opens"), "a-logged-out-user-logs-in-before-the-chatbot-opens");
        assert_eq!(slug("Opens the chatbot with source, sourceInfo and message"), "opens-the-chatbot-with-source-sourceinfo-and-message");
        assert_eq!(slug("  Ignores unknown keys!  "), "ignores-unknown-keys");
    }

    #[test]
    fn property_types_parse_and_show() {
        for s in ["Text", "[Text]", "enum{loggedIn, loggedOut}", "[[Int]]"] {
            assert_eq!(PType::parse(s).unwrap().show(), s);
        }
        // The core knows no domain types and no example blocks: a link is Text to it.
        for s in ["Url", "ref", "ref Url", "[ref]", "example{}", "example{input: Text}", "Float", "enum{}"] {
            assert!(PType::parse(s).is_err(), "{s}");
        }
        assert_eq!(PType::parse("Url").unwrap_err(), "`Url` is not a property type: Text, Bool, Int, [T] or enum{a, b}");
    }

    const E2E: &str = r#"{"protocol":"probata.extension/1","types":[{"name":"e2e","says":"A flow.","properties":[
        {"name":"session","type":"enum{loggedIn, loggedOut}","required":true,"says":"Logged in or not."},
        {"name":"open","type":"Text","required":true,"says":"The link."},
        {"name":"expect","type":"[Text]","required":true,"says":"What appears."},
        {"name":"count","type":"Int","required":false}],"evidence":{"globs":["**/*.yaml"]}}]}"#;

    fn diags(name: &str, describe: &str, src: &str) -> Vec<(u32, &'static str, String)> {
        let (root, _) = crate::extension::tests::fake(name, describe, 0);
        let (_, diags) = crate::analyze_at(&[("x.probata".into(), src.into())], &root);
        let mut out: Vec<(u32, &'static str, String)> = diags.into_iter().map(|d| (d.pos.line, d.code, d.message)).collect();
        out.sort();
        out
    }

    #[test]
    fn a_typed_rule_is_checked_against_its_type() {
        let src = "component x;\n\nextension e2e \"ext\"\n\nrule \"Good\": e2e {\n  session: loggedIn\n  open: \"app://x\"\n  expect: [\"A\"]\n  count: 2\n}\n\nrule \"Bad\": e2e {\n  session: maybe\n  open: home\n  expect: \"A\"\n  colour: \"red\"\n  count: \"two\"\n}\n\nrule \"Unknown\": e3e {\n  open: \"app://x\"\n}\n\nrule \"Short\": e2e {\n  session: loggedOut\n  session: loggedIn\n}\n";
        let got: Vec<(u32, &str)> = diags("typecheck", E2E, src).iter().map(|(l, c, _)| (*l, *c)).collect();
        assert_eq!(got, [(13, "P115"), (14, "P114"), (15, "P114"), (16, "P112"), (17, "P114"), (20, "P111"), (24, "P113"), (24, "P113"), (26, "P116")]);
        let all = diags("typecheck-msgs", E2E, src);
        let msg = |line: u32, code: &str| all.iter().find(|d| d.0 == line && d.1 == code).map(|d| d.2.clone()).unwrap();
        assert_eq!(msg(13, "P115"), "`maybe` is not a value of `session` (loggedIn, loggedOut)");
        assert_eq!(msg(14, "P114"), "`open` is Text, and a name was written");
        assert_eq!(msg(15, "P114"), "`expect` is [Text], and a text was written");
        assert!(msg(16, "P112").starts_with("a `e2e` rule has no property `colour` (it has `session`, `open`, `expect`, `count`)"));
        assert!(msg(20, "P111").starts_with("unknown rule type `e3e` (known: e2e, judge, person)"));
    }

    #[test]
    fn a_type_with_a_property_type_the_core_does_not_know_is_refused() {
        for ty in ["Url", "[ref]", "example{input: Text}"] {
            let describe = format!(r#"{{"protocol":"probata.extension/1","types":[{{"name":"unit","properties":[{{"name":"p","type":"{ty}"}}]}}]}}"#);
            let got = diags(&format!("unknown-type-{}", slug(ty)), &describe, "component x;\n\nextension unit \"ext\"\n");
            assert_eq!((got.len(), got[0].0, got[0].1), (1, 3, "P118"), "{ty}");
            assert!(got[0].2.contains("is not a property type"), "{got:?}");
        }
    }

    #[test]
    fn built_in_types_need_no_extension_and_ask_for_a_judgement() {
        let src = "component x;\n\nrule \"Totals read well\": judge {\n  looks at: \"the order summary\"\n  evidence: [\"shots/*.png\"]\n  criteria: [\"The total includes shipping.\"]\n}\n\nrule \"Checked by hand\": person {\n  looks at: \"the QR scan\"\n  across: [\"es\", \"it\"]\n}\n\nrule \"Missing\": person {\n  across: [\"es\"]\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        let got: Vec<(u32, &str)> = diags.iter().map(|d| (d.pos.line, d.code)).collect();
        assert_eq!(got, [(14, "P113")]);
        let rules = &model.components["x"].rules;
        let j = rules[0].judged.as_ref().unwrap();
        assert_eq!((j.by.as_str(), j.evidence.as_slice(), j.criteria.as_slice()), ("agent", &["shots/*.png".to_string()][..], &["The total includes shipping.".to_string()][..]));
        assert_eq!(rules[1].judged.as_ref().unwrap().by, "person");
    }

    #[test]
    fn extension_declarations_are_checked() {
        let src = "component x;\n\nextension e2e \"ext\"\nextension e2e \"ext\"\nextension other \"../ext\"\n";
        let got: Vec<(u32, &str)> = diags("decls", E2E, src).iter().map(|(l, c, _)| (*l, *c)).collect();
        assert_eq!(got, [(4, "P117"), (5, "P117")]);
        // An extension that cannot describe its types, and one that offers a built-in type.
        let got = diags("broken", "not json", "component x;\n\nextension e2e \"ext\"\n");
        assert_eq!((got[0].0, got[0].1), (3, "P118"));
        assert!(got[0].2.contains("not JSON"), "{got:?}");
        let judge = r#"{"protocol":"probata.extension/1","types":[{"name":"judge","properties":[]}]}"#;
        let got = diags("builtin", judge, "component x;\n\nextension mine \"ext\"\n");
        assert_eq!(got, [(3, "P117", "extension `mine` offers type `judge`, which Probata (built in) already offers".to_string())]);
    }

    #[test]
    fn the_deeplink_example_is_checked_through_its_extensions() {
        // The real extensions, run by Python from the example's root.
        let root = std::path::Path::new("examples/deeplink");
        let src = std::fs::read_to_string(root.join("specs/chatbot-deeplink.probata")).unwrap();
        let (model, diags) = crate::analyze_at(&[("chatbot-deeplink.probata".into(), src)], root);
        assert!(diags.is_empty(), "{diags:?}");
        let comp = &model.components["chatbot-deeplink"];
        let ids: Vec<&str> = comp.rules.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "opens-the-chatbot-with-source-sourceinfo-and-message",
                "ignores-unknown-keys",
                "a-logged-out-user-logs-in-before-the-chatbot-opens",
                "opens-on-top-of-the-current-screen"
            ]
        );
        let rules = &comp.rules;
        let check = |name: &str, rule: &Rule, files: Vec<String>| {
            let ext = model.ext_decls.iter().find(|d| d.name == name).unwrap();
            let reference = format!("chatbot-deeplink/{}", rule.id);
            let c = crate::extension::check(ext, root, &reference, rule, &files, &files).unwrap();
            assert_eq!(c.inputs, files);
            c
        };
        // `unit` checks nothing about its text: the cited test passing is the proof.
        let tests = vec!["App/Deeplink/Tests/ChatbotDeeplinkTests.swift".to_string()];
        let c = check("unit", &rules[0], tests.clone());
        assert!(c.findings.is_empty(), "{:?}", c.findings);
        assert_eq!(crate::extension::undecided(&rules[0], &c), ["when", "then", "examples"]);
        // `e2e` on both flows: the complete one covers every property, the other misses `back to`.
        let gaps = |rule: &Rule, flow: &str| {
            let c = check("e2e", rule, vec![flow.to_string()]);
            assert!(crate::extension::undecided(rule, &c).is_empty(), "e2e decides every property");
            c.findings.iter().filter(|f| !f.covered).map(|f| f.property.clone()).collect::<Vec<_>>()
        };
        assert_eq!(gaps(&rules[2], "flows/chatbot_logged_out.yaml"), Vec::<String>::new());
        assert_eq!(gaps(&rules[3], "flows/chatbot_on_top.yaml"), ["back to"]);
        // The logged-out rule is not what the logged-in flow does.
        assert_eq!(gaps(&rules[2], "flows/chatbot_on_top.yaml"), ["session", "expect"]);
    }
}
