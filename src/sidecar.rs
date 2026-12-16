// implements: language
//! What a `.feature` file has no place for: the project's methods and runners, a component's
//! dependencies, exemptions, terms, boundaries and state machines, and its ADRs.
//!
//! - `probata.toml` holds `[method.<name>]` (`uses = "package/capability"`, or
//!   `judged = "agent" | "person" | "capture" | "video"` and `by`) and `[runner.<method>]`
//!   (`path`, and every other key a setting).
//! - `<name>.toml` beside `<name>.feature` holds, for that feature's component, `depends`, `exempt`,
//!   `[term.<id>]`, `[boundary.<id>]` and `[machine.<Name>]`.
//! - `adr/<id>.md` is an ADR: Markdown with front matter (`title`, optionally `supersedes` and
//!   `component`).
//!
//! The order of the tables is the order of the model, as in a `.probata` file.

use toml::{Table, Value};

use crate::diag::Pos;
use crate::lexer::{Tok, Token};
use crate::model::{Builder, Component, Decision, Loc, Machine, State, Transition, is_kebab, is_type_name};
use crate::syntax::{Item, Stmt};

/// The name of the project's file for methods and runners.
pub const PROJECT: &str = "probata.toml";

fn at(line: u32) -> Pos {
    Pos { line, col: 1 }
}

fn token(tok: Tok, line: u32) -> Token {
    Token { tok, pos: at(line) }
}

fn word(w: &str, line: u32) -> Token {
    token(Tok::Word(w.to_string()), line)
}

fn stmt(head: Vec<Token>, line: u32) -> Stmt {
    Stmt { head, body: None, leading: vec![], trailing: None, pos: at(line), end_line: line, blank_before: false, props: None, bare: false }
}

/// The line of a table or a key, as written in the file; the first line when it cannot be found.
fn line_of(src: &str, path: &[&str]) -> u32 {
    let dotted = path.join(".");
    let table = |l: &str| l.starts_with(&format!("[{dotted}]")) || l.starts_with(&format!("[{dotted}.")) || l.starts_with(&format!("[[{dotted}]]"));
    let key = |l: &str| path.len() == 1 && l.strip_prefix(path[0]).is_some_and(|rest| rest.trim_start().starts_with('='));
    src.lines().position(|l| table(l.trim()) || key(l.trim())).map_or(1, |i| i as u32 + 1)
}

fn parse(b: &mut Builder, src: &str) -> Option<Table> {
    match src.parse::<Table>() {
        Ok(t) => Some(t),
        Err(e) => {
            let line = e.span().map_or(1, |s| src[..s.start.min(src.len())].matches('\n').count() as u32 + 1);
            b.err(at(line), "G010", format!("not valid TOML: {}", e.message()));
            None
        }
    }
}

fn strings(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::String(s) => Some(vec![s.clone()]),
        Value::Array(items) => items.iter().map(|i| i.as_str().map(str::to_string)).collect(),
        _ => None,
    }
}

/// A scalar or a list of scalars as the tokens of a property value.
fn value_tokens(v: &Value, line: u32, names: bool) -> Option<Vec<Token>> {
    let scalar = |v: &Value| match v {
        Value::String(s) if names => Some(token(Tok::Word(s.clone()), line)),
        Value::String(s) => Some(token(Tok::Str(s.clone()), line)),
        Value::Integer(n) => Some(word(&n.to_string(), line)),
        Value::Boolean(x) => Some(word(&x.to_string(), line)),
        // `{ outside = "an outside consumer" }` is a text where the others are names.
        Value::Table(t) if names && t.len() == 1 => t.get("outside").and_then(Value::as_str).map(|s| token(Tok::Str(s.to_string()), line)),
        _ => None,
    };
    match v {
        Value::Array(items) => {
            let mut out = vec![token(Tok::Punct("["), line)];
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(token(Tok::Punct(","), line));
                }
                out.push(scalar(item)?);
            }
            out.push(token(Tok::Punct("]"), line));
            Some(out)
        }
        other => scalar(other).map(|t| vec![t]),
    }
}

