//! Project methods. Evaluation is local. Only verify invokes the method executables.
//! A check is one (rule, method) pair. A task may cover several checks, and
//! adequacy is a single review of the union of a rule's linked tests.
use crate::coverage::path_matches;
use crate::process;
use crate::ledger::{self, JudgedEntry, Judgement};
use crate::model::{Component, Machine, Model, Rule, RunnerDecl};
use crate::verify::{self, Context, FileRun, Item, MISSING, RuleStatus, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) mod report;
pub(crate) mod package;

const PROTOCOL: &str = "probata.methods/1";
fn digest(v: Value) -> String {
    blake3::hash(v.to_string().as_bytes()).to_hex()[..32].to_string()
}

fn relative(p: &str) -> bool {
    p.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn selectors(d: &RunnerDecl) -> Result<Vec<String>, String> {
    let mut config = crate::rules::props_json(&d.settings);
    serde_json::from_value(config.as_object_mut().unwrap().remove("selectors").unwrap_or(json!([])))
        .map_err(|_| "selectors must be a list of project paths".into())
}

fn settings(d: &RunnerDecl) -> Result<(Value, Vec<String>, Duration), String> {
    let mut config = crate::rules::props_json(&d.settings);
    let obj = config.as_object_mut().unwrap();
    obj.remove("selectors");
    let mut inputs: Vec<String> = serde_json::from_value(obj.remove("inputs").unwrap_or(json!([])))
        .map_err(|_| "inputs must be a list of project paths")?;
    inputs.extend(selectors(d)?);
    if inputs
        .iter()
        .any(|p| !relative(p.trim_end_matches('/')) || p.starts_with('/'))
    {
        return Err("inputs must be relative to the project root".into());
    }
    let timeout = match obj.remove("timeout") {
        None => process::RUN,
        Some(t) => Duration::from_secs(
            t.as_str()
                .and_then(crate::model::duration_secs)
                .filter(|s| *s > 0)
                .ok_or("timeout must be a positive duration such as 10min")?,
        ),
    };
    Ok((config, inputs, timeout))
}

pub fn check_runner(model: &Model, d: &RunnerDecl) -> Result<(), String> {
    if !model.methods.contains_key(&d.name) || d.name == "manual" {
        return Err(format!("runner `{}` needs a declared automated method", d.name));
    }
    settings(d).map(|_| ())
}

#[derive(Serialize, Clone)]
struct Link {
    file: String,
    line: u32,
}
#[derive(Serialize, Clone)]
struct Check {
    id: String,
    rule: String,
    files: BTreeSet<String>,
    #[serde(skip)]
    review_files: BTreeSet<String>,
    links: Vec<Link>,
    #[serde(skip)]
    fp: String,
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    inputs: BTreeSet<String>,
}

fn read_entry(path: &Path) -> Result<JudgedEntry, String> {
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(JudgedEntry::default());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let entry: JudgedEntry = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if entry.format != ledger::FORMAT
        || entry
            .entries
            .iter()
            .any(|j| !matches!(j.verdict.as_str(), "met" | "unmet" | "incomplete"))
    {
        return Err(format!("invalid method ledger: {}", path.display()));
    }
    Ok(entry)
}
fn state(path: &Path, fp: &str) -> Result<&'static str, String> {
    let entry = read_entry(path)?;
    Ok(
        match entry.entries.iter().find(|j| j.fingerprint == fp).map(|j| j.verdict.as_str()) {
            Some("met") => "valid",
            Some("unmet") => "unmet",
            Some(_) => "incomplete",
            None if entry.entries.is_empty() => "missing",
            None => "stale",
        },
    )
}

pub struct Evaluation {
    pub items: Vec<Item>,
    pub status: RuleStatus,
    pub review: Option<(String, Vec<String>)>,
    pub judgments: Vec<Judgment>,
    checks: Vec<(String, Check, bool)>,
}

