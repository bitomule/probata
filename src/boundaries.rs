//! Boundaries: what crosses between a component and its consumers, the rules that promise each
//! crossing, and the component that owns what is left.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::diag::{Diagnostic, Pos};
use crate::model::{Boundary, Component, Model, Rule};
use crate::rules::PValue;

/// The kinds of what crosses a boundary, as its properties name them.
pub const CROSSINGS: [&str; 3] = ["operations", "events", "data"];

fn prop<'a>(b: &'a Boundary, name: &str) -> Option<&'a PValue> {
    b.props.iter().find(|p| p.name == name).map(|p| &p.value)
}

fn list(b: &Boundary, name: &str) -> Vec<String> {
    match prop(b, name) {
        Some(PValue::List(items)) => items.iter().filter_map(|i| match i {
            PValue::Name(n) | PValue::Text(n) => Some(n.clone()),
            _ => None,
        }).collect(),
        _ => vec![],
    }
}

fn text(b: &Boundary, name: &str) -> Option<String> {
    match prop(b, name) {
        Some(PValue::Text(t)) => Some(t.clone()),
        _ => None,
    }
}

/// Every crossing of a boundary: its kind and name, in the order written.
pub fn crossings(b: &Boundary) -> Vec<(&'static str, String)> {
    CROSSINGS.iter().flat_map(|k| list(b, k).into_iter().map(move |n| (*k, n))).collect()
}

/// The contract file a boundary names, if any.
pub fn contract(b: &Boundary) -> Option<String> {
    text(b, "contract")
}

/// The crossings a rule promises, as written in `crosses`.
pub fn crosses(r: &Rule) -> Vec<String> {
    crate::rules::texts(r, "crosses")
}

/// `boundary/name` of the rule's component, or `component/boundary/name` → the component,
/// boundary and crossing it names.
fn target<'a>(comp: &'a str, entry: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    match entry.split('/').collect::<Vec<_>>().as_slice() {
        [b, n] => Some((comp, b, n)),
        [c, b, n] => Some((c, b, n)),
        _ => None,
    }
}

/// Crossing `component/boundary/name` → the rules that cross it.
pub fn crossed_by(model: &Model) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in model.components.values() {
        for r in &c.rules {
            for entry in crosses(r) {
                if let Some((tc, b, n)) = target(&c.id, &entry) {
                    out.entry(format!("{tc}/{b}/{n}")).or_default().push(format!("{}/{}", c.id, r.id));
                }
            }
        }
    }
    out
}

fn err(out: &mut Vec<Diagnostic>, loc: &crate::model::Loc, line: u32, code: &'static str, msg: String) {
    let mut d = Diagnostic::error(Pos { line, col: 1 }, code, msg);
    d.file = loc.file.clone();
    out.push(d);
}

fn relative(t: &str) -> bool {
    !t.trim().is_empty() && !t.starts_with('/') && !t.split('/').any(|p| p == ".." || p == ".")
}

fn check_boundary(model: &Model, c: &Component, b: &Boundary, out: &mut Vec<Diagnostic>) {
    let line_of = |name: &str| b.props.iter().find(|p| p.name == name).map_or(b.loc.line, |p| p.line);
    let mut names = BTreeSet::new();
    for p in &b.props {
        let ok = match (p.name.as_str(), &p.value) {
            ("title" | "compatibility", PValue::Text(t)) => !t.trim().is_empty(),
            ("contract", PValue::Text(t)) => relative(t),
            ("consumers", PValue::List(items)) => !items.is_empty() && items.iter().all(|i| match i {
                PValue::Name(n) => {
                    if !model.components.contains_key(n) {
                        err(out, &b.loc, p.line, "P141", format!("consumer `{n}` of boundary `{}` names no component: quote an outside consumer", b.id));
                    }
                    true
                }
                PValue::Text(t) => !t.trim().is_empty(),
                _ => false,
            }),
            ("writers", PValue::List(items)) => !items.is_empty() && items.iter().all(|i| match i {
                PValue::Name(n) => {
                    if !model.components.contains_key(n) {
                        err(out, &b.loc, p.line, "P141", format!("writer `{n}` of boundary `{}` names no component", b.id));
                    }
                    true
                }
                _ => false,
            }),
            (k, PValue::List(items)) if CROSSINGS.contains(&k) => !items.is_empty() && items.iter().all(|i| match i {
                PValue::Name(n) if crate::model::is_kebab(n) => {
                    if !names.insert(n.clone()) {
                        err(out, &b.loc, p.line, "P140", format!("`{n}` crosses boundary `{}` twice", b.id));
                    }
                    true
                }
                _ => false,
            }),
            _ => {
                err(out, &b.loc, p.line, "P140", format!(
                    "`{}` is not a property of a boundary, or its value is not valid: title and compatibility are text, consumers a list of components or quoted outside consumers, operations, events and data lists of kebab-case names, writers a list of components, contract a quoted relative path",
                    p.name
                ));
                continue;
            }
        };
        if !ok {
            err(out, &b.loc, p.line, "P140", format!("`{}` of boundary `{}` is empty or malformed", p.name, b.id));
        }
    }
    for required in ["title", "consumers", "compatibility"] {
        if prop(b, required).is_none() {
            err(out, &b.loc, b.loc.line, "P140", format!("boundary `{}` needs `{required}`", b.id));
        }
    }
    if CROSSINGS.iter().all(|k| prop(b, k).is_none()) {
        err(out, &b.loc, b.loc.line, "P140", format!("boundary `{}` says what crosses it: give operations, events or data", b.id));
    }
    if prop(b, "writers").is_some() && prop(b, "data").is_none() {
        err(out, &b.loc, line_of("writers"), "P140", format!("boundary `{}` has writers but no data for them to write", b.id));
    }
    let crossed = crossed_by(model);
    for (kind, name) in crossings(b) {
        if !crossed.contains_key(&format!("{}/{}/{name}", c.id, b.id)) {
            let mut d = Diagnostic::warning(Pos { line: b.loc.line, col: 1 }, "W111", format!(
                "boundary `{}` declares {} `{name}`, but no rule crosses it: add `crosses: [\"{}/{name}\"]` to the rule that promises it",
                b.id, kind.trim_end_matches('s'), b.id
            ));
            d.file = b.loc.file.clone();
            out.push(d);
        }
    }
}

