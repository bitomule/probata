//! `probata graph`: the specs as one graph of data (components, rules and their parts, decisions,
//! machine events, tests and runners, with their states) so a client can draw them at several
//! zoom levels instead of as a wall of text. Probata never draws; renderers do. With a baseline
//! (`--against <rev>`), every item carries its change mark (see `changes`).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::changes::{self, Baseline};
use crate::coverage::path_matches;
use crate::model::{Component, Decision, Loc, Model, Rule};
use crate::verify::{self, Context};

pub const SCHEMA: &str = "probata.graph/0";

pub fn source(loc: &Loc) -> Value {
    json!({ "file": loc.file, "line": loc.line })
}

/// What a reader sees first: `says`, else the first `does`, else the trigger, else the ID.
pub fn title(r: &Rule) -> String {
    r.title
        .clone()
        .or_else(|| r.says.clone())
        .or_else(|| r.does.first().cloned())
        .or_else(|| r.trigger.as_ref().map(|t| t.text.clone()))
        .unwrap_or_else(|| r.id.clone())
}

fn part_title(kind: &str, id: &str, m: &changes::Fields) -> String {
    let text = |v: &Value| v.as_str().map(str::to_string);
    let t = if kind == "case" {
        m.get("trigger").and_then(|t| text(&t["text"]))
    } else {
        m.get("on").and_then(text).or_else(|| m.get("expect")?.as_array()?.iter().find_map(|b| b.get("text").and_then(text)))
    };
    t.unwrap_or_else(|| id.to_string())
}

/// A rule's parts: `{ref, kind, title}` and the part's own fields (a case's `trigger` and
/// `outcome`; an example's `given`, `on` and `expect`). With a baseline, each is marked and the
/// removed ones follow.
fn parts(reference: &str, before: Option<&Rule>, r: Option<&Rule>, marked: bool) -> Vec<Value> {
    changes::part_marks(before, r)
        .into_iter()
        .filter(|(_, _, _, (c, _))| marked || *c != "removed")
        .map(|(id, kind, m, mk)| {
            let mut v = json!({ "ref": format!("{reference}/{id}"), "kind": kind, "title": part_title(kind, &id, &m) });
            for (k, x) in m {
                v[k] = x;
            }
            if marked {
                changes::put(&mut v, mk);
            }
            v
        })
        .collect()
}

/// A rule as the graph shows it, without its tests and states (those need the repository).
pub fn rule_json(comp: &Component, r: &Rule) -> Value {
    let reference = format!("{}/{}", comp.id, r.id);
    let m = changes::meaning(r);
    json!({
        "ref": reference,
        "component": comp.id,
        "title": title(r),
        "trigger": r.trigger.as_ref().map(|t| json!({ "kind": t.kind, "text": t.text })),
        "does": r.does,
        "says": r.says,
        "because": r.because,
        "decides": r.decides,
        "otherwise": m.get("otherwise").cloned().unwrap_or(Value::Null),
        "judged": m.get("judged").cloned().unwrap_or(Value::Null),
        "facts": m.get("facts").cloned().unwrap_or(json!([])),
        "rests_on": r.rests_on.iter().map(|l| &l.path).collect::<Vec<_>>(),
        "watches": r.watches.iter().map(|l| &l.path).collect::<Vec<_>>(),
        "type": r.ty,
        "properties": if r.title.is_some() { crate::typed::props_json(&r.props) } else { Value::Null },
        "parts": parts(&reference, None, Some(r), false),
        "source": source(&r.loc),
    })
}

pub fn decision_json(comp: &Component, d: &Decision, rested_on_by: Vec<String>) -> Value {
    let mut v = json!({
        "ref": format!("{}/{}", comp.id, d.id),
        "component": comp.id,
        "status": d.status,
        "says": d.says,
        "because": d.because,
        "considered": d.considered,
        "superseded_by": d.superseded_by.as_ref().map(|l| &l.path),
        "rested_on_by": rested_on_by,
        "source": source(&d.loc),
    });
    if d.adr {
        v["adr"] = json!(true);
        v["id"] = json!(d.id);
        v["title"] = json!(d.says);
        v["body"] = json!(d.because);
        v["supersedes"] = json!(d.supersedes.as_ref().map(|l| &l.path));
    }
    v
}