impl Evaluation {
    /// State of a single declared method, independent of the joint review.
    pub(crate) fn method_state(&self, method: &str) -> &'static str {
        self.items.iter().find(|i| i.method.as_deref() == Some(method)).map_or("valid", |i| i.state)
    }

    /// Where each check records its result, and at which fingerprint.
    #[cfg(test)]
    pub(crate) fn fingerprints(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.checks.iter().map(|(_, check, _)| (check.path.as_path(), check.fp.as_str()))
    }

    /// The exact hashed inputs of each runnable method. Keep the execution protocol private.
    pub(crate) fn runs(&self) -> impl Iterator<Item = (&str, &str, &BTreeSet<String>, &BTreeSet<String>)> {
        self.checks.iter().map(|(method, check, _)| (method.as_str(), check.id.as_str(), &check.review_files, &check.inputs))
    }
}

/// A runner or shared input can reopen checks outside the selected files' owners.
pub(crate) fn affected_runners(model: &Model, given: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    let mut affected = BTreeSet::new();
    for (name, runner) in &model.runners {
        let (_, patterns, _) = settings(runner)?;
        if given.contains(&runner.path) || patterns.iter().any(|p| given.iter().any(|f| path_matches(p, f))) {
            affected.insert(name.clone());
        }
    }
    Ok(affected)
}

pub fn scope(c:&Component,r:&Rule)->BTreeSet<String>{
    let mut paths:BTreeSet<_>=c.scopes.iter().cloned().collect();
    let mut cur=Some(r);
    for _ in 0..=c.rules.len() {
        let Some(node)=cur else{break};
        paths.extend(node.scopes.iter().cloned());
        cur=node.parent.as_ref().and_then(|id|c.rules.iter().find(|x|format!("{}/{}",c.id,x.id)==*id));
    }
    paths
}

/// The code an agent or a person judge reads: the files that implement the unit and the files its
/// scopes match, or every file its component owns when nothing implements it.
fn code_read(cx: &Context, c: &Component, reference: &str, scopes: &BTreeSet<String>) -> BTreeSet<String> {
    let mut files: BTreeSet<String> = match cx.implementations.get(reference) {
        Some(linked) => linked.clone(),
        None => cx.owned_files(c).iter().cloned().collect(),
    };
    files.extend(cx.files.iter().filter(|f| scopes.iter().any(|p| path_matches(p, f))).cloned());
    files
}

/// What a check proves: a rule, or an event of a machine.
struct Subject<'a> {
    reference: String,
    /// The path of its ledger files below the component: the rule's id, or `Machine/event`.
    ledger_id: String,
    spec: String,
    names: Vec<&'a str>,
    meaning: String,
    scopes: BTreeSet<String>,
    /// What a manual reminder shows.
    reminder: String,
    /// What a judge checks, and the files a capture or a video judge looks at.
    criteria: Vec<String>,
    evidence: Vec<String>,
    /// The approved assets the rule must match.
    assets: Vec<String>,
    /// An asset git tracks that cannot be read: every check of the rule waits for it.
    gone: Option<String>,
}

/// A judgment a judgment method asks for: where it is recorded, at which fingerprint, and the
/// evidence files it rests on.
pub struct Judgment {
    pub method: String,
    pub by: String,
    pub path: PathBuf,
    pub fingerprint: String,
    /// Each evidence file and its hash.
    pub evidence: BTreeMap<String, String>,
    /// What must exist before it can be judged: an evidence pattern or a scope that matches no
    /// file, or, for a code judgment, any code to read.
    pub missing: Option<String>,
    pub read: Vec<String>,
}

