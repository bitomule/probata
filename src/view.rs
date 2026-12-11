//! `probata view`: the views of the model as data. Probata never draws; clients do.
//!
//! Every item carries its full reference (`component/rule/case`) and its `source`
//! (file and line), so a client that edits a view can send the change back to the model.

use serde_json::{Value, json};

use crate::model::{Binding, Component, Loc, Model, Outcome, Rule};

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
    json!({
        "view": "rule",
        "ref": reference,
        "id": r.id,
        "component": comp.id,
        "trigger": r.trigger.as_ref().map(|t| json!({ "kind": t.kind, "text": t.text })),
        "does": r.does,
        "says": r.says,
        "because": r.because,
        "laws": r.laws,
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
        "source": source(&r.loc),
    })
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

pub fn views(model: &Model, only: Option<&str>) -> Value {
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
        let types = refs(comp.kinds.iter().map(|k| k.id.as_str()).chain(comp.shapes.iter().map(|s| s.id.as_str())).collect());
        if (!comp.kinds.is_empty() || !comp.shapes.is_empty()) && wanted(&comp.id, &types) {
            out.push(json!({
                "view": "vocabulary",
                "ref": comp.id,
                "component": comp.id,
                "kinds": comp.kinds.iter().map(|k| json!({
                    "ref": format!("{}/{}", comp.id, k.id), "id": k.id, "values": k.values, "source": source(&k.loc),
                })).collect::<Vec<_>>(),
                "shapes": comp.shapes.iter().map(|s| json!({
                    "ref": format!("{}/{}", comp.id, s.id), "id": s.id,
                    "fields": s.fields.iter().map(|f| json!({ "name": f.name, "type": f.ty, "default": f.default })).collect::<Vec<_>>(),
                    "source": source(&s.loc),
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
            out.push(json!({
                "view": "state-machine",
                "ref": reference,
                "id": m.id,
                "component": comp.id,
                "states": m.states.iter().map(|s| json!({ "id": s.id, "initial": s.initial, "final": s.is_final })).collect::<Vec<_>>(),
                "edges": edges,
                "source": source(&m.loc),
            }));
        }
        for r in &comp.rules {
            let reference = format!("{}/{}", comp.id, r.id);
            let cases: Vec<String> = r.cases.iter().map(|c| format!("{reference}/{}", c.id)).collect();
            let examples: Vec<String> = r.examples.iter().map(|e| format!("{reference}/{}", e.id)).collect();
            if wanted(&reference, &[cases.as_slice(), examples.as_slice()].concat()) {
                out.push(rule_view(model, comp, r));
            }
            if !r.cases.is_empty() && wanted(&reference, &cases) {
                out.push(decision_table(comp, r));
            }
        }
    }
    json!({
        "schema": SCHEMA,
        "components": model.components.values().map(|c| json!({
            "id": c.id, "files": c.files,
            "owns": c.owns.iter().map(|o| &o.path).collect::<Vec<_>>(),
            "owns_not": c.owns_not.iter().map(|o| &o.path).collect::<Vec<_>>(),
            "exempt": c.exempt.iter().map(|e| json!({ "path": e.path, "because": e.because, "source": source(&e.loc) })).collect::<Vec<_>>(),
            "depends": c.depends.iter().map(|d| &d.component).collect::<Vec<_>>(),
            "uses": c.uses.iter().map(|u| &u.component).collect::<Vec<_>>(),
            "rules": c.rules.len(), "machines": c.machines.len(),
        })).collect::<Vec<_>>(),
        "views": out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "component x;\n\nowns src/;\nowns not src/gen/;\nexempt docs/ because \"prose\";\nuses shots;\n\nextension shots {\n  fact shot {\n    name: Text;\n  }\n  evidence \"shots/{name}.png\";\n}\n\nkind Verdict {\n  allow;\n  refuse;\n}\n\nrule r {\n  does \"decide\";\n  decides Verdict;\n  case c {\n    when \"bad\";\n    refuse;\n  }\n  otherwise allow;\n  example e {\n    expect \"allowed\";\n  }\n}\n\nmachine M {\n  states a*, b!;\n  go: a -> b;\n}\n";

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
}