fn item(name: &str, value: Vec<Token>, line: u32) -> Item {
    Item { name: name.to_string(), pos: at(line), value, leading: vec![], trailing: None, end_line: line, blank_before: false }
}

/// `probata.toml`: the project's methods and runners.
pub fn project(b: &mut Builder, src: &str) {
    b.model.project_files.push(b.file.clone());
    let Some(table) = parse(b, src) else { return };
    // The facts go to no component: `top` only needs one to carry the `depends` and `exempt` that
    // this file does not hold.
    let mut holder = Component::default();
    for (key, value) in &table {
        let line = line_of(src, &[key]);
        let Some(entries) = value.as_table().filter(|_| matches!(key.as_str(), "method" | "runner")) else {
            b.err(at(line), "G011", format!("`{key}`: {PROJECT} holds `[method.<name>]` and `[runner.<method>]` tables"));
            continue;
        };
        for (name, entry) in entries {
            let line = line_of(src, &[key, name]);
            let Some(entry) = entry.as_table() else {
                b.err(at(line), "G011", format!("`{key}.{name}` is a table"));
                continue;
            };
            let s = if key == "method" { method(b, name, entry, line) } else { runner(b, name, entry, line) };
            if let Some(s) = s {
                b.top(&mut holder, &s);
            }
        }
    }
}

fn method(b: &mut Builder, name: &str, entry: &Table, line: u32) -> Option<Stmt> {
    let get = |key: &str| entry.get(key).and_then(Value::as_str);
    let known = entry.keys().all(|k| matches!(k.as_str(), "uses" | "judged" | "by")) && entry.keys().all(|k| get(k).is_some());
    if !known || (entry.contains_key("by") && !entry.contains_key("judged")) {
        b.err(at(line), "G011", format!("`method.{name}` holds `uses = \"package/capability\"`, or `judged = \"agent\" | \"person\" | \"capture\" | \"video\"` with an optional `by`"));
        return None;
    }
    let mut head = vec![word("method", line), word(name, line)];
    for key in ["uses", "judged", "by"] {
        if let Some(value) = get(key) {
            head.extend([word(key, line), word(value, line)]);
        }
    }
    Some(stmt(head, line))
}

fn runner(b: &mut Builder, name: &str, entry: &Table, line: u32) -> Option<Stmt> {
    let Some(path) = entry.get("path").and_then(Value::as_str) else {
        b.err(at(line), "G011", format!("`runner.{name}` needs `path = \"<its executable, relative to the root>\"`"));
        return None;
    };
    let mut s = stmt(vec![word("runner", line), word(name, line), token(Tok::Str(path.to_string()), line)], line);
    s.bare = true;
    let mut items = vec![];
    for (key, value) in entry.iter().filter(|(k, _)| *k != "path") {
        match value_tokens(value, line, false) {
            Some(tokens) => items.push(item(key, tokens, line)),
            None => b.err(at(line), "G011", format!("`runner.{name}.{key}` is a text, a number, true or false, or a list of them")),
        }
    }
    s.props = Some(items);
    Some(s)
}

/// `<name>.toml`: what the component of `<name>.feature` has beside its rules.
pub fn component(b: &mut Builder, id: &str, src: &str) {
    let Some(table) = parse(b, src) else { return };
    let mut comp = b.open_component(id, 1);
    for (key, value) in &table {
        let line = line_of(src, &[key]);
        match key.as_str() {
            "depends" | "exempt" => match strings(value) {
                Some(items) => {
                    for text in items {
                        let head = if key == "depends" {
                            vec![word("depends", line), word("on", line), word(&text, line)]
                        } else {
                            vec![word("exempt", line), token(Tok::Str(text), line)]
                        };
                        b.top(&mut comp, &stmt(head, line));
                    }
                }
                None => b.err(at(line), "G011", format!("`{key}` is a list of texts")),
            },
            "term" | "boundary" | "machine" => match value.as_table() {
                Some(entries) => {
                    for (name, entry) in entries {
                        let line = line_of(src, &[key, name]);
                        match entry.as_table() {
                            Some(entry) => match key.as_str() {
                                "term" => term(b, &mut comp, name, entry, line),
                                "boundary" => boundary(b, &mut comp, name, entry, line),
                                _ => machine(b, &mut comp, name, entry, line, src),
                            },
                            None => b.err(at(line), "G011", format!("`{key}.{name}` is a table")),
                        }
                    }
                }
                None => b.err(at(line), "G011", format!("`{key}` holds `[{key}.<name>]` tables")),
            },
            _ => b.err(at(line), "G011", format!("`{key}`: a component's file holds `depends`, `exempt`, `[term.<id>]`, `[boundary.<id>]` and `[machine.<Name>]`")),
        }
    }
    b.close_component(comp);
}