pub fn evaluate(cx: &Context, c: &Component, r: &Rule) -> Result<Evaluation, String> {
    let mut meaning = verify::rule_hash(r);
    let background = crate::rules::background(c, r);
    if !background.is_empty() {
        meaning = digest(json!([meaning, background]));
    }
    if !r.rests_on.is_empty() {
        let decisions: Vec<_> = r.rests_on.iter().map(|l| {
            crate::links::find_decision(cx.model, &l.path).map(verify::decision_hash)
        }).collect();
        meaning = digest(json!([meaning, decisions]));
    }
    let mut assets = BTreeMap::new();
    let mut gone = None;
    for pattern in crate::rules::texts(r, "assets") {
        let matched: Vec<_> = cx.files.iter().filter(|f| path_matches(&pattern, f)).collect();
        if matched.is_empty() {
            return Err(format!("asset `{pattern}` of {}/{} matches no tracked file", c.id, r.id));
        }
        for f in matched {
            let h = cx.file_hash(f);
            if h == MISSING && gone.is_none() {
                gone = Some(format!("asset `{f}` is missing or unreadable"));
            }
            assets.insert(f.clone(), h);
        }
    }
    if !assets.is_empty() {
        meaning = digest(json!([meaning, "assets", assets]));
    }
    evaluate_subject(cx, c, Subject {
        reference: format!("{}/{}", c.id, r.id),
        ledger_id: r.id.clone(),
        spec: format!("{}:{}", r.loc.file, r.loc.line),
        names: r.methods().expect("method rule").collect(),
        meaning,
        scopes: scope(c, r),
        reminder: crate::rules::props_json(&r.props)["then"].as_str().unwrap_or_default().into(),
        criteria: crate::rules::texts(r, "criteria"),
        assets: assets.into_keys().collect(),
        evidence: crate::rules::texts(r, "evidence"),
        gone,
    })
}

pub fn evaluate_event(cx: &Context, c: &Component, m: &Machine, event: &str) -> Result<Evaluation, String> {
    let line = m.transitions.iter().find(|t| t.event == event).map_or(m.loc.line, |t| t.loc.line);
    evaluate_subject(cx, c, Subject {
        reference: format!("{}/{}/{event}", c.id, m.id),
        ledger_id: format!("{}/{event}", m.id),
        spec: format!("{}:{line}", m.loc.file),
        names: m.verify.iter().map(String::as_str).collect(),
        meaning: verify::event_hash(m, event),
        scopes: c.scopes.iter().cloned().collect(),
        reminder: format!("event `{event}` of machine `{}`", m.id),
        criteria: vec![],
        evidence: vec![],
        assets: vec![],
        gone: None,
    })
}

/// The first file of `role` that git tracks but whose content cannot be read, said as a reason.
fn unreadable(role: &str, hashes: &BTreeMap<String, String>) -> Option<String> {
    hashes.iter().find(|(_, h)| h.as_str() == MISSING).map(|(f, _)| format!("{role} `{f}` is missing or unreadable"))
}