fn check_crosses(model: &Model, c: &Component, r: &Rule, out: &mut Vec<Diagnostic>) {
    let Some(p) = r.props.iter().find(|p| p.name == "crosses") else { return };
    let entries = match &p.value {
        PValue::List(items) if !items.is_empty() && items.iter().all(|i| matches!(i, PValue::Text(_))) => crosses(r),
        _ => return err(out, &r.loc, p.line, "P142", "crosses needs a non-empty list of quoted `boundary/name` or `component/boundary/name`".into()),
    };
    for entry in entries {
        let Some((tc, b, n)) = target(&c.id, &entry) else {
            err(out, &r.loc, p.line, "P142", format!("`{entry}` is not `boundary/name` or `component/boundary/name`"));
            continue;
        };
        let found = model.components.get(tc).and_then(|x| x.boundaries.iter().find(|x| x.id == b))
            .is_some_and(|x| crossings(x).iter().any(|(_, name)| name == n));
        if !found {
            err(out, &r.loc, p.line, "P142", format!("`{entry}` names no operation, event or data of a boundary"));
        }
    }
}

/// P140–P143 and W111.
pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    let rest: Vec<&Component> = model.components.values().filter(|c| c.owns_rest.is_some()).collect();
    for c in &rest {
        let loc = c.owns_rest.as_ref().unwrap();
        if rest.len() > 1 {
            let others: Vec<&str> = rest.iter().filter(|x| x.id != c.id).map(|x| x.id.as_str()).collect();
            err(&mut out, loc, loc.line, "P143", format!("`{}` owns the rest, and so does `{}`: one component owns what is left", c.id, others.join("`, `")));
        }
        if !c.owns.is_empty() {
            err(&mut out, loc, loc.line, "P143", format!("`{}` owns the rest: it names no `owns` path of its own", c.id));
        }
    }
    for c in model.components.values() {
        for b in &c.boundaries {
            check_boundary(model, c, b, &mut out);
        }
        for r in &c.rules {
            check_crosses(model, c, r, &mut out);
        }
    }
    out
}

/// A boundary as views and the graph show it.
pub fn json(model: &Model, c: &Component, b: &Boundary) -> Value {
    let crossed = crossed_by(model);
    let crossing = |kind: &str| -> Vec<Value> {
        list(b, kind).into_iter().map(|n| json!({
            "name": n,
            "crossed_by": crossed.get(&format!("{}/{}/{n}", c.id, b.id)).cloned().unwrap_or_default(),
        })).collect()
    };
    let writers = match list(b, "writers") {
        w if w.is_empty() && prop(b, "data").is_some() => vec![c.id.clone()],
        w => w,
    };
    let consumers: Vec<Value> = match prop(b, "consumers") {
        Some(PValue::List(items)) => items.iter().filter_map(|i| match i {
            PValue::Name(n) => Some(json!({ "component": n })),
            PValue::Text(t) => Some(json!({ "outside": t })),
            _ => None,
        }).collect(),
        _ => vec![],
    };
    json!({
        "id": b.id,
        "title": text(b, "title"),
        "provider": c.id,
        "consumers": consumers,
        "operations": crossing("operations"),
        "events": crossing("events"),
        "data": crossing("data"),
        "writers": writers,
        "contract": contract(b),
        "compatibility": text(b, "compatibility"),
        "source": crate::graph::source(&b.loc),
    })
}

