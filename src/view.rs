// implements: projections
//! `probata view`: the views of the model as data. Probata never draws; clients do.
//!
//! Every item carries its full reference (`component/rule`) and its `source`
//! (file and line), so a client that edits a view can send the change back to the model.

use serde_json::{Value, json};

use crate::changes::{self, Baseline};
use crate::model::{Component, Decision, Loc, Machine, Model, Rule};

pub const SCHEMA: &str = "probata.views/0";

fn source(loc: &Loc) -> Value {
    json!({ "file": loc.file, "line": loc.line })
}

fn rule_view(comp: &Component, r: &Rule) -> Value {
    let mut v = crate::rules::described(comp, r, json!({
        "view": "rule",
        "ref": format!("{}/{}", comp.id, r.id),
        "id": r.id,
        "component": comp.id,
        "title": r.title,
        "parent": r.parent,
        "rests_on": r.rests_on.iter().map(|l| &l.path).collect::<Vec<_>>(),
        "source": source(&r.loc),
    }));
    // A convention: the decision it applies to.
    if let Some(l) = &r.applies_to {
        v["applies_to"] = json!(l.path);
    }
    v
}

fn decision_view(comp: &Component, d: &Decision, rested_on_by: Vec<String>) -> Value {
    let mut v = crate::graph::decision_json(comp, d, rested_on_by);
    let mut out = json!({ "view": "decision", "id": d.id });
    for (k, x) in v.as_object_mut().unwrap().iter() {
        out[k] = x.clone();
    }
    out
}

#[cfg(test)]
pub fn views(model: &Model, only: Option<&str>) -> Value {
    views_against(model, only, None, None)
}