fn evaluate_subject(cx: &Context, c: &Component, subject: Subject) -> Result<Evaluation, String> {
    let Subject { reference, ledger_id, spec, names, meaning, scopes, reminder, criteria, evidence, assets, gone } = subject;
    let mut items = vec![];
    let mut judgments = vec![];
    let mut checks = vec![];
    let mut review_inputs = BTreeMap::new();
    let mut selection = BTreeMap::new();
    let mut read = vec![spec.clone()];
    read.extend(assets.iter().map(|f| format!("asset {f}")));
    for &method in &names {
        let mut item = Item {
            method: Some(method.into()),
            kind: "untested",
            subject: reference.clone(),
            state: "missing",
            read: vec![spec.clone()],
        };
        if let Some(j) = cx.model.judged.get(method) {
            item.kind = "judgment";
            let patterns: &[String] = if j.looks_at_files() { &evidence } else { &[] };
            let mut files = BTreeMap::new();
            let mut missing = None;
            for pattern in patterns {
                let matched: Vec<_> = cx.files.iter().filter(|f| path_matches(pattern, f)).collect();
                if matched.is_empty() && missing.is_none() {
                    missing = Some(format!("evidence `{pattern}` matches no file"));
                }
                for f in matched {
                    files.insert(f.clone(), cx.file_hash(f));
                }
            }
            if missing.is_none() {
                missing = unreadable("evidence", &files);
            }
            let fp = if j.looks_at_files() {
                digest(json!(["judgment/1", method, j.kind, j.by, meaning, criteria, files]))
            } else {
                missing = scopes.iter().find(|p| !cx.files.iter().any(|f| path_matches(p, f))).map(|p| format!("scope `{p}` matches no file"));
                let code: BTreeMap<_, _> = code_read(cx, c, &reference, &scopes).into_iter().map(|f| { let h = cx.file_hash(&f); (f, h) }).collect();
                if code.is_empty() && missing.is_none() {
                    missing = Some("no code to read: no file implements it, matches its scopes or belongs to its component".into());
                }
                if missing.is_none() {
                    missing = unreadable("code", &code);
                }
                item.read.extend(code.keys().map(|f| format!("[{method}] code {f}")));
                digest(json!(["judgment/1", method, j.kind, j.by, meaning, criteria, files, code]))
            };
            if missing.is_none() {
                missing.clone_from(&gone);
            }
            let path = cx.root.join(".probata/ledger").join(&c.id).join("methods").join(&ledger_id).join(format!("{method}.json"));
            item.read.extend(criteria.iter().map(|t| format!("[{method}] criterion: {t}")));
            item.read.extend(files.keys().map(|f| format!("[{method}] evidence {f}")));
            if j.looks_at_files() {
                item.read.extend(assets.iter().map(|f| format!("[{method}] asset {f}")));
            }
            item.state = match &missing {
                Some(why) => {
                    item.read.push(format!("[{method}] {why}"));
                    "missing"
                }
                None => state(&path, &fp)?,
            };
            judgments.push(Judgment { method: method.into(), by: j.by.clone(), path, fingerprint: fp, evidence: files, missing, read: item.read.clone() });
            if item.state != "valid" {
                items.push(item);
            }
            continue;
        }
        if method == "manual" {
            item.kind = "manual";
            item.state = "advice";
            item.read.push(reminder.clone());
            items.push(item);
            continue;
        }
        let Some(locations) = cx.method_links.get(&reference).and_then(|m| m.get(method)) else {
            items.push(item);
            continue;
        };
        item.read = locations.clone();
        let Some(d) = cx.model.runners.get(method) else {
            item.kind = "unrun";
            items.push(item);
            continue;
        };
        if let Some(why) = &gone {
            item.kind = "test";
            item.read.push(format!("[{method}] {why}"));
            items.push(item);
            continue;
        }
        let links: Vec<_> = locations
            .iter()
            .map(|loc| {
                let (f, line) = loc.rsplit_once(':').expect("file:line");
                Link {
                    file: f.into(),
                    line: line.parse().expect("line number"),
                }
            })
            .collect();
        let files: BTreeSet<_> = links.iter().map(|l| l.file.clone()).collect();
        let mut inputs = files.clone();
        inputs.extend(cx.owned_files(c).iter().cloned());
        if let Some(mapped)=cx.implementations.get(&reference){inputs.extend(mapped.iter().cloned());}
        for path in &scopes {
            let matched:Vec<_>=cx.files.iter().filter(|f|path_matches(path,f)).cloned().collect();
            if matched.is_empty(){return Err(format!("unmatched scope {path} on {reference}"))}
            inputs.extend(matched);
        }
        let (_, patterns, _) = settings(d)?;
        for pattern in patterns {
            let matched: Vec<_> = cx.files.iter().filter(|f| path_matches(&pattern, f)).cloned().collect();
            if matched.is_empty() {
                return Err(format!("runner {method}: input `{pattern}` matches no tracked file"));
            }
            inputs.extend(matched);
        }
        let package=cx.model.packages.get(method);
        if let Some(pkg)=package {
            // Keep unknown inputs shared. An explicit mapping can isolate a file
            // unless it participates in target selection or this rule needs it.
            let mapped = cx.implementations.contains_key(&reference);
            inputs.extend(cx.files.iter().filter(|f|!f.starts_with(".probata/") && !f.ends_with(".probata") &&
                (!mapped || !cx.assigned.contains(*f) || pkg.selectors.iter().any(|p|path_matches(p,f)))).cloned());
            inputs.extend(pkg.files().into_iter().cloned());
        }
        inputs.insert(d.path.clone());
        let hashes: BTreeMap<_, _> = inputs.iter().map(|f| (f, cx.file_hash(f))).collect();
        if let Some((file, _)) = hashes.iter().find(|(_, h)| h.as_str() == MISSING) {
            return Err(format!("runner {method}: missing or unreadable input {file}"));
        }
        let id = format!("{reference}[{method}]");
        let config = crate::rules::props_json(&d.settings);
        let config=package.map_or(config,|p|json!({"uses":p.uses}));
        let fp = digest(json!([PROTOCOL, method, meaning, d.path, config, hashes]));
        selection.insert(method, json!([d.path, settings(d)?.0, cx.file_hash(&d.path)]));
        read.push(format!("[{method}] runner {}:{}", d.loc.file, d.loc.line));
        let path = cx
            .root
            .join(".probata/ledger")
            .join(&c.id)
            .join("methods")
            .join(&ledger_id)
            .join(format!("{method}.json"));
        let current = state(&path, &fp)?;
        if current != "valid" {
            item.kind = "test";
            item.state = current;
            items.push(item);
        }
        let mut review_files = files.clone();
        if let Some(pkg)=package {
            review_files.extend(pkg.files().into_iter().cloned());
            selection.insert(method,json!([pkg.uses,pkg.run]));
            // No host knowledge of an adapter's build files.
            review_files.extend(inputs.iter().filter(|p|pkg.selectors.iter().any(|pattern|path_matches(pattern,p))).cloned());
        }
        for pattern in selectors(d)? {
            review_files.extend(inputs.iter().filter(|f| path_matches(&pattern, f)).cloned());
        }
        for f in &review_files {
            review_inputs.insert(f.clone(), cx.file_hash(f));
        }
        read.extend(locations.iter().map(|l| format!("[{method}] {l}")));
        checks.push((
            method.to_owned(),
            Check {
                id,
                rule: reference.clone(),
                files,
                review_files,
                links,
                fp,
                path,
                inputs,
            },
            current == "valid",
        ));
    }
    let mut review = None;
    if !checks.is_empty() && items.iter().all(|i| i.kind == "manual" || i.kind == "judgment") {
        let fp = digest(json!(["method-review/1", meaning, selection, review_inputs]));
        let current = state(&ledger::adequate_path(&cx.root, &c.id, &ledger_id), &fp)?;
        if current != "valid" {
            items.push(Item {
                method: None,
                kind: "adequate",
                subject: reference.clone(),
                state: current,
                read: read.clone(),
            });
        }
        review = Some((fp, read));
    }
    let (state, why) = items
        .iter()
        .map(|i| {
            let state = match i.state {
                "unmet" => State::Failed,
                "stale" => State::Stale,
                "advice" => State::Manual,
                _ => State::NotVerified,
            };
            (
                state,
                Some(
                    format!("{} {} {}", i.method.as_deref().unwrap_or(""), i.kind, i.state)
                        .trim()
                        .to_owned(),
                ),
            )
        })
        .min_by_key(|p| p.0)
        .unwrap_or((State::Passed, None));
    let mut by: Vec<_> = names.iter().map(|s| s.to_string()).collect();
    if review.is_some() {
        by.push("adequate".into());
    }
    Ok(Evaluation {
        items,
        checks,
        review,
        judgments,
        status: RuleStatus {
            reference,
            state,
            why,
            by,
        },
    })
}