/// Whether a component owns a file: by its `owns` paths less its `owns not`, or, for the
/// component that owns the rest, every file no other component owns that is not exempt, a spec
/// or Probata's own state.
pub fn owns(model: &Model, c: &Component, path: &str) -> bool {
    use crate::coverage::path_matches;
    let own = |x: &Component| x.owns.iter().any(|o| path_matches(&o.path, path)) && !x.owns_not.iter().any(|o| path_matches(&o.path, path));
    if c.owns_rest.is_none() {
        return own(c);
    }
    !path.ends_with(".probata")
        && !path.starts_with(".probata/")
        && !c.owns_not.iter().any(|o| path_matches(&o.path, path))
        && !model.components.values().any(|x| x.id != c.id && x.owns_rest.is_none() && own(x))
        && !model.components.values().any(|x| x.exempt.iter().any(|e| path_matches(&e.path, path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const SPEC: &str = r#"component host {
  owns "src/host/"
}

method unit;

boundary method-execution {
  title: "Method execution"
  consumers: [runners, "any compatible runner"]
  operations: [resolve, run]
  events: [result-reported]
  data: [ledger]
  writers: [host]
  contract: "docs/protocol.md"
  compatibility: "Fields are only added; a runner of version 1 keeps working"
}

rule "Resolve" {
  when: "the host asks a runner to resolve checks"
  then: "each check is assigned once"
  verify: [unit]
  crosses: ["method-execution/resolve", "method-execution/run", "method-execution/result-reported"]
}
"#;

    pub(crate) const RUNNERS: &str = "component runners {\n  owns rest\n}\n";

    fn codes(files: &[(&str, &str)]) -> Vec<String> {
        let inputs: Vec<(String, String)> = files.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let (_, diags) = crate::analyze(&inputs);
        diags.iter().map(|d| format!("{}@{}:{}", d.code, d.file, d.pos.line)).collect()
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/declare-a-boundary [unit]
    #[test]
    fn a_boundary_names_its_parties_crossings_contract_and_compatibility() {
        let (model, diags) = crate::analyze(&[("host.probata".into(), SPEC.replace("  writers: [host]\n", "").into()), ("runners.probata".into(), RUNNERS.into())]);
        let real: Vec<_> = diags.iter().filter(|d| d.code != "W111").collect();
        assert!(real.is_empty(), "{diags:?}");
        let c = &model.components["host"];
        let b = json(&model, c, &c.boundaries[0]);
        assert_eq!(b["consumers"], json!([{ "component": "runners" }, { "outside": "any compatible runner" }]));
        assert_eq!(b["writers"], json!(["host"]));
        assert_eq!(b["operations"][0], json!({ "name": "resolve", "crossed_by": ["host/resolve"] }));
        assert_eq!((b["contract"].as_str(), b["provider"].as_str()), (Some("docs/protocol.md"), Some("host")));
        let runners = ("runners.probata", RUNNERS);
        for (from, to, code) in [
            ("  title: \"Method execution\"\n", "", "P140@host.probata:7"),
            ("  compatibility: \"Fields are only added; a runner of version 1 keeps working\"\n", "", "P140@host.probata:7"),
            ("[runners, \"any compatible runner\"]", "[]", "P140@host.probata:9"),
            ("[runners, \"any compatible runner\"]", "[nobody]", "P141@host.probata:9"),
            ("[host]", "[nobody]", "P141@host.probata:13"),
            ("[ledger]", "[ledger, ledger]", "P140@host.probata:12"),
            ("[ledger]", "[\"Ledger\"]", "P140@host.probata:12"),
            ("\"docs/protocol.md\"", "\"../protocol.md\"", "P140@host.probata:14"),
            ("  contract: \"docs/protocol.md\"\n", "  colour: \"red\"\n", "P140@host.probata:14"),
        ] {
            let spec = SPEC.replace(from, to);
            let got: Vec<String> = codes(&[("host.probata", &spec), runners]).into_iter().filter(|c| !c.starts_with("W111")).collect();
            assert_eq!(got, [code], "{to}");
        }
        let none = SPEC.replace("  operations: [resolve, run]\n  events: [result-reported]\n  data: [ledger]\n", "").replace("  writers: [host]\n", "").replace("  crosses: [\"method-execution/resolve\", \"method-execution/run\", \"method-execution/result-reported\"]\n", "");
        assert_eq!(codes(&[("host.probata", &none), runners]), ["P140@host.probata:7"]);
        let writers = SPEC.replace("  data: [ledger]\n", "");
        assert_eq!(codes(&[("host.probata", &writers), runners]), ["P140@host.probata:12"]);
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/rules-say-which-crossings-they-promise [unit]
    #[test]
    fn rules_cross_named_crossings_and_depend_on_other_providers() {
        let runners = |crosses: &str, depends: &str| format!("component runners {{\n  owns rest\n{depends}}}\n\nmethod cli;\n\nrule \"Answer\" {{\n  when: \"asked\"\n  then: \"answers\"\n  verify: [cli]\n  crosses: [{crosses}]\n}}\n");
        let ok = runners("\"host/method-execution/run\"", "  depends on host\n");
        let base: Vec<String> = codes(&[("host.probata", SPEC), ("runners.probata", &ok)]);
        assert_eq!(base, ["W111@host.probata:7"]);
        for (crosses, depends, code) in [
            ("\"host/method-execution/run\"", "", "P091@runners.probata:11"),
            ("\"host/method-execution/fly\"", "  depends on host\n", "P142@runners.probata:12"),
            ("\"method-execution/run\"", "  depends on host\n", "P142@runners.probata:12"),
            ("run", "  depends on host\n", "P142@runners.probata:12"),
        ] {
            let got: Vec<String> = codes(&[("host.probata", SPEC), ("runners.probata", &runners(crosses, depends))]).into_iter().filter(|c| !c.starts_with('W')).collect();
            assert_eq!(got, [code], "{crosses}");
        }
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/a-crossing-without-a-rule-is-a-warning [unit]
    #[test]
    fn every_crossing_needs_a_rule() {
        let (_, diags) = crate::analyze(&[("host.probata".into(), SPEC.into()), ("runners.probata".into(), RUNNERS.into())]);
        let warnings: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("declares data `ledger`") && warnings[0].contains("method-execution/ledger"), "{warnings:?}");
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/approval-diffs-name-the-boundary-that-changed [unit]
    #[test]
    fn a_renamed_boundary_changes_its_component() {
        let analyze = |spec: &str| crate::analyze(&[("host.probata".into(), spec.into()), ("runners.probata".into(), RUNNERS.into())]).0;
        let (before, after) = (analyze(SPEC), analyze(&SPEC.replace("method-execution", "new-boundary")));
        let (change, was) = crate::changes::component_mark(&before, &after, "host");
        assert_eq!(change, "changed");
        let was = was.unwrap();
        let now = crate::changes::component_meaning(&after.components["host"]);
        assert_eq!(was["boundaries"][0]["id"], json!("method-execution"));
        assert_eq!(now["boundaries"][0]["id"], json!("new-boundary"));
        assert_eq!(was["boundaries"][0]["properties"], now["boundaries"][0]["properties"]);
    }

    // spec: boundaries/components-own-what-is-left-and-say-what-they-regenerate/declare-regenerated-files [unit]
    #[test]
    fn regenerated_paths_are_relative() {
        let (model, diags) = crate::analyze(&[("x.probata".into(), "component x {\n  owns \"src/\"\n  regenerates \"src/gen/\"\n}\n".into())]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(model.components["x"].regenerates.iter().map(|o| o.path.as_str()).collect::<Vec<_>>(), ["src/gen/"]);
        for wrong in ["\"../gen/\"", "\"/gen/\"", "src/gen/", "\"\""] {
            let spec = format!("component x {{\n  owns \"src/\"\n  regenerates {wrong}\n}}\n");
            assert_eq!(codes(&[("x.probata", &spec)]), ["P010@x.probata:3"], "{wrong}");
        }
    }

    // spec: boundaries/components-own-what-is-left-and-say-what-they-regenerate/own-the-rest [unit]
    #[test]
    fn the_rest_is_what_no_one_else_owns() {
        let other = "component other {\n  owns rest\n}\n";
        let (model, diags) = crate::analyze(&[
            ("host.probata".into(), "component host {\n  owns \"src/host/\"\n  exempt \"docs/\"\n}\n".into()),
            ("runners.probata".into(), "component runners {\n  owns rest\n  owns not \"tools/scratch/\"\n}\n".into()),
        ]);
        assert!(diags.is_empty(), "{diags:?}");
        let rest = &model.components["runners"];
        let got: Vec<bool> = ["src/host/a.rs", "src/runner/b.rs", "docs/x.md", "specs/a.probata", ".probata/ledger/x.json", "tools/scratch/y", "BUILD"]
            .iter().map(|f| owns(&model, rest, f)).collect();
        assert_eq!(got, [false, true, false, false, false, false, true]);
        assert_eq!(codes(&[("runners.probata", RUNNERS), ("other.probata", other)]), ["P143@other.probata:2", "P143@runners.probata:2"]);
        assert_eq!(codes(&[("runners.probata", "component runners {\n  owns rest\n  owns \"src/\"\n}\n")]), ["P143@runners.probata:2"]);
    }
}