/// The views, marked against a baseline when one is given (`view --against <rev>`).
pub fn views_against(model: &Model, only: Option<&str>, base: Option<&Baseline>, cx: Option<&crate::verify::Context>) -> Value {
    let old = base.map(|b| &b.model);
    let pairs = old.map(|o| changes::rule_pairs(o, model));
    let rested = crate::graph::rested_on_by(model);
    let mut out = vec![];
    // A view is wanted when `--ref` names it, its component, or an item it contains
    // (`comp/Machine/event`); a parent rule's reference does not select its children.
    let wanted = |r: &str, items: &[String]| match only {
        None => true,
        Some(o) => r == o || (!o.contains('/') && r.starts_with(&format!("{o}/"))) || items.iter().any(|i| i == o),
    };
    for comp in model.components.values() {
        let refs = |ids: Vec<&str>| ids.into_iter().map(|id| format!("{}/{id}", comp.id)).collect::<Vec<_>>();
        let terms = refs(comp.terms.iter().map(|t| t.id.as_str()).collect());
        if !comp.terms.is_empty() && wanted(&comp.id, &terms) {
            out.push(json!({
                "view": "glossary",
                "ref": comp.id,
                "component": comp.id,
                "terms": comp.terms.iter().map(|t| json!({
                    "ref": format!("{}/{}", comp.id, t.id), "id": t.id, "says": t.says, "source": source(&t.loc),
                })).collect::<Vec<_>>(),
            }));
        }
        for m in &comp.machines {
            let reference = format!("{}/{}", comp.id, m.id);
            let events: Vec<String> = m.transitions.iter().map(|t| format!("{reference}/{}", t.event)).collect();
            if !wanted(&reference, &events) {
                continue;
            }
            let mut v = machine_view(comp, m);
            if let Some(o) = old {
                // Each edge carries the mark of its event; an event the baseline had and this one
                // does not comes back as removed edges.
                for e in v["edges"].as_array_mut().unwrap() {
                    let ev = e["event"].as_str().unwrap_or_default().to_string();
                    changes::put(e, changes::event_mark(o, model, &comp.id, &m.id, &ev));
                }
                if let Some(om) = changes::find_machine(o, &comp.id, &m.id) {
                    for t in om.transitions.iter().filter(|t| !m.transitions.iter().any(|x| x.event == t.event)) {
                        for f in &t.from {
                            v["edges"].as_array_mut().unwrap().push(json!({ "event": t.event, "from": f, "to": t.to, "guard": t.guard, "change": "removed" }));
                        }
                    }
                }
            }
            out.push(v);
        }
        for d in &comp.decisions {
            let reference = format!("{}/{}", comp.id, d.id);
            if !wanted(&reference, &[]) {
                continue;
            }
            let mut v = decision_view(comp, d, rested.get(&reference).cloned().unwrap_or_default());
            if let Some(o) = old {
                changes::put(&mut v, changes::decision_mark(o, model, pairs.as_ref().expect("a baseline is paired"), &reference));
            }
            out.push(v);
        }
        for r in &comp.rules {
            let reference = format!("{}/{}", comp.id, r.id);
            if wanted(&reference, &[]) {
                let mut v = rule_view(comp, r);
                if let Some(o) = old {
                    changes::put_rule(&mut v, o, model, pairs.as_ref().expect("a baseline is paired"), &reference);
                }
                out.push(v);
            }
        }
    }
    // What the baseline had and this model does not, with its old content.
    if let Some(o) = old {
        let o_rested = crate::graph::rested_on_by(o);
        for comp in o.components.values() {
            for r in comp.rules.iter() {
                let reference = format!("{}/{}", comp.id, r.id);
                if !changes::rule_gone(model, pairs.as_ref().expect("a baseline is paired"), &reference) || !wanted(&reference, &[]) {
                    continue;
                }
                let mut v = rule_view(comp, r);
                changes::put(&mut v, ("removed", None));
                out.push(v);
            }
            for d in &comp.decisions {
                let reference = format!("{}/{}", comp.id, d.id);
                if !changes::decision_gone(model, pairs.as_ref().expect("a baseline is paired"), &reference) || !wanted(&reference, &[]) {
                    continue;
                }
                let mut v = decision_view(comp, d, o_rested.get(&reference).cloned().unwrap_or_default());
                changes::put(&mut v, ("removed", None));
                out.push(v);
            }
            for m in comp.machines.iter().filter(|m| changes::find_machine(model, &comp.id, &m.id).is_none()) {
                let reference = format!("{}/{}", comp.id, m.id);
                let events: Vec<String> = m.transitions.iter().map(|t| format!("{reference}/{}", t.event)).collect();
                if !wanted(&reference, &events) {
                    continue;
                }
                let mut v = machine_view(comp, m);
                for e in v["edges"].as_array_mut().unwrap() {
                    changes::put(e, ("removed", None));
                }
                changes::put(&mut v, ("removed", None));
                out.push(v);
            }
        }
    }
    let mut components: Vec<Value> = model.components.values().map(|c| {
        let mut v = component_view(model, c);
        if let Some(o) = old {
            changes::put(&mut v, changes::component_mark(o, model, &c.id));
        }
        v
    }).collect();
    if let Some(o) = old {
        for c in o.components.values().filter(|c| !model.components.contains_key(&c.id)) {
            let mut v = component_view(o, c);
            changes::put(&mut v, ("removed", None));
            components.push(v);
        }
    }
    let against = base.map(|b| changes::summarize(b, model, cx));
    if let Some((_, counts)) = &against {
        for c in &mut components {
            c["counts"] = counts[c["id"].as_str().unwrap_or_default()].clone();
        }
    }
    let mut result = json!({ "schema": SCHEMA, "components": components, "views": out });
    if let Some((summary, _)) = against {
        result["against"] = summary;
    }
    result
}

fn machine_view(comp: &Component, m: &Machine) -> Value {
    let edges: Vec<Value> = m
        .transitions
        .iter()
        .flat_map(|t| {
            t.from.iter().map(move |f| json!({
                "event": t.event, "from": f, "to": t.to, "guard": t.guard, "source": source(&t.loc),
            }))
        })
        .collect();
    json!({
        "view": "state-machine",
        "ref": format!("{}/{}", comp.id, m.id),
        "id": m.id,
        "component": comp.id,
        "states": m.states.iter().map(|s| json!({ "id": s.id, "initial": s.initial, "final": s.is_final })).collect::<Vec<_>>(),
        "edges": edges,
        "source": source(&m.loc),
    })
}