fn term(b: &mut Builder, comp: &mut Component, id: &str, entry: &Table, line: u32) {
    let mut says = stmt(vec![word("says", line)], line);
    match entry.get("says").and_then(Value::as_str).filter(|_| entry.len() == 1) {
        Some(text) => says.head.push(token(Tok::Str(text.to_string()), line)),
        None => return b.err(at(line), "G011", format!("`term.{id}` holds `says = \"…\"` and nothing else")),
    }
    let mut s = stmt(vec![word("term", line), word(id, line)], line);
    s.body = Some(vec![says]);
    b.top(comp, &s);
}

fn boundary(b: &mut Builder, comp: &mut Component, id: &str, entry: &Table, line: u32) {
    let mut s = stmt(vec![word("boundary", line), word(id, line)], line);
    s.bare = true;
    let mut items = vec![];
    for (key, value) in entry {
        let names = matches!(key.as_str(), "consumers" | "writers" | "operations" | "events" | "data");
        match value_tokens(value, line, names) {
            Some(tokens) => items.push(item(key, tokens, line)),
            None => b.err(at(line), "G011", format!("`boundary.{id}.{key}` is a text or a list; an outside consumer is `{{ outside = \"…\" }}`")),
        }
    }
    s.props = Some(items);
    b.top(comp, &s);
}

fn machine(b: &mut Builder, comp: &mut Component, id: &str, entry: &Table, line: u32, src: &str) {
    if !is_type_name(id) {
        b.err(at(line), "P011", format!("`{id}` is not a valid machine name: use a type name like `Plan`"));
    }
    let mut m = Machine { id: id.to_string(), verify: vec![], verify_line: 0, states: vec![], transitions: vec![], loc: Loc { file: b.file.clone(), line } };
    let mut states_line = None;
    for (key, value) in entry {
        let here = line_of(src, &[key]).max(line);
        match (key.as_str(), value) {
            ("verify", v) => match strings(v).filter(|names| !names.is_empty()) {
                Some(names) => {
                    m.verify_line = here;
                    for n in names {
                        if m.verify.contains(&n) {
                            b.err(at(here), "P119", "`verify` lists distinct method names");
                        } else {
                            m.verify.push(n);
                        }
                    }
                }
                None => b.err(at(here), "P119", "a machine says which methods prove its events: `verify = [\"unit\"]`"),
            },
            ("states", v) => match strings(v) {
                Some(names) => {
                    states_line = Some(here);
                    for w in names {
                        // `a*` initial, `a!` final, `a*!` both.
                        let sid = w.trim_end_matches(['*', '!']).to_string();
                        let marks = &w[sid.len()..];
                        if !is_kebab(&sid) {
                            b.err(at(here), "P011", format!("`{sid}` is not a valid state name: use kebab-case"));
                        }
                        if m.states.iter().any(|x| x.id == sid) {
                            b.err(at(here), "P060", format!("state `{sid}` is declared twice"));
                            continue;
                        }
                        m.states.push(State { id: sid, initial: marks.contains('*'), is_final: marks.contains('!') });
                    }
                }
                None => b.err(at(here), "P061", "states are listed as `states = [\"a*\", \"b\", \"c!\"]` (* initial, ! final)"),
            },
            ("transitions", Value::Array(items)) => {
                for t in items {
                    let Some(t) = t.as_table() else {
                        b.err(at(here), "P062", "a transition is `{ event = \"…\", from = [\"…\"], to = \"…\" }`");
                        continue;
                    };
                    let event = t.get("event").and_then(Value::as_str);
                    let from = t.get("from").and_then(strings).filter(|f| !f.is_empty());
                    let to = t.get("to").and_then(Value::as_str);
                    let guard = t.get("guard").map(|g| g.as_str().map(str::to_string));
                    match (event, from, to, guard.clone()) {
                        (Some(event), Some(from), Some(to), None | Some(Some(_))) if t.keys().all(|k| matches!(k.as_str(), "event" | "from" | "to" | "guard")) => {
                            if !is_kebab(event) {
                                b.err(at(here), "P011", format!("`{event}` is not a valid event name: use kebab-case"));
                            }
                            let guard = guard.flatten().filter(|g| !g.trim().is_empty());
                            let written = format!("event = \"{event}\"");
                            let line = src.lines().enumerate().skip(here as usize - 1).find(|(_, l)| l.contains(&written)).map_or(here, |(i, _)| i as u32 + 1);
                            let loc = Loc { file: b.file.clone(), line };
                            m.transitions.push(Transition { event: event.to_string(), from, to: to.to_string(), guard, loc });
                        }
                        _ => b.err(at(here), "P062", "a transition is `{ event = \"…\", from = [\"…\"], to = \"…\", guard = \"…\" }`: the guard is optional"),
                    }
                }
            }
            _ => b.err(at(here), "P062", "a machine holds `verify`, `states` and `transitions`"),
        }
    }
    match states_line {
        Some(sp) => b.check_machine(&m, at(sp)),
        None => b.err(at(line), "P064", format!("machine `{id}` needs `states = […]`")),
    }
    comp.machines.push(m);
}