fn evaluations(cx: &Context) -> Result<Vec<Evaluation>, String> {
    let mut out = vec![];
    for c in cx.model.components.values() {
        for r in c.rules.iter().filter(|r| r.methods().is_some()) {
            out.push(evaluate(cx, c, r)?);
        }
        for m in c.machines.iter().filter(|m| !m.verify.is_empty()) {
            let mut seen = BTreeSet::new();
            for t in m.transitions.iter().filter(|t| seen.insert(t.event.as_str())) {
                out.push(evaluate_event(cx, c, m, &t.event)?);
            }
        }
    }
    Ok(out)
}
pub fn remaining(cx: &Context) -> Result<Vec<Item>, String> {
    let mut items:Vec<_>=evaluations(cx)?.into_iter().flat_map(|e| e.items).collect();
    for c in cx.model.components.values(){
        for r in c.rules.iter().filter(|r| r.has_children){
            let review=crate::reviews::composition(cx,c,r)?;
            if review.state!="met"{
                items.push(Item{method:None,kind:"composition",subject:format!("{}/{}",c.id,r.id),state:review.state,read:review.read});
            }
        }
    }
    Ok(items)
}

#[derive(Deserialize, Serialize)]
struct Task {
    id: String,
    satisfies: Vec<String>,
    #[serde(default)]
    inputs: Vec<String>,
    payload: Value,
}
#[derive(Deserialize)]
struct Report {
    id: String,
    passed: bool,
    detail: String,
    #[serde(default)]
    artifacts: Vec<String>,
}

