// implements: boundaries
//! Boundaries: what crosses between a component and its consumers, the rules that promise each
//! crossing.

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

fn check_boundary(model: &Model, crossed: &BTreeMap<String, Vec<String>>, c: &Component, b: &Boundary, out: &mut Vec<Diagnostic>) {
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
    for (kind, name) in crossings(b) {
        if !crossed.contains_key(&format!("{}/{}/{name}", c.id, b.id)) {
            let mut d = Diagnostic::warning(Pos { line: b.loc.line, col: 1 }, "W111", format!(
                "boundary `{}` declares {} `{name}`, but no rule crosses it: add `Crosses: {}/{name}` to the description of the scenario that promises it",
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

/// P140–P142 and W111.
pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    let crossed = crossed_by(model);
    for c in model.components.values() {
        for b in &c.boundaries {
            check_boundary(model, &crossed, c, b, &mut out);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The project file: the methods the specs below use.
    pub const PROJECT: &str = "[method.unit]\n\n[method.cli]\n";

    pub const SPEC: &str = "Feature: Host\n\n  @unit\n  Scenario: Resolve\n    Crosses: method-execution/resolve\n    Crosses: method-execution/run\n    Crosses: method-execution/result-reported\n    When the host asks a runner to resolve checks\n    Then each check is assigned once\n";

    pub const SPEC_TOML: &str = "[boundary.method-execution]\ntitle = \"Method execution\"\nconsumers = [\"runners\", { outside = \"any compatible runner\" }]\noperations = [\"resolve\", \"run\"]\nevents = [\"result-reported\"]\ndata = [\"ledger\"]\nwriters = [\"host\"]\ncontract = \"docs/protocol.md\"\ncompatibility = \"Fields are only added; a runner of version 1 keeps working\"\n";

    pub const RUNNERS: &str = "Feature: Runners\n";

    /// The files of `host` and `runners`, with `toml` for the boundary of `host`.
    fn files<'a>(toml: &'a str, spec: &'a str) -> [(&'static str, &'a str); 4] {
        [("probata.toml", PROJECT), ("host.feature", spec), ("host.toml", toml), ("runners.feature", RUNNERS)]
    }

    fn analyze(files: &[(&str, &str)]) -> (crate::model::Model, Vec<Diagnostic>) {
        let inputs: Vec<(String, String)> = files.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        crate::analyze(&inputs)
    }

    fn codes(files: &[(&str, &str)]) -> Vec<String> {
        analyze(files).1.iter().map(|d| format!("{}@{}:{}", d.code, d.file, d.pos.line)).collect()
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/declare-a-boundary [unit]
    #[test]
    fn a_boundary_names_its_parties_crossings_contract_and_compatibility() {
        let (model, diags) = analyze(&files(&SPEC_TOML.replace("writers = [\"host\"]\n", ""), SPEC));
        let real: Vec<_> = diags.iter().filter(|d| d.code != "W111").collect();
        assert!(real.is_empty(), "{diags:?}");
        let c = &model.components["host"];
        let b = json(&model, c, &c.boundaries[0]);
        assert_eq!(b["consumers"], json!([{ "component": "runners" }, { "outside": "any compatible runner" }]));
        assert_eq!(b["writers"], json!(["host"]));
        assert_eq!(b["operations"][0], json!({ "name": "resolve", "crossed_by": ["host/resolve"] }));
        assert_eq!((b["contract"].as_str(), b["provider"].as_str()), (Some("docs/protocol.md"), Some("host")));
        let consumers = "[\"runners\", { outside = \"any compatible runner\" }]";
        for (from, to, code) in [
            ("title = \"Method execution\"\n", "", "P140@host.toml:1"),
            ("compatibility = \"Fields are only added; a runner of version 1 keeps working\"\n", "", "P140@host.toml:1"),
            (consumers, "[]", "P140@host.toml:3"),
            (consumers, "[\"nobody\"]", "P141@host.toml:3"),
            ("[\"host\"]", "[\"nobody\"]", "P141@host.toml:7"),
            ("[\"ledger\"]", "[\"ledger\", \"ledger\"]", "P140@host.toml:6"),
            ("[\"ledger\"]", "[\"Ledger\"]", "P140@host.toml:6"),
            ("\"docs/protocol.md\"", "\"../protocol.md\"", "P140@host.toml:8"),
            ("contract = \"docs/protocol.md\"\n", "colour = \"red\"\n", "P140@host.toml:8"),
        ] {
            let toml = SPEC_TOML.replace(from, to);
            let got: Vec<String> = codes(&files(&toml, SPEC)).into_iter().filter(|c| !c.starts_with("W111")).collect();
            assert_eq!(got, [code], "{to}");
        }
        let none = SPEC_TOML.replace("operations = [\"resolve\", \"run\"]\nevents = [\"result-reported\"]\ndata = [\"ledger\"]\n", "").replace("writers = [\"host\"]\n", "");
        let uncrossed = SPEC.replace("    Crosses: method-execution/resolve\n    Crosses: method-execution/run\n    Crosses: method-execution/result-reported\n", "");
        assert_eq!(codes(&files(&none, &uncrossed)), ["P140@host.toml:1"]);
        let writers = SPEC_TOML.replace("data = [\"ledger\"]\n", "");
        assert_eq!(codes(&files(&writers, SPEC)), ["P140@host.toml:6"]);
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/rules-say-which-crossings-they-promise [unit]
    #[test]
    fn rules_cross_named_crossings_and_depend_on_other_providers() {
        let runners = |crosses: &str| format!("Feature: Runners\n\n  @cli\n  Scenario: Answer\n    Crosses: {crosses}\n    When asked\n    Then answers\n");
        let depends = "depends = [\"host\"]\n";
        let all = |crosses: &str, depends: &str| {
            let feature = runners(crosses);
            let mut sources: Vec<(String, String)> = vec![("probata.toml".into(), PROJECT.into()), ("host.feature".into(), SPEC.into()), ("host.toml".into(), SPEC_TOML.into()), ("runners.feature".into(), feature)];
            sources.push(("runners.toml".into(), depends.into()));
            let (_, diags) = crate::analyze(&sources);
            diags.iter().map(|d| format!("{}@{}:{}", d.code, d.file, d.pos.line)).collect::<Vec<_>>()
        };
        assert_eq!(all("host/method-execution/run", depends), ["W111@host.toml:1"]);
        for (crosses, depends, code) in [
            ("host/method-execution/run", "", "P091@runners.feature:5"),
            ("host/method-execution/fly", depends, "P142@runners.feature:5"),
            ("method-execution/run", depends, "P142@runners.feature:5"),
            ("run", depends, "P142@runners.feature:5"),
        ] {
            let got: Vec<String> = all(crosses, depends).into_iter().filter(|c| !c.starts_with('W')).collect();
            assert_eq!(got, [code], "{crosses}");
        }
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/a-crossing-without-a-rule-is-a-warning [unit]
    #[test]
    fn every_crossing_needs_a_rule() {
        let (_, diags) = analyze(&files(SPEC_TOML, SPEC));
        let warnings: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("declares data `ledger`") && warnings[0].contains("method-execution/ledger"), "{warnings:?}");
    }

    // spec: boundaries/components-say-what-crosses-their-boundaries/approval-diffs-name-the-boundary-that-changed [unit]
    #[test]
    fn a_renamed_boundary_changes_its_component() {
        let model = |spec: &str, toml: &str| analyze(&files(toml, spec)).0;
        let (before, after) = (model(SPEC, SPEC_TOML), model(&SPEC.replace("method-execution", "new-boundary"), &SPEC_TOML.replace("method-execution", "new-boundary")));
        let (change, was) = crate::changes::component_mark(&before, &after, "host");
        assert_eq!(change, "changed");
        let was = was.unwrap();
        let now = crate::changes::component_meaning(&after.components["host"]);
        assert_eq!(was["boundaries"][0]["id"], json!("method-execution"));
        assert_eq!(now["boundaries"][0]["id"], json!("new-boundary"));
        assert_eq!(was["boundaries"][0]["properties"], now["boundaries"][0]["properties"]);
    }
}
