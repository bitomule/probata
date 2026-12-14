//! `probata view`: the views of the model as data. Probata never draws; clients do.
//!
//! Every item carries its full reference (`component/rule/case`) and its `source`
//! (file and line), so a client that edits a view can send the change back to the model.

use serde_json::{Value, json};

use crate::changes::{self, Baseline};
use crate::model::{Binding, Component, Decision, Loc, Model, Outcome, Rule};

pub const SCHEMA: &str = "probata.views/0";

fn source(loc: &Loc) -> Value {
    json!({ "file": loc.file, "line": loc.line })
}

fn outcome(o: &Outcome) -> Value {
    json!({ "verb": o.verb, "exact": o.exact })
}

fn binding(b: &Binding) -> Value {
    match b {
        Binding::Prose { text } => json!({ "text": text }),
        Binding::Typed { name, ty, value, .. } => json!({ "name": name, "type": ty, "value": value }),
    }
}

fn kind_values(model: &Model, comp: &Component, name: &str) -> Vec<String> {
    let (c, local) = match name.split_once('/') {
        Some((c, n)) => (model.components.get(c), n),
        None => (Some(comp), name),
    };
    c.and_then(|c| c.kinds.iter().find(|k| k.id == local)).map(|k| k.values.clone()).unwrap_or_default()
}