fn call<T: serde::de::DeserializeOwned>(
    cx: &Context,
    d: &RunnerDecl,
    checks: &[Check],
    task: Option<&Task>,
) -> Result<Vec<T>, String> {
    let (config, _, timeout) = settings(d)?;
    let mut req = json!({"protocol":PROTOCOL,"request":if task.is_some(){"run"}else{"resolve"},"config":config,"method":d.name,"checks":checks});
    if let Some(t) = task {
        req["task"] = json!(t);
    }
    let package=cx.model.packages.get(&d.name);
    let mut exe=process::exe(d,&cx.root);
    if let Some(pkg)=package {
        req["uses"]=json!(pkg.uses);
        if task.is_none(){exe=cx.root.join(&pkg.resolve).canonicalize().map_err(|e|e.to_string())?;}
    }
    let mut response = process::call(
        &exe,
        &cx.root,
        &req,
        timeout,
    )?;
    if let (Some(pkg),Some(_))=(package,task) {
        req["request"]=json!("evidence");
        req["evidence"]=response.get_mut("evidence").ok_or("missing execution evidence")?.take();
        let executable=cx.root.join(&pkg.evidence).canonicalize().map_err(|e|e.to_string())?;
        response=process::call(&executable,&cx.root,&req,timeout)?;
    }
    let key = if task.is_some() { "results" } else { "tasks" };
    serde_json::from_value(response[key].take()).map_err(|e| format!("invalid {key}: {e}"))
}

fn plan(cx: &Context, d: &RunnerDecl, checks: &[Check]) -> Result<Vec<Task>, String> {
    let tasks: Vec<Task> = call(cx, d, checks, None)?;
    let mut ids = BTreeSet::new();
    let mut remaining: BTreeSet<_> = checks.iter().map(|c| &c.id).collect();
    for t in &tasks {
        if t.id.trim().is_empty() || !ids.insert(&t.id) || t.satisfies.is_empty() {
            return Err("tasks need unique ids and nonempty satisfies".into());
        }
        for id in &t.satisfies {
            if !remaining.remove(id) {
                return Err(format!("unexpected or repeated check {id}"));
            }
            let check = checks.iter().find(|c| c.id == *id).unwrap();
            if let Some(f) = t.inputs.iter().find(|p| !check.inputs.contains(*p)) {
                return Err(format!("declare `{f}` in runner inputs for {id}"));
            }
        }
    }
    if !remaining.is_empty() {
        return Err(format!("unplanned checks: {remaining:?}"));
    }
    Ok(tasks)
}