/// An ADR as written in Markdown: front matter between `---` lines, then the text.
pub struct Adr {
    pub title: String,
    pub supersedes: Option<(String, u32)>,
    pub component: Option<String>,
    pub body: String,
}

/// The text of an ADR file. The body is kept with a line break on each side, as the `"""` of a
/// `.probata` ADR keeps it, so the same ADR in both has the same fingerprint.
pub fn read_adr(b: &mut Builder, src: &str) -> Option<Adr> {
    let mut lines = src.lines().enumerate();
    if lines.next().map(|(_, l)| l.trim_end()) != Some("---") {
        b.err(at(1), "G012", "an ADR starts with front matter: a `---` line, `title: …`, and a `---` line");
        return None;
    }
    let (mut title, mut supersedes, mut component, mut closed) = (None, None, None, None);
    for (i, l) in lines.by_ref() {
        let line = i as u32 + 1;
        if l.trim_end() == "---" {
            closed = Some(i + 1);
            break;
        }
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        let Some((key, value)) = l.split_once(':') else {
            b.err(at(line), "G012", "front matter lines are `key: value`");
            continue;
        };
        let value = value.trim();
        let value = match (value.chars().next(), value.chars().last()) {
            (Some('"'), Some('"')) | (Some('\''), Some('\'')) if value.len() >= 2 => value[1..value.len() - 1].replace("\\\"", "\""),
            _ => value.to_string(),
        };
        match key.trim() {
            "title" => title = Some(value),
            "supersedes" => supersedes = Some((value, line)),
            "component" => component = Some(value),
            other => b.err(at(line), "G012", format!("front matter `{other}`: an ADR holds `title`, `supersedes` and `component`")),
        }
    }
    let Some(closed) = closed else {
        b.err(at(1), "G012", "the front matter is never closed with a `---` line");
        return None;
    };
    let text: Vec<&str> = src.lines().skip(closed).collect();
    let body = format!("\n{}\n", text.join("\n").trim_matches('\n'));
    Some(Adr { title: title.unwrap_or_default(), supersedes, component, body })
}