fn component_view(model: &Model, c: &Component) -> Value {
    let mut v = json!({
            "boundaries": c.boundaries.iter().map(|b| crate::boundaries::json(model, c, b)).collect::<Vec<_>>(),
            "id": c.id, "files": c.files,
            "exempt": c.exempt.iter().map(|e| json!({ "path": e.path, "source": source(&e.loc) })).collect::<Vec<_>>(),
            "depends": c.depends.iter().map(|d| &d.component).collect::<Vec<_>>(),
            "rules": c.rules.len(), "machines": c.machines.len(), "decisions": c.decisions.len(),
    });
    if let Some(description) = &c.description {
        v["description"] = json!(description);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "[runner.unit]\n";

    const FEATURE: &str = "@unit\nFeature: X\n\n  Scenario: Decide\n    When bad\n    Then refuse\n";

    const SIDECAR: &str = "exempt = [\"docs/\"]\n\n[machine.M]\nverify = [\"unit\"]\nstates = [\"a*\", \"b!\"]\ntransitions = [{ event = \"go\", from = \"a\", to = \"b\" }]\n";

    fn read(feature: &str, sidecar: &str) -> (crate::model::Model, Vec<crate::diag::Diagnostic>) {
        crate::analyze(&[("probata.toml".into(), PROJECT.into()), ("x.feature".into(), feature.into()), ("x.toml".into(), sidecar.into())])
    }

    fn names(only: &str) -> Vec<String> {
        let (model, diags) = read(FEATURE, SIDECAR);
        assert!(diags.is_empty(), "{diags:?}");
        let v = views(&model, Some(only));
        v["views"].as_array().unwrap().iter().map(|x| format!("{} {}", x["view"].as_str().unwrap(), x["ref"].as_str().unwrap())).collect()
    }

    #[test]
    fn ref_finds_the_views_that_contain_an_item() {
        assert_eq!(names("x/decide"), ["rule x/decide"]);
        assert_eq!(names("x/M"), ["state-machine x/M"]);
        assert_eq!(names("x/M/go"), ["state-machine x/M"]);
        assert_eq!(names("x").len(), 2);
    }

    #[test]
    fn components_list_exemptions_and_dependencies() {
        let (model, _) = read(FEATURE, SIDECAR);
        let c = &views(&model, None)["components"][0];
        assert_eq!(c["exempt"][0]["path"], json!("docs/"));
        assert_eq!(c["exempt"][0]["source"], json!({ "file": "x.toml", "line": 1 }));
        assert_eq!(c["depends"], json!([]));
        assert_eq!(c["files"], json!(["x.feature", "x.toml"]));
    }

    #[test]
    fn against_a_baseline_views_carry_marks_and_keep_what_was_removed() {
        let (before, _) = read(FEATURE, SIDECAR);
        let head = SIDECAR.replace("}]", "}, { event = \"back\", from = \"a\", to = \"b\" }]");
        let (after, diags) = read(&FEATURE.replace("Then refuse", "Then refuse for now"), &head);
        assert!(diags.is_empty(), "{diags:?}");
        let base = Baseline { rev: "HEAD".into(), model: before, errors: 0 };
        let v = views_against(&after, None, Some(&base), None);
        let view = |name: &str| v["views"].as_array().unwrap().iter().find(|x| x["view"] == json!(name)).unwrap().clone();
        let rule = view("rule");
        assert_eq!(rule["change"], json!("changed"));
        assert_eq!(rule["was"]["properties"]["then"], json!("refuse"));
        let m = view("state-machine");
        let marks: Vec<(&str, &str)> = m["edges"].as_array().unwrap().iter().map(|e| (e["event"].as_str().unwrap(), e["change"].as_str().unwrap())).collect();
        assert_eq!(marks, [("go", "unchanged"), ("back", "new")]);
        assert_eq!(v["components"][0]["change"], json!("unchanged"));
        assert_eq!(v["against"]["counts"]["events"], json!({ "new": 1, "changed": 0, "removed": 0, "unchanged": 1 }));
    }
}