fn record(c: &Check, verdict: &str, evidence: Vec<String>) -> Result<(), String> {
    let mut entry = read_entry(&c.path)?;
    ledger::add_judgement(
        &mut entry,
        Judgement {
            fingerprint: c.fp.clone(),
            verdict: verdict.into(),
            evidence,
        },
    );
    ledger::write(&c.path, &entry)
}

fn run(cx: &Context, d: &RunnerDecl, checks: &[Check], task: &Task, ws: &crate::Workspace) -> Result<Vec<FileRun>, String> {
    ws.ensure_current()?;
    println!("▶ {} / {} ({} checks)", d.name, task.id, checks.len());
    let reports: Vec<Report> = call(cx, d, checks, Some(task))?;
    let mut seen = BTreeSet::new();
    let mut results = vec![];
    for report in &reports {
        if !seen.insert(&report.id) || !checks.iter().any(|c| c.id == report.id) {
            return Err(format!("unexpected or repeated result {}", report.id));
        }
    }
    let store = report::prepare(&cx.root, &reports)?;
    // A changed file or newly introduced link must not receive credit for the previous run.
    ws.ensure_current()?;
    let fresh = verify::context(cx.model, &cx.root)?;
    fresh.memoize_hashes();
    let now: BTreeMap<_, _> = evaluations(&fresh)?
        .into_iter()
        .flat_map(|e| e.checks)
        .map(|(_, c, _)| (c.id, c.fp))
        .collect();
    for c in checks {
        if now.get(&c.id) != Some(&c.fp) {
            return Err(format!("inputs changed during verification of {}", c.id));
        }
    }
    for c in checks {
        let r = reports.iter().find(|r| r.id == c.id);
        let passed = r.is_some_and(|r| r.passed);
        let detail = r
            .map(|r| r.detail.clone())
            .unwrap_or_else(|| "extension omitted result".into());
        if let Some(r) = r {
            store(c, r)?;
        }
        results.push(FileRun {
            file: c.id.clone(),
            passed,
            detail,
        });
    }
    Ok(results)
}

pub fn execute(cx: &Context, all: bool, ws: &crate::Workspace) -> Result<Vec<FileRun>, String> {
    // A previous delivery must not masquerade as the outcome of an interrupted run.
    let dir = cx.root.join(".probata/runs");
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&ignore, "*\n").map_err(|e| e.to_string())?;
    }
    let latest = dir.join("results.json");
    if latest.try_exists().map_err(|e|e.to_string())? {
        std::fs::remove_file(latest).map_err(|e|e.to_string())?;
    }
    let mut groups: BTreeMap<String, Vec<Check>> = BTreeMap::new();
    for (name, c, valid) in evaluations(cx)?.into_iter().flat_map(|e| e.checks) {
        if all || !valid {
            groups.entry(name).or_default().push(c);
        }
    }
    let mut out = vec![];
    for (name, checks) in groups {
        ws.ensure_current()?;
        let d = &cx.model.runners[&name];
        // An interrupted recheck must not leave the previous green result active.
        for c in &checks {
            if matches!(state(&c.path, &c.fp)?, "valid" | "unmet") {
                record(c, "incomplete", vec![])?;
            }
        }
        let tasks = match plan(cx, d, &checks) {
            Ok(t) => t,
            Err(e) => {
                out.push(FileRun {
                    file: name,
                    passed: false,
                    detail: e,
                });
                continue;
            }
        };
        for task in tasks {
            let subset: Vec<_> = checks.iter().filter(|c| task.satisfies.contains(&c.id)).cloned().collect();
            match run(cx, d, &subset, &task, ws) {
                Ok(rows) => out.extend(rows),
                Err(e) => out.push(FileRun {
                    file: format!("{name}/{}", task.id),
                    passed: false,
                    detail: e,
                }),
            }
        }
    }
    Ok(out)
}
