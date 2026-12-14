// implements: discovery/inherit-implementation-inputs verification
//! A composition judgement covers the parent and its direct children's contracts.
//! Execution and adequacy still belong to each rule separately.
use crate::{
    ledger,
    model::{Component, Rule},
    verify::{self, Context, RuleStatus, State},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct Composition {
    pub path: PathBuf,
    pub fingerprint: String,
    pub sources: Vec<Value>,
    pub read: Vec<String>,
    pub state: &'static str,
    /// What changed since the newest recorded entry, when it is stale.
    pub changed: Vec<String>,
    pub inputs: Vec<ledger::Input>,
}

fn contract(cx: &Context, c: &Component, r: &Rule) -> Value {
    let decisions:Vec<_>=r.rests_on.iter().map(|l|json!({
        "ref":l.path,"digest":crate::links::find_decision(cx.model,&l.path).map(verify::decision_hash)
    })).collect();
    let mut meaning = crate::changes::meaning(r);
    meaning.insert("props".into(), crate::rules::props_json(&r.props));
    for field in ["title", "parent", "has_children", "rests_on"] {
        meaning.remove(field);
    }
    json!({"kind":"rule","ref":format!("{}/{}",c.id,r.id),"digest":blake3::hash(crate::canonical::json(&json!([meaning,decisions])).as_bytes()).to_hex().to_string()})
}

pub fn composition(cx: &Context, c: &Component, r: &Rule) -> Result<Composition, String> {
    let id = format!("{}/{}", c.id, r.id);
    let path = cx
        .root
        .join(".probata/ledger")
        .join(&c.id)
        .join("composition")
        .join(format!("{}.json", r.id));
    let mut children: Vec<_> = c
        .rules
        .iter()
        .filter(|x| x.parent.as_ref() == Some(&id))
        .collect();
    children.sort_by_key(|x| &x.id);
    let mut read = vec![];
    let mut sources = vec![];
    for x in std::iter::once(r).chain(children) {
        read.push(format!("{}/{} {}:{}", c.id, x.id, x.loc.file, x.loc.line));
        sources.push(contract(cx, c, x));
    }
    let mut inputs = ledger::Inputs::default();
    for (i, s) in sources.iter().enumerate() {
        let digest = s["digest"].as_str().unwrap_or_default();
        inputs.add(if i == 0 { "parent" } else { "child" }, if i == 0 { "rule".into() } else { s["ref"].as_str().unwrap_or_default().to_string() }, digest);
    }
    let fingerprint = inputs.fingerprint();
    let entry = match cx.tree.read_at_path(&path)? {
        Some(bytes) => ledger::parse_judged(&path, &bytes)?,
        None => Default::default(),
    };
    let state = match entry.entries.iter().find(|j| j.fingerprint == fingerprint) {
        Some(j) if j.verdict == "met" => "met",
        Some(_) => "unmet",
        None if entry.entries.is_empty() => "missing",
        None => "stale",
    };
    let changed = match (state, entry.entries.first()) {
        ("stale", Some(e)) if !e.fingerprint_inputs().is_empty() => ledger::changes(&e.fingerprint_inputs(), &inputs.list()),
        _ => vec![],
    };
    Ok(Composition {
        path,
        fingerprint,
        sources,
        read,
        state,
        changed,
        inputs: inputs.list(),
    })
}

pub fn sources(cx: &Context, id: &str, kind: &str) -> Result<Vec<Value>, String> {
    let Some((c, r)) = crate::changes::find_rule(cx.model, id) else {
        return Ok(vec![]);
    };
    if kind == "composition" {
        return Ok(composition(cx, c, r)?.sources);
    }
    let mut out = vec![contract(cx, c, r)];
    if kind == "adequate" {
        for (method, links) in cx.method_links.get(id).into_iter().flatten() {
            for link in links {
                let Some((file, line)) = link.rsplit_once(':') else {
                    continue;
                };
                out.push(json!({"kind":"test","rule":id,"method":method,"file":file,"line":line.parse::<u32>().ok(),"digest":cx.file_hash(file)}));
            }
        }
    }
    Ok(out)
}

pub fn aggregate(cx: &Context, rows: &mut [RuleStatus]) -> Result<(), String> {
    let index: BTreeMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, x)| (x.reference.clone(), i))
        .collect();
    for c in cx.model.components.values() {
        for r in c.rules.iter().rev().filter(|x| x.has_children) {
            let id = format!("{}/{}", c.id, r.id);
            let Some(&i) = index.get(&id) else { continue };
            let review = composition(cx, c, r)?;
            let state = match review.state {
                "met" => State::Passed,
                "unmet" => State::Failed,
                "stale" => State::Stale,
                _ => State::NotVerified,
            };
            if state < rows[i].state {
                rows[i].state = state;
                rows[i].why = Some(format!("composition {}", review.state));
            }
            rows[i].by.push(format!("composition {}", review.state));
            for x in c.rules.iter().filter(|x| x.parent.as_ref() == Some(&id)) {
                let child = format!("{}/{}", c.id, x.id);
                let Some(&j) = index.get(&child) else {
                    continue;
                };
                rows[i].by.push(child.clone());
                if rows[j].state < rows[i].state {
                    rows[i].state = rows[j].state;
                    rows[i].why = Some(format!(
                        "{}: {}",
                        child,
                        rows[j].why.as_deref().unwrap_or("pending")
                    ));
                }
            }
        }
    }
    Ok(())
}

pub fn history(cx: &Context) -> Vec<Value> {
    std::fs::read_to_string(cx.root.join(".probata/runs/judgements.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

pub fn attach(
    v: &mut Value,
    records: &[Value],
    kind: &str,
    fp: Option<&str>,
    verdict: Option<&str>,
) {
    let mut matches = records
        .iter()
        .rev()
        .filter(|x| x["rule"] == v["ref"] && x["kind"] == kind && x["sources"].is_array());
    let latest = matches.clone().next();
    let current = matches.find(|x| {
        fp.is_some()
            && verdict.is_some()
            && x["fingerprint"].as_str() == fp
            && x["verdict"].as_str() == verdict
    });
    if let Some(record) = current.or(latest) {
        let mut info = record.clone();
        info["current"] = json!(current.is_some());
        v["reviews"][kind] = info;
    }
}
