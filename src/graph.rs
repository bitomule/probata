// implements: projections
//! `probata graph`: the specs as one graph of data (components, rules, decisions, machine events,
//! tests and their methods, with their states) so a client can draw them at several
//! zoom levels instead of as a wall of text. Probata never draws; renderers do. With a baseline
//! (`--against <rev>`), every item carries its change mark (see `changes`).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::changes::{self, Baseline};
use crate::model::{Component, Decision, Loc, Machine, Model, Rule};
use crate::verify::{self, Context};

pub const SCHEMA: &str = "probata.graph/0";

pub fn source(loc: &Loc) -> Value {
    json!({ "file": loc.file, "line": loc.line })
}

pub fn title(r: &Rule) -> String {
    r.title.clone()
}

/// A rule as the graph shows it, without its tests and states (those need the repository).
pub fn rule_json(comp: &Component, r: &Rule) -> Value {
    let mut v = crate::rules::described(comp, r, json!({
        "ref": format!("{}/{}", comp.id, r.id),
        "component": comp.id,
        "title": r.title,
        "rests_on": r.rests_on.iter().map(|l| &l.path).collect::<Vec<_>>(),
        "source": source(&r.loc),
    }));
    // A convention: the decision it applies to.
    if let Some(l) = &r.applies_to {
        v["applies_to"] = json!(l.path);
    }
    v
}

pub fn decision_json(comp: &Component, d: &Decision, rested_on_by: Vec<String>) -> Value {
    json!({
        "ref": format!("{}/{}", comp.id, d.id),
        "component": comp.id,
        "id": d.id,
        "status": d.status,
        "title": d.title,
        "body": d.body,
        "supersedes": d.supersedes.as_ref().map(|l| &l.path),
        "superseded_by": d.superseded_by.as_ref().map(|l| &l.path),
        "rested_on_by": rested_on_by,
        "source": source(&d.loc),
    })
}

fn component_json(model: &Model, c: &Component) -> Value {
    let mut v = json!({ "id": c.id });
    for (k, x) in changes::component_meaning(c) {
        v[k] = x;
    }
    if !c.boundaries.is_empty() {
        v["boundaries"] = json!(c.boundaries.iter().map(|b| crate::boundaries::json(model, c, b)).collect::<Vec<_>>());
    }
    if let Some(description) = &c.description {
        v["description"] = json!(description);
    }
    v["source"] = json!(c.loc.as_ref().map(source));
    v
}

fn machine_json(c: &Component, m: &Machine) -> Value {
    json!({
        "ref": format!("{}/{}", c.id, m.id), "component": c.id, "id": m.id, "verify": m.methods().collect::<Vec<_>>(),
        "states": m.states.iter().map(|x| json!({ "id": x.id, "initial": x.initial, "final": x.is_final })).collect::<Vec<_>>(),
        "source": source(&m.loc),
    })
}

/// Decision → the rules that rest on it, in model order.
pub fn rested_on_by(model: &Model) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in model.components.values() {
        for r in &c.rules {
            for l in &r.rests_on {
                out.entry(l.path.clone()).or_default().push(format!("{}/{}", c.id, r.id));
            }
        }
    }
    out
}

/// A file that tests: one linked to a method, or one that implements nothing. Production code that
/// marks a rule is not a test.
fn is_test(cx: &Context, file: &str) -> bool {
    !cx.direct.values().any(|files| crate::impact::binds(files, file))
}