fn rule_view(model: &Model, comp: &Component, r: &Rule) -> Value {
    let reference = format!("{}/{}", comp.id, r.id);
    let judged = r.judged.as_ref().map(|j| {
        let matrix: Vec<Value> = j
            .across
            .iter()
            .map(|a| {
                let values = if a.values.is_empty() { kind_values(model, comp, &a.kind) } else { a.values.clone() };
                json!({ "kind": a.kind, "values": values })
            })
            .collect();
        let captures: usize = matrix.iter().map(|m| m["values"].as_array().map_or(1, |v| v.len().max(1))).product();
        json!({
            "by": j.by,
            "evidence": j.evidence,
            "criteria": j.criteria,
            "matrix": matrix,
            "expected_captures": if j.across.is_empty() { Value::Null } else { json!(captures) },
        })
    });
    let mut v = json!({
        "view": "rule",
        "ref": reference,
        "id": r.id,
        "component": comp.id,
        "trigger": r.trigger.as_ref().map(|t| json!({ "kind": t.kind, "text": t.text })),
        "does": r.does,
        "says": r.says,
        "because": r.because,
        "decides": r.decides,
        "cases": r.cases.iter().map(|c| format!("{reference}/{}", c.id)).collect::<Vec<_>>(),
        "examples": r.examples.iter().map(|e| json!({
            "ref": format!("{reference}/{}", e.id),
            "id": e.id,
            "given": e.given.iter().map(binding).collect::<Vec<_>>(),
            "on": e.on,
            "expect": e.expect.iter().map(binding).collect::<Vec<_>>(),
            "source": source(&e.loc),
        })).collect::<Vec<_>>(),
        "judged": judged,
        "type": r.ty,
        "properties": if r.title.is_some() { crate::typed::props_json(&r.props) } else { Value::Null },
        "source": source(&r.loc),
    });
    if let Some(title) = &r.title {
        v["title"] = json!(title);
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

/// Marks a rule view, its examples and, with them, the rows of its decision table.
fn mark_rule(v: &mut Value, old: &Model, model: &Model, reference: &str) {
    let before = changes::find_rule(old, reference).map(|x| x.1);
    let after = changes::find_rule(model, reference).map(|x| x.1);
    let parts = changes::part_marks(before, after);
    let item = |kind: &str, id: &str| parts.iter().find(|(i, k, _, _)| i == id && *k == kind).map(|p| p.3.clone()).unwrap_or(("unchanged", None));
    for key in ["examples", "rows"] {
        if let Some(items) = v[key].as_array_mut() {
            for x in items.iter_mut() {
                let (kind, id) = if key == "rows" { ("case", x["case"].as_str().unwrap_or_default().to_string()) } else { ("example", x["id"].as_str().unwrap_or_default().to_string()) };
                changes::put(x, item(kind, &id));
            }
            // Removed parts, with their old content as the model held it.
            let kind = if key == "rows" { "case" } else { "example" };
            for (id, k, m, _) in parts.iter().filter(|p| p.1 == kind && p.3.0 == "removed") {
                let mut x = json!({ "ref": format!("{reference}/{id}"), "kind": k, "change": "removed" });
                x[if key == "rows" { "case" } else { "id" }] = json!(id);
                for (f, val) in m {
                    x[f] = val.clone();
                }
                items.push(x);
            }
        }
    }
    if v["view"] == json!("rule") {
        changes::put(v, changes::rule_mark(old, model, reference));
    } else {
        v["change"] = changes::rule_mark(old, model, reference).0.into();
    }
}

fn decision_table(comp: &Component, r: &Rule) -> Value {
    let reference = format!("{}/{}", comp.id, r.id);
    json!({
        "view": "decision-table",
        "ref": reference,
        "rule": r.id,
        "component": comp.id,
        "decides": r.decides,
        "order": "first-match",
        "columns": ["case", "when", "verb", "exact"],
        "rows": r.cases.iter().map(|c| json!({
            "ref": format!("{reference}/{}", c.id),
            "case": c.id,
            "when": c.trigger.as_ref().map(|t| json!({ "kind": t.kind, "text": t.text })),
            "outcome": c.outcome.as_ref().map(outcome),
            "source": source(&c.loc),
        })).collect::<Vec<_>>(),
        "otherwise": r.otherwise.as_ref().map(outcome),
        "source": source(&r.loc),
    })
}

#[cfg(test)]
pub fn views(model: &Model, only: Option<&str>) -> Value {
    views_against(model, only, None, None)
}

/// The views, marked against a baseline when one is given (`view --against <rev>`).
pub fn views_against(model: &Model, only: Option<&str>, base: Option<&Baseline>, cx: Option<&crate::verify::Context>) -> Value {
    let old = base.map(|b| &b.model);
    let rested = crate::graph::rested_on_by(model);
    let mut out = vec![];
    // A view is wanted when `--ref` names it, something above it (its component), or an item
    // it contains (`comp/rule/case`, `comp/Kind`, `comp/Machine/event`).
    let wanted = |r: &str, items: &[String]| match only {
        None => true,
        Some(o) => r == o || r.starts_with(&format!("{o}/")) || items.iter().any(|i| i == o),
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
        let types = refs(comp.kinds.iter().map(|k| k.id.as_str()).collect());
        if !comp.kinds.is_empty() && wanted(&comp.id, &types) {
            out.push(json!({
                "view": "vocabulary",
                "ref": comp.id,
                "component": comp.id,
                "kinds": comp.kinds.iter().map(|k| json!({
                    "ref": format!("{}/{}", comp.id, k.id), "id": k.id, "values": k.values, "source": source(&k.loc),
                })).collect::<Vec<_>>(),
            }));
        }
        for m in &comp.machines {
            let reference = format!("{}/{}", comp.id, m.id);
            let events: Vec<String> = m.transitions.iter().map(|t| format!("{reference}/{}", t.event)).collect();
            if !wanted(&reference, &events) {
                continue;
            }
            let edges: Vec<Value> = m
                .transitions
                .iter()
                .flat_map(|t| {
                    t.from.iter().map(move |f| json!({
                        "event": t.event, "from": f, "to": t.to, "guard": t.guard, "source": source(&t.loc),
                    }))
                })
                .collect();
            let mut v = json!({
                "view": "state-machine",
                "ref": reference,
                "id": m.id,
                "component": comp.id,
                "states": m.states.iter().map(|s| json!({ "id": s.id, "initial": s.initial, "final": s.is_final })).collect::<Vec<_>>(),
                "edges": edges,
                "source": source(&m.loc),
            });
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
                changes::put(&mut v, changes::decision_mark(o, model, &reference));
            }
            out.push(v);
        }
        for r in &comp.rules {
            let reference = format!("{}/{}", comp.id, r.id);
            let cases: Vec<String> = r.cases.iter().map(|c| format!("{reference}/{}", c.id)).collect();
            let examples: Vec<String> = r.examples.iter().map(|e| format!("{reference}/{}", e.id)).collect();
            let had_cases = old.and_then(|o| changes::find_rule(o, &reference)).is_some_and(|(_, x)| !x.cases.is_empty());
            if wanted(&reference, &[cases.as_slice(), examples.as_slice()].concat()) {
                let mut v = rule_view(model, comp, r);
                if let Some(o) = old {
                    mark_rule(&mut v, o, model, &reference);
                }
                out.push(v);
            }
            if (!r.cases.is_empty() || had_cases) && wanted(&reference, &cases) {
                let mut v = decision_table(comp, r);
                if let Some(o) = old {
                    mark_rule(&mut v, o, model, &reference);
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
                if changes::find_rule(model, &reference).is_some() || !wanted(&reference, &[]) {
                    continue;
                }
                let mut v = rule_view(o, comp, r);
                changes::put(&mut v, ("removed", None));
                out.push(v);
            }
            for d in &comp.decisions {
                let reference = format!("{}/{}", comp.id, d.id);
                if changes::find_decision(model, &reference).is_some() || !wanted(&reference, &[]) {
                    continue;
                }
                let mut v = decision_view(comp, d, o_rested.get(&reference).cloned().unwrap_or_default());
                changes::put(&mut v, ("removed", None));
                out.push(v);
            }
        }
    }
    let mut components: Vec<Value> = model.components.values().map(|c| {
        let mut v = component_view(c);
        if let Some(o) = old {
            changes::put(&mut v, changes::component_mark(o, model, &c.id));
        }
        v
    }).collect();
    if let Some(o) = old {
        for c in o.components.values().filter(|c| !model.components.contains_key(&c.id)) {
            let mut v = component_view(c);
            changes::put(&mut v, ("removed", None));
            components.push(v);
        }
    }
    let mut result = json!({ "schema": SCHEMA, "components": components, "views": out, "places": crate::places::json(model) });
    if let Some(b) = base {
        result["against"] = changes::summary(b, model, cx);
    }
    result
}

fn component_view(c: &Component) -> Value {
    json!({
            "id": c.id, "files": c.files,
            "owns": c.owns.iter().map(|o| &o.path).collect::<Vec<_>>(),
            "owns_not": c.owns_not.iter().map(|o| &o.path).collect::<Vec<_>>(),
            "exempt": c.exempt.iter().map(|e| json!({ "path": e.path, "because": e.because, "source": source(&e.loc) })).collect::<Vec<_>>(),
            "depends": c.depends.iter().map(|d| &d.component).collect::<Vec<_>>(),
            "uses": c.uses.iter().map(|u| &u.component).collect::<Vec<_>>(),
            "rules": c.rules.len(), "machines": c.machines.len(), "decisions": c.decisions.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "component x;\n\nowns src/;\nowns not src/gen/;\nexempt docs/ because \"prose\";\nuses shots;\n\nextension shots {\n  fact shot {\n    name: Text;\n  }\n  evidence \"shots/{name}.png\";\n}\n\nkind Verdict {\n  allow;\n  refuse;\n}\n\nrule r {\n  does \"decide\";\n  decides Verdict;\n  case c {\n    when \"bad\";\n    refuse \"No.\";\n  }\n  otherwise allow;\n  example e {\n    expect \"allowed\";\n  }\n}\n\nmachine M {\n  states a*, b!;\n  go: a -> b;\n}\n";

    fn names(only: &str) -> Vec<String> {
        let (model, diags) = crate::analyze(&[("x.probata".into(), SRC.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        let v = views(&model, Some(only));
        v["views"].as_array().unwrap().iter().map(|x| format!("{} {}", x["view"].as_str().unwrap(), x["ref"].as_str().unwrap())).collect()
    }

    #[test]
    fn ref_finds_the_views_that_contain_an_item() {
        assert_eq!(names("x/r/c"), ["rule x/r", "decision-table x/r"]);
        assert_eq!(names("x/r/e"), ["rule x/r"]);
        assert_eq!(names("x/Verdict"), ["vocabulary x"]);
        assert_eq!(names("x/M"), ["state-machine x/M"]);
        assert_eq!(names("x/M/go"), ["state-machine x/M"]);
        assert_eq!(names("x/r"), ["rule x/r", "decision-table x/r"]);
        assert_eq!(names("x").len(), 4);
    }

    #[test]
    fn components_list_ownership_dependencies_and_uses() {
        let (model, _) = crate::analyze(&[("x.probata".into(), SRC.into())]);
        let c = &views(&model, None)["components"][0];
        assert_eq!(c["owns"], json!(["src/"]));
        assert_eq!(c["owns_not"], json!(["src/gen/"]));
        assert_eq!(c["exempt"][0]["path"], json!("docs/"));
        assert_eq!(c["exempt"][0]["because"], json!("prose"));
        assert_eq!(c["depends"], json!([]));
        assert_eq!(c["uses"], json!(["shots"]));
    }

    #[test]
    fn against_a_baseline_views_carry_marks_and_keep_what_was_removed() {
        let (before, _) = crate::analyze(&[("x.probata".into(), SRC.into())]);
        let head = SRC.replace("refuse \"No.\";", "refuse \"Not now.\";").replace("  example e {\n    expect \"allowed\";\n  }\n", "").replace("  go: a -> b;\n", "  go: a -> b;\n  back: a -> b;\n");
        let (after, diags) = crate::analyze(&[("x.probata".into(), head)]);
        assert!(diags.is_empty(), "{diags:?}");
        let base = Baseline { rev: "HEAD".into(), model: before, errors: 0 };
        let v = views_against(&after, None, Some(&base), None);
        let view = |name: &str| v["views"].as_array().unwrap().iter().find(|x| x["view"] == json!(name)).unwrap().clone();
        let rule = view("rule");
        assert_eq!(rule["change"], json!("changed"));
        assert_eq!(rule["examples"][0]["change"], json!("removed"));
        let table = view("decision-table");
        assert_eq!(table["rows"][0]["change"], json!("changed"));
        assert_eq!(table["rows"][0]["was"], json!({ "outcome": { "verb": "refuse", "exact": "No." } }));
        let m = view("state-machine");
        let marks: Vec<(&str, &str)> = m["edges"].as_array().unwrap().iter().map(|e| (e["event"].as_str().unwrap(), e["change"].as_str().unwrap())).collect();
        assert_eq!(marks, [("go", "unchanged"), ("back", "new")]);
        assert_eq!(v["components"][0]["change"], json!("unchanged"));
        assert_eq!(v["against"]["counts"]["parts"], json!({ "new": 0, "changed": 1, "removed": 1, "unchanged": 0 }));
    }
}