/// Adds an ADR to its component.
pub fn decision(b: &mut Builder, component: &str, id: &str, adr: Adr) {
    let mut comp = b.open_component(component, 1);
    if !is_kebab(id) {
        b.err(at(1), "P011", "an ADR identifier must be kebab-case: it is the file's name");
    }
    let supersedes = adr.supersedes.and_then(|(target, line)| {
        let link = Builder::supersedes_link(&target, component, line);
        if link.is_none() {
            b.err(at(line), "P095", "supersedes expects one decision identifier");
        }
        link
    });
    let d = Decision {
        id: id.to_string(),
        status: "accepted".into(),
        supersedes,
        superseded_by: None,
        title: adr.title,
        body: adr.body,
        loc: Loc { file: b.file.clone(), line: 1 },
    };
    b.check_decision(&d, at(1));
    comp.decisions.push(d);
    b.close_component(comp);
}

#[cfg(test)]
mod tests {
    use crate::model::Model;

    fn read(texts: &[(&str, &str)]) -> (Model, Vec<String>) {
        let sources: Vec<(String, String)> = texts.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
        let (model, diags) = crate::analyze(&sources);
        (model, diags.iter().map(|d| format!("{}@{}:{}", d.code, d.file, d.pos.line)).collect())
    }

    const PROJECT: &str = "[method.unit]\nuses = \"bazel/test\"\n\n[method.manual]\n\n[method.review]\njudged = \"agent\"\n\n[method.shot]\nby = \"person\"\njudged = \"capture\"\n\n[method.e2e]\n\n[runner.e2e]\npath = \"tools/e2e\"\ntest = [\"--config=testing\"]\n";
    const FEATURE: &str = "@unit\nFeature: Shop\n\n  Scenario: Pay\n    When a buyer pays\n    Then the order is paid\n";

    // spec: language/a-project-file-and-a-component-file-hold-what-a-feature-has-no-place-for [unit]
    #[test]
    fn the_project_file_declares_methods_and_runners() {
        let (model, diags) = read(&[("probata.toml", PROJECT)]);
        assert_eq!(diags, Vec::<String>::new(), "{diags:?}");
        assert_eq!(model.methods.keys().collect::<Vec<_>>(), ["e2e", "manual", "review", "shot", "unit"]);
        assert_eq!(model.bindings["unit"], "bazel/test");
        assert_eq!((model.judged["review"].kind.as_str(), model.judged["shot"].by.as_str()), ("agent", "person"));
        let runner = &model.runners["e2e"];
        assert_eq!(runner.path, "tools/e2e");
        assert_eq!(runner.settings[0].value.to_json(), serde_json::json!(["--config=testing"]));
    }

    // spec: language/a-project-file-and-a-component-file-hold-what-a-feature-has-no-place-for [unit]
    #[test]
    fn a_component_file_holds_what_a_feature_has_no_place_for() {
        let toml = "depends = [\"pay\"]\nexempt = [\"BUILD.bazel\", \"docs/\"]\n\n[term.plan]\nsays = \"A plan.\"\n\n[boundary.api]\ntitle = \"The API\"\nconsumers = [\"pay\", { outside = \"any client\" }]\noperations = [\"charge\"]\ncompatibility = \"Fields are only added\"\n\n[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = [\"placed\"], to = \"paid\", guard = \"the card is charged\" }]\n";
        let pay = "Feature: Pay\n\n  @unit\n  Scenario: Charge\n    Rests on: x\n    When a\n    Then b\n";
        let (model, diags) = read(&[("specs/probata.toml", PROJECT), ("specs/shop.feature", FEATURE), ("specs/shop.toml", toml), ("specs/pay.feature", &pay.replace("    Rests on: x\n", ""))]);
        let errors: Vec<_> = diags.iter().filter(|d| !d.starts_with('W')).collect();
        assert!(errors.is_empty(), "{diags:?}");
        let shop = &model.components["shop"];
        assert_eq!(shop.depends[0].component, "pay");
        assert_eq!(shop.exempt.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["BUILD.bazel", "docs/"]);
        assert_eq!(shop.terms[0].says, "A plan.");
        assert_eq!(shop.boundaries[0].id, "api");
        let m = &shop.machines[0];
        assert_eq!((m.id.as_str(), m.verify.clone(), m.states.len(), m.transitions[0].guard.as_deref()), ("Order", vec!["unit".to_string()], 2, Some("the card is charged")));
    }