/// The whole graph. With a verification context (the files under the root were read), every rule,
/// event and test carries its state, computed by the same code as `probata status`; without one,
/// states are `null` and no test is known. With a baseline, every item carries its change mark.
pub fn graph(model: &Model, cx: Option<&Context>, base: Option<&Baseline>) -> Result<Value, String> {
    let rested = rested_on_by(model);
    let records=cx.map(crate::reviews::history).unwrap_or_default();
    let mut states = BTreeMap::new();
    let mut artifact_cache = BTreeMap::new();
    let mut method_tests: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if let Some(cx) = cx {
        // A single file can participate in several methods with different runners and states.
        cx.memoize_hashes();
        for status in verify::status(cx)? {
            states.insert(status.reference.clone(), status);
        }
        for (reference, methods) in &cx.method_links {
            let c = &model.components[reference.split('/').next().unwrap_or_default()];
            let Some(evaluation) = verify::evaluation(cx, c, reference)? else { continue };
            for (method, locations) in methods.iter().filter(|(m, _)| m.as_str() != "manual") {
                let mut lines: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
                for location in locations {
                    let (file, line) = location.rsplit_once(':').expect("file:line");
                    lines.entry(file).or_default().push(line.parse().expect("line number"));
                }
                let runner = model.runners.get(method).map(|d| &d.path);
                let artifacts = evaluation.artifacts(cx, method, &mut artifact_cache)?;
                for (file, numbers) in lines {
                    let mut link = json!({
                        "rule": reference, "method": method, "lines": numbers,
                        "runner": runner, "state": evaluation.method_state(method),
                    });
                    if !artifacts.is_empty() { link["artifacts"] = json!(artifacts); }
                    method_tests.entry(file.into()).or_default().push(link);
                }
            }
        }
    }
    let test_file = |cx: &Context, f: &str| method_tests.contains_key(f) || is_test(cx, f);
    let tests_of = |unit: &str| -> Vec<String> {
        let Some(cx) = cx else { return vec![] };
        cx.cites.iter().filter(|(f, us)| us.contains(unit) && test_file(cx, f)).map(|(f, _)| f.clone()).collect()
    };
    let state = |unit: &str| match states.get(unit) {
        Some(s) => (json!(s.state), json!(s.why)),
        None => (Value::Null, Value::Null),
    };
    let old = base.map(|b| &b.model);
    let pairs = old.map(|o| changes::rule_pairs(o, model));
    let (mut rules, mut events, mut decisions, mut components, mut machines) = (vec![], vec![], vec![], vec![], vec![]);
    for c in model.components.values() {
        let mut v = component_json(model, c);
        if let Some(o) = old {
            changes::put(&mut v, changes::component_mark(o, model, &c.id));
        }
        components.push(v);
        for r in &c.rules {
            let reference = format!("{}/{}", c.id, r.id);
            let mut v = rule_json(c, r);
            if let Some(files)=cx.and_then(|cx|cx.implementations.get(&reference)){
                v["implementation_files"]=json!(files);
            }
            if let Some(cited) = cx.and_then(|cx| cx.documents.get(&reference)) {
                v["documents"] = json!(cited);
            }
            let (s, why) = state(&reference);
            v["tests"] = json!(tests_of(&reference));
            v["state"] = s;
            v["why"] = why;
            if let Some(parent) = &r.parent { v["parent"] = json!(parent); }
            if r.has_children {
                v["composition"]=json!("unreviewed");
                if let Some(cx)=cx {
                    let review=crate::reviews::composition(cx,c,r)?;
                    v["composition"]=json!(review.state);
                    crate::reviews::attach(&mut v,&records,"composition",Some(&review.fingerprint),Some(review.state));
                }
            }
            if let Some(o) = old {
                changes::put_rule(&mut v, o, model, pairs.as_ref().expect("a baseline is paired"), &reference);
            }
            rules.push(v);
        }
        for d in &c.decisions {
            let reference = format!("{}/{}", c.id, d.id);
            let mut v = decision_json(c, d, rested.get(&reference).cloned().unwrap_or_default());
            if let Some(o) = old {
                changes::put(&mut v, changes::decision_mark(o, model, pairs.as_ref().expect("a baseline is paired"), &reference));
            }
            decisions.push(v);
        }
        for m in &c.machines {
            machines.push(machine_json(c, m));
            let mut seen = BTreeSet::new();
            for t in m.transitions.iter().filter(|t| seen.insert(t.event.clone())) {
                let reference = format!("{}/{}/{}", c.id, m.id, t.event);
                let (s, why) = state(&reference);
                let mut v = json!({
                    "ref": reference, "component": c.id, "machine": m.id, "event": t.event,
                    "transitions": changes::event_meaning(m, &t.event)["transitions"],
                    "tests": tests_of(&reference), "state": s, "why": why,
                });
                if let Some(o) = old {
                    changes::put(&mut v, changes::event_mark(o, model, &c.id, &m.id, &t.event));
                }
                events.push(v);
            }
        }
    }
    // What the baseline had and the working tree does not, with its old content.
    if let Some(o) = old {
        let o_rested = rested_on_by(o);
        let now_events = changes::event_refs(model);
        for c in o.components.values() {
            if !model.components.contains_key(&c.id) {
                let mut v = component_json(o, c);
                changes::put(&mut v, ("removed", None));
                components.push(v);
            }
            for r in c.rules.iter().filter(|r| changes::rule_gone(model, pairs.as_ref().expect("a baseline is paired"), &format!("{}/{}", c.id, r.id))) {
                let mut v = rule_json(c, r);
                v["tests"] = json!([]);
                v["state"] = Value::Null;
                v["why"] = Value::Null;
                changes::put(&mut v, ("removed", None));
                rules.push(v);
            }
            for d in c.decisions.iter().filter(|d| changes::decision_gone(model, pairs.as_ref().expect("a baseline is paired"), &format!("{}/{}", c.id, d.id))) {
                let reference = format!("{}/{}", c.id, d.id);
                let mut v = decision_json(c, d, o_rested.get(&reference).cloned().unwrap_or_default());
                changes::put(&mut v, ("removed", None));
                decisions.push(v);
            }
            for m in c.machines.iter().filter(|m| changes::find_machine(model, &c.id, &m.id).is_none()) {
                let mut v = machine_json(c, m);
                changes::put(&mut v, ("removed", None));
                machines.push(v);
            }
        }
        for (c, m, e) in changes::event_refs(o) {
            if now_events.contains(&(c.clone(), m.clone(), e.clone())) {
                continue;
            }
            let Some(mc) = changes::find_machine(o, &c, &m) else { continue };
            events.push(json!({
                "ref": format!("{c}/{m}/{e}"), "component": c, "machine": m, "event": e,
                "transitions": changes::event_meaning(mc, &e)["transitions"],
                "tests": [], "state": null, "why": null, "change": "removed",
            }));
        }
    }
    let mut tests = vec![];
    if let Some(cx) = cx {
        for (f, units) in cx.cites.iter().filter(|(f, _)| test_file(cx, f)) {
            let mut test = json!({ "file": f, "cites": units });
            if let Some(methods) = method_tests.get(f) {
                test["methods"] = json!(methods);
            }
            tests.push(test);
        }
    }
    let against = base.map(|b| changes::summarize(b, model, cx));
    if let Some((_, counts)) = &against {
        for c in &mut components {
            c["counts"] = counts[c["id"].as_str().unwrap_or_default()].clone();
        }
    }
    let mut out = json!({
        "schema": SCHEMA,
        "components": components,
        "rules": rules,
        "decisions": decisions,
        "machines": machines,
        "events": events,
        "tests": tests,
    });
    if let Some((summary, _)) = against {
        out["against"] = summary;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "[runner.unit]\n";

    const FEATURE: &str = "@unit\nFeature: X\n\n  Scenario: Top\n    When a buyer pays\n    Then The buyer is protected.\n\n  @decision:hold-payments\n  Scenario: Release\n    When the buyer confirms\n    Then release the payment\n";

    const ADR: &str = "---\ntitle: Hold every payment until the buyer confirms\n---\nBuyers pay strangers.\n";

    /// The model of a project: its methods, one feature and its ADR.
    fn read(feature: &str, adr: &str) -> (crate::model::Model, Vec<crate::diag::Diagnostic>) {
        crate::analyze(&[("probata.toml".into(), PROJECT.into()), ("x.feature".into(), feature.into()), ("adr/hold-payments.md".into(), adr.into())])
    }

    fn rule(g: &Value, r: &str) -> Value {
        g["rules"].as_array().unwrap().iter().find(|x| x["ref"] == json!(r)).unwrap().clone()
    }

    #[test]
    fn the_graph_holds_rules_and_decisions() {
        let (model, diags) = read(FEATURE, ADR);
        assert!(diags.is_empty(), "{diags:?}");
        let g = graph(&model, None, None).unwrap();
        assert_eq!(g["schema"], json!("probata.graph/0"));
        assert_eq!(rule(&g, "x/release")["rests_on"], json!(["x/hold-payments"]));
        assert_eq!(rule(&g, "x/release")["title"], json!("Release"));
        assert_eq!(rule(&g, "x/release")["properties"]["then"], json!("release the payment"));
        assert_eq!(
            g["decisions"],
            json!([{ "ref": "x/hold-payments", "component": "x", "id": "hold-payments", "status": "accepted", "title": "Hold every payment until the buyer confirms", "body": "\nBuyers pay strangers.\n", "supersedes": null, "superseded_by": null, "rested_on_by": ["x/release"], "source": { "file": "adr/hold-payments.md", "line": 1 } }])
        );
        // Without a repository, no state and no test; without a baseline, no mark.
        assert_eq!(rule(&g, "x/top")["state"], Value::Null);
        assert_eq!(rule(&g, "x/top")["tests"], json!([]));
        assert!(rule(&g, "x/top").get("change").is_none() && g.get("against").is_none());
        assert_eq!(g["tests"], json!([]));
        assert_eq!(g["machines"], json!([]));
        assert_eq!(rule(&g, "x/release")["source"], json!({ "file": "x.feature", "line": 9 }));
        assert_eq!(g["components"][0]["source"], json!({ "file": "x.feature", "line": 2 }));
    }

    #[test]
    fn against_a_baseline_every_item_is_marked() {
        let (before, _) = read(FEATURE, ADR);
        let head = FEATURE
            .replace("Then release the payment", "Then release the payment to the seller")
            .replace("  Scenario: Top", "  Scenario: Extra\n    When w\n    Then x\n\n  Scenario: Top");
        let (after, diags) = read(&head, &ADR.replace("Buyers pay strangers.", "Buyers pay people they do not know."));
        assert!(diags.is_empty(), "{diags:?}");
        let base = Baseline { rev: "HEAD".into(), model: before, errors: 0 };
        let g = graph(&after, None, Some(&base)).unwrap();
        assert_eq!(rule(&g, "x/top")["change"], json!("unchanged"));
        assert_eq!(rule(&g, "x/extra")["change"], json!("new"));
        assert_eq!(rule(&g, "x/release")["change"], json!("changed"));
        assert_eq!(rule(&g, "x/release")["was"]["properties"]["then"], json!("release the payment"));
        assert_eq!(g["decisions"][0]["change"], json!("changed"));
        assert_eq!(g["decisions"][0]["was"], json!({ "body": "\nBuyers pay strangers.\n" }));
        assert_eq!(g["components"][0]["change"], json!("unchanged"));
        assert_eq!(g["against"]["counts"]["rules"], json!({ "new": 1, "changed": 1, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 1 }));
        assert_eq!(g["against"]["counts"]["decisions"], json!({ "new": 0, "changed": 1, "moved": 0, "removed": 0, "unchanged": 0 }));
        // A removed rule stays in the graph with its old content.
        let gone = graph(&base.model, None, Some(&Baseline { rev: "HEAD".into(), model: after, errors: 0 })).unwrap();
        assert_eq!(rule(&gone, "x/extra")["change"], json!("removed"));
        assert_eq!(rule(&gone, "x/extra")["properties"]["then"], json!("x"));
    }

    #[test]
    fn machines_and_their_events_are_in_the_graph() {
        let toml = "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid\", \"shipped!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }, { event = \"ship\", from = \"paid\", to = \"shipped\" }]\n";
        let feature = FEATURE.replace("@decision:hold-payments\n  ", "");
        let files = |toml: &str| [("probata.toml", PROJECT), ("x.feature", feature.as_str()), ("x.toml", toml)].map(|(n, t)| (n.to_string(), t.to_string()));
        let (model, diags) = crate::analyze(&files(toml));
        assert!(diags.is_empty(), "{diags:?}");
        let g = graph(&model, None, None).unwrap();
        assert_eq!(g["machines"][0]["ref"], json!("x/Order"));
        let events: Vec<&str> = g["events"].as_array().unwrap().iter().map(|e| e["ref"].as_str().unwrap()).collect();
        assert_eq!(events, ["x/Order/pay", "x/Order/ship"]);
        let (before, _) = crate::analyze(&files(&toml.replace(", { event = \"ship\", from = \"paid\", to = \"shipped\" }", "")));
        let g = graph(&model, None, Some(&Baseline { rev: "HEAD".into(), model: before, errors: 0 })).unwrap();
        let ship = g["events"].as_array().unwrap().iter().find(|e| e["ref"] == json!("x/Order/ship")).unwrap();
        assert_eq!(ship["change"], json!("new"));
    }
}

#[cfg(test)]
mod nested_tests {
    // spec: language/authors-can-name-rules-and-find-naming-mistakes/child-rules-extend-their-parent-s-reference
    #[test]
    fn child_references_extend_their_parents() {
        let src = "@unit\n@spec:x.parent\nFeature: Parent\n\n  Rule: Middle\n    Scenario: Leaf\n      When input\n      Then output\n";
        let (m, d) = crate::analyze(&[("probata.toml".into(), "[runner.unit]\n".into()), ("parent.feature".into(), src.into())]);
        assert!(d.is_empty(), "{d:?}");
        let g = super::graph(&m, None, None).unwrap();
        let rules = &g["rules"];
        assert_eq!(rules[2]["ref"], "x/parent/middle/leaf");
        assert_eq!(rules[2]["parent"], "x/parent/middle");
        assert_eq!(rules[1]["ref"], "x/parent/middle");
        assert_eq!(rules[1]["parent"], "x/parent");
        assert_eq!(rules[0]["composition"], "unreviewed");
        assert!(rules[0]["tests"].as_array().unwrap().is_empty());
    }
}