fn component_json(c: &Component) -> Value {
    let mut v = json!({ "id": c.id });
    for (k, x) in changes::component_meaning(c) {
        v[k] = x;
    }
    v["source"] = json!(c.loc.as_ref().map(source));
    v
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

/// A file that tests: one a runner runs, or one no component owns (a flow no extension runs
/// yet). Production code that marks a rule, and evidence an extension finds, are not tests.
fn is_test(cx: &Context, file: &str) -> bool {
    if cx.runner_for(file).is_some() {
        return true;
    }
    let owned = cx.model.components.values().any(|c| {
        c.owns.iter().any(|o| path_matches(&o.path, file)) && !c.owns_not.iter().any(|o| path_matches(&o.path, file))
    });
    let evidence = cx.found_evidence.values().any(|fs| fs.iter().any(|f| f == file));
    !owned && !evidence
}

/// The whole graph. With a verification context (the specs live in a git repository), every rule,
/// event and test carries its state, computed by the same code as `probata status`; without one,
/// states are `null` and no test is known. With a baseline, every item carries its change mark.
pub fn graph(model: &Model, cx: Option<&Context>, base: Option<&Baseline>) -> Result<Value, String> {
    let rested = rested_on_by(model);
    let records=cx.map(crate::reviews::history).unwrap_or_default();
    let mut adequacy=BTreeMap::new();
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
            let (c, rule) = changes::find_rule(model, reference).expect("resolved method reference");
            let evaluation = crate::methods::evaluate(cx, c, rule)?;
            for (method, locations) in methods.iter().filter(|(m, _)| m.as_str() != "manual") {
                let mut lines: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
                for location in locations {
                    let (file, line) = location.rsplit_once(':').expect("file:line");
                    lines.entry(file).or_default().push(line.parse().expect("line number"));
                }
                let runner = model.runners.get(method).map(|d| &d.path);
                let artifacts = evaluation.artifacts(&cx.root, method, &mut artifact_cache)?;
                for (file, numbers) in lines {
                    let mut link = json!({
                        "rule": reference, "method": method, "lines": numbers,
                        "runner": runner, "state": evaluation.method_state(method),
                    });
                    if !artifacts.is_empty() { link["artifacts"] = json!(artifacts); }
                    method_tests.entry(file.into()).or_default().push(link);
                }
            }
            if let Some((fp,_))=evaluation.review {
                let verdict=match evaluation.items.iter().find(|i|i.kind=="adequate").map(|i|i.state) {
                    None=>Some("met"),Some("unmet")=>Some("unmet"),_=>None
                };
                adequacy.insert(reference.clone(),(fp,verdict));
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
    let (mut rules, mut events, mut decisions, mut components, mut machines) = (vec![], vec![], vec![], vec![], vec![]);
    for c in model.components.values() {
        let mut v = component_json(c);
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
            let patterns=crate::methods::scope(c,r);
            if !patterns.is_empty(){
                v["scope"]=json!(patterns);
                v["scope_local"]=json!(r.scopes);
                if let Some(cx)=cx {
                    let files:Vec<_>=cx.files.iter().filter(|f|patterns.iter().any(|p|path_matches(p,f))).collect();
                    v["scope_files"]=json!(files);
                }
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
            if r.methods().is_some() {
                let info=adequacy.get(&reference);
                crate::reviews::attach(&mut v,&records,"adequate",info.map(|x|x.0.as_str()),info.and_then(|x|x.1));
            }
            if let Some(o) = old {
                let before = changes::find_rule(o, &reference).map(|x| x.1);
                v["parts"] = json!(parts(&reference, before, Some(r), true));
                changes::put(&mut v, changes::rule_mark(o, model, &reference));
            }
            rules.push(v);
        }
        for d in &c.decisions {
            let reference = format!("{}/{}", c.id, d.id);
            let mut v = decision_json(c, d, rested.get(&reference).cloned().unwrap_or_default());
            if let Some(o) = old {
                changes::put(&mut v, changes::decision_mark(o, model, &reference));
            }
            decisions.push(v);
        }
        for m in &c.machines {
            machines.push(json!({
                "ref": format!("{}/{}", c.id, m.id), "component": c.id, "id": m.id,
                "states": m.states.iter().map(|x| json!({ "id": x.id, "initial": x.initial, "final": x.is_final })).collect::<Vec<_>>(),
                "source": source(&m.loc),
            }));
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
                let mut v = component_json(c);
                changes::put(&mut v, ("removed", None));
                components.push(v);
            }
            for r in c.rules.iter().filter(|r| changes::find_rule(model, &format!("{}/{}", c.id, r.id)).is_none()) {
                let mut v = rule_json(c, r);
                v["tests"] = json!([]);
                v["state"] = Value::Null;
                v["why"] = Value::Null;
                v["parts"] = json!(parts(&format!("{}/{}", c.id, r.id), Some(r), None, true));
                changes::put(&mut v, ("removed", None));
                rules.push(v);
            }
            for d in c.decisions.iter().filter(|d| changes::find_decision(model, &format!("{}/{}", c.id, d.id)).is_none()) {
                let reference = format!("{}/{}", c.id, d.id);
                let mut v = decision_json(c, d, o_rested.get(&reference).cloned().unwrap_or_default());
                changes::put(&mut v, ("removed", None));
                decisions.push(v);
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
            let runner = cx.runner_for(f);
            let st = match runner {
                Some(_) => json!(cx.test_state(f)?),
                None => Value::Null,
            };
            let mut test = json!({ "file": f, "runner": runner.map(|r| r.kind.clone()), "state": st, "cites": units });
            if let Some(methods) = method_tests.get(f) {
                test["methods"] = json!(methods);
            }
            tests.push(test);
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
        "places": crate::places::json(model),
    });
    if let Some(b) = base {
        out["against"] = changes::summary(b, model, cx);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "component x;\n\ndecision hold-payments {\n  status proposed;\n  says \"Hold every payment until the buyer confirms.\";\n  because \"buyers pay strangers\";\n}\n\nrule top {\n  says \"The buyer is protected.\";\n  because \"trust\";\n}\n\nrule middle {\n  rests on hold-payments;\n  does \"hold the payment\";\n  case late {\n    when \"the item is late\";\n  }\n}\n\nrule leaf {\n  when \"the buyer confirms\";\n  does \"release the payment\";\n  watches \"app/routes.rs\";\n}\n";

    fn rule(g: &Value, r: &str) -> Value {
        g["rules"].as_array().unwrap().iter().find(|x| x["ref"] == json!(r)).unwrap().clone()
    }

    #[test]
    fn the_graph_holds_rules_parts_and_decisions() {
        let (model, diags) = crate::analyze(&[("x.probata".into(), SRC.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        let g = graph(&model, None, None).unwrap();
        assert_eq!(g["schema"], json!("probata.graph/0"));
        assert_eq!(rule(&g, "x/leaf")["watches"], json!(["app/routes.rs"]));
        assert_eq!(rule(&g, "x/middle")["rests_on"], json!(["x/hold-payments"]));
        // Titles: says, else the first does, else the trigger.
        assert_eq!(rule(&g, "x/top")["title"], json!("The buyer is protected."));
        assert_eq!(rule(&g, "x/leaf")["title"], json!("release the payment"));
        assert_eq!(
            rule(&g, "x/middle")["parts"],
            json!([{ "ref": "x/middle/late", "kind": "case", "title": "the item is late", "trigger": { "kind": "when", "text": "the item is late" }, "outcome": null }])
        );
        assert_eq!(
            g["decisions"],
            json!([{ "ref": "x/hold-payments", "component": "x", "status": "proposed", "says": "Hold every payment until the buyer confirms.", "because": "buyers pay strangers", "considered": [], "superseded_by": null, "rested_on_by": ["x/middle"], "source": { "file": "x.probata", "line": 3 } }])
        );
        // Without a repository, no state and no test; without a baseline, no mark.
        assert_eq!(rule(&g, "x/top")["state"], Value::Null);
        assert_eq!(rule(&g, "x/top")["tests"], json!([]));
        assert!(rule(&g, "x/top").get("change").is_none() && g.get("against").is_none());
        assert_eq!(g["tests"], json!([]));
        assert_eq!(g["machines"], json!([]));
        assert_eq!(g["components"][0]["source"], json!({ "file": "x.probata", "line": 1 }));
        let mut keys: Vec<String> = rule(&g, "x/leaf").as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "because", "component", "decides", "does", "facts", "judged", "otherwise", "parts", "properties", "ref", "rests_on", "says", "source", "state",
                "tests", "title", "trigger", "type", "watches", "why"
            ]
        );
    }

    #[test]
    fn against_a_baseline_every_item_is_marked() {
        let (before, _) = crate::analyze(&[("x.probata".into(), SRC.into())]);
        let head = SRC
            .replace("status proposed;", "status accepted;")
            .replace("does \"release the payment\";", "does \"release the payment to the seller\";")
            .replace("  case late {\n    when \"the item is late\";\n  }\n", "")
            .replace("rule top {", "rule extra {\n  does \"x\";\n}\n\nrule top {");
        let (after, diags) = crate::analyze(&[("x.probata".into(), head)]);
        assert!(diags.is_empty(), "{diags:?}");
        let base = Baseline { rev: "HEAD".into(), model: before, errors: 0 };
        let g = graph(&after, None, Some(&base)).unwrap();
        assert_eq!(rule(&g, "x/top")["change"], json!("unchanged"));
        assert_eq!(rule(&g, "x/extra")["change"], json!("new"));
        assert_eq!(rule(&g, "x/leaf")["change"], json!("changed"));
        assert_eq!(rule(&g, "x/leaf")["was"], json!({ "does": ["release the payment"] }));
        // The removed case is kept, marked, with its old content.
        assert_eq!(rule(&g, "x/middle")["parts"][0]["change"], json!("removed"));
        assert_eq!(rule(&g, "x/middle")["parts"][0]["title"], json!("the item is late"));
        assert_eq!(g["decisions"][0]["change"], json!("changed"));
        assert_eq!(g["decisions"][0]["was"], json!({ "status": "proposed" }));
        assert_eq!(g["components"][0]["change"], json!("unchanged"));
        assert_eq!(g["against"]["counts"]["rules"], json!({ "new": 1, "changed": 2, "removed": 0, "unchanged": 1 }));
        assert_eq!(g["against"]["counts"]["parts"], json!({ "new": 0, "changed": 0, "removed": 1, "unchanged": 0 }));
        assert_eq!(g["against"]["counts"]["decisions"], json!({ "new": 0, "changed": 1, "removed": 0, "unchanged": 0 }));
        // A removed rule stays in the graph with its old content.
        let gone = graph(&base.model, None, Some(&Baseline { rev: "HEAD".into(), model: after, errors: 0 })).unwrap();
        assert_eq!(rule(&gone, "x/extra")["change"], json!("removed"));
        assert_eq!(rule(&gone, "x/extra")["does"], json!(["x"]));
    }
}

#[cfg(test)]
mod nested_tests {
    #[test]
    fn child_references_are_component_scoped() {
        let src = r#"component x;
method unit;
rule "Parent" {
  rule "Middle" {
    rule "Leaf" {
      when: "input"
      then: "output"
      verify: [unit]
    }
  }
}"#;
        let (m, d) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert!(d.is_empty(), "{d:?}");
        let g = super::graph(&m, None, None).unwrap();
        let rules = &g["rules"];
        assert_eq!(rules[2]["ref"], "x/leaf");
        assert_eq!(rules[2]["parent"], "x/middle");
        assert_eq!(rules[1]["parent"], "x/parent");
        assert_eq!(rules[0]["composition"], "unreviewed");
        assert!(rules[0]["tests"].as_array().unwrap().is_empty());
    }
}