    // spec: language/a-project-file-and-a-component-file-hold-what-a-feature-has-no-place-for [unit]
    #[test]
    fn an_adr_is_markdown_with_front_matter_and_belongs_to_the_feature_beside_its_folder() {
        let adr = "---\ntitle: \"Hold the payment\"\n---\n\nThe shop holds it.\n\nSecond paragraph.\n";
        let (model, diags) = read(&[("specs/probata.toml", PROJECT), ("specs/shop.feature", FEATURE), ("specs/adr/hold.md", adr), ("specs/adr/swap.md", "---\ntitle: Swap\nsupersedes: hold\n---\nBetter.\n")]);
        assert!(diags.is_empty(), "{diags:?}");
        let shop = &model.components["shop"];
        let hold = shop.decisions.iter().find(|d| d.id == "hold").unwrap();
        assert_eq!((hold.title.as_str(), hold.body.as_str(), hold.status.as_str()), ("Hold the payment", "\nThe shop holds it.\n\nSecond paragraph.\n", "superseded"));
        assert_eq!(hold.superseded_by.as_ref().unwrap().path, "shop/swap");
    }

    // spec: language/a-project-file-and-a-component-file-hold-what-a-feature-has-no-place-for [unit]
    #[test]
    fn an_adr_names_its_component_when_several_features_share_the_folder() {
        let other = "@unit\nFeature: Pay\n\n  Scenario: Charge\n    When a\n    Then b\n";
        let adr = "---\ntitle: T\n---\nBody\n";
        let (_, diags) = read(&[("s/probata.toml", PROJECT), ("s/shop.feature", FEATURE), ("s/pay.feature", other), ("s/adr/t.md", adr)]);
        assert_eq!(diags, ["G012@s/adr/t.md:1"]);
        let (model, diags) = read(&[("s/probata.toml", PROJECT), ("s/shop.feature", FEATURE), ("s/pay.feature", other), ("s/adr/t.md", &adr.replace("title: T", "title: T\ncomponent: pay"))]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(model.components["pay"].decisions.len(), 1);
    }

    // spec: language/a-project-file-and-a-component-file-hold-what-a-feature-has-no-place-for [unit]
    #[test]
    fn what_a_file_gets_wrong_is_reported_in_that_file() {
        let (_, diags) = read(&[("probata.toml", "[method.unit]\nuses = [\n"), ("a.feature", FEATURE.replace("Shop", "A").as_str()), ("a.toml", "dependz = [\"x\"]\n"), ("adr/x.md", "no front matter\n")]);
        assert_eq!(diags, ["G010@probata.toml:2", "G011@a.toml:1", "G012@adr/x.md:1", "P113@a.feature:4"].map(String::from).to_vec(), "{diags:?}");
        let (_, diags) = read(&[("probata.toml", "[method.unit]\nuses = \"bazel/test\"\nwhat = \"x\"\n\n[nope.x]\n")]);
        assert_eq!(diags, ["G011@probata.toml:1", "G011@probata.toml:5"]);
    }

    // spec: language/a-project-file-and-a-component-file-hold-what-a-feature-has-no-place-for [unit]
    #[test]
    fn a_toml_file_or_a_markdown_file_is_a_spec_only_beside_its_feature() {
        let names = |l: &[&str]| l.iter().map(std::path::PathBuf::from).collect::<Vec<_>>();
        let all = names(&["a/shop.feature", "a/shop.toml", "a/other.toml", "a/adr/x.md", "b/adr/y.md", "b/Cargo.toml", "probata.toml", "c/probata.toml", "a/x.probata"]);
        assert_eq!(crate::specs_among(&all), [true, true, false, true, false, false, true, true, true]);
        assert!(crate::selects(&[std::path::PathBuf::from("a")], std::path::Path::new("a/adr/x.md")));
        assert!(!crate::selects(&[std::path::PathBuf::from("a")], std::path::Path::new("a/notes/x.md")));
    }
}
