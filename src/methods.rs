//! Project methods. Evaluation is local. Only verify invokes the method executables.
//! A check is one (rule, method) pair. A task may cover several checks, and
//! adequacy is a single review of the union of a rule's linked tests.
use crate::coverage::path_matches;
use crate::process;
use crate::ledger::{self, Inputs, JudgedEntry, Judgement};
use crate::model::{Component, Machine, Model, Rule, RunnerDecl};
use crate::verify::{self, Context, FileRun, Item, MISSING, RuleStatus, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod report;
pub mod package;

const PROTOCOL: &str = "probata.methods/1";
pub fn digest(v: Value) -> String {
    blake3::hash(crate::canonical::json(&v).as_bytes()).to_hex()[..32].to_string()
}

fn relative(p: &str) -> bool {
    p.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn selectors(d: &RunnerDecl) -> Result<Vec<String>, String> {
    let mut config = crate::rules::props_json(&d.settings);
    serde_json::from_value(config.as_object_mut().unwrap().remove("selectors").unwrap_or(json!([])))
        .map_err(|_| "selectors must be a list of project paths".into())
}

fn duration(v: Option<Value>, name: &str, default: Duration) -> Result<Duration, String> {
    match v {
        None => Ok(default),
        Some(t) => Ok(Duration::from_secs(
            t.as_str()
                .and_then(crate::model::duration_secs)
                .filter(|s| *s > 0)
                .ok_or(format!("{name} must be a positive duration such as 10min"))?,
        )),
    }
}

/// A runner's limits: `timeout` bounds the run, or only its execution when the extension measures
/// it (it starts the clock when the tool leaves its queue); `hang` then bounds the whole call.
pub struct Limits {
    pub timeout: Duration,
    pub hang: Duration,
}

fn limits(d: &RunnerDecl) -> Result<Limits, String> {
    let config = crate::rules::props_json(&d.settings);
    Ok(Limits {
        timeout: duration(config.get("timeout").cloned(), "timeout", process::RUN)?,
        hang: duration(config.get("hang").cloned(), "hang", process::HANG)?,
    })
}

fn settings(d: &RunnerDecl) -> Result<(Value, Vec<String>, Duration), String> {
    limits(d)?;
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
    obj.remove("hang");
    let timeout = duration(obj.remove("timeout"), "timeout", process::RUN)?;
    Ok((config, inputs, timeout))
}

/// Whether the runner also runs a suite (its `suite` setting): a suite's tests can read any file.
fn runs_suite(d: &RunnerDecl) -> bool {
    crate::rules::props_json(&d.settings).get("suite").is_some_and(|v| !v.is_null() && *v != json!([]))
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
    /// What its fingerprint rests on, stored with its pass.
    #[serde(skip)]
    fingerprint_inputs: Vec<ledger::Input>,
}

fn read_entry(cx: &Context, path: &Path) -> Result<JudgedEntry, String> {
    let Some(bytes) = cx.tree.read_at_path(path)? else {
        return Ok(JudgedEntry::default());
    };
    parse_entry(path, &bytes)
}
/// The entry on disk, for what writes it or reads the working folder.
fn stored_entry(path: &Path) -> Result<JudgedEntry, String> {
    match std::fs::read(path) {
        Ok(bytes) => parse_entry(path, &bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(JudgedEntry::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
pub(crate) fn parse_entry(path: &Path, bytes: &[u8]) -> Result<JudgedEntry, String> {
    let entry: JudgedEntry = serde_json::from_slice(bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if ledger::check(&entry).is_err() {
        return Err(format!("invalid method ledger: {}", path.display()));
    }
    Ok(entry)
}
fn state(cx: &Context, path: &Path, fp: &str) -> Result<&'static str, String> {
    let entry = read_entry(cx, path)?;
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

/// The state of a check at a fingerprint, and what changed since the newest recorded entry when it
/// is stale.
fn state_of(cx: &Context, path: &Path, fp: &str, now: &Inputs) -> Result<(&'static str, Vec<String>), String> {
    let s = state(cx, path, fp)?;
    if s != "stale" {
        return Ok((s, vec![]));
    }
    let entry = read_entry(cx, path)?;
    let stored = entry.entries.first().map(Judgement::fingerprint_inputs).unwrap_or_default();
    Ok((s, if stored.is_empty() { vec!["recorded before Probata kept its inputs".into()] } else { ledger::changes(&stored, &now.list()) }))
}

/// The boundaries of the components a component depends on: a change there reopens its checks
/// through the boundary and its contract file, not through the other component's code.
fn contracts<'a>(cx: &Context<'a>, c: &Component) -> Vec<(&'a str, &'a crate::model::Boundary)> {
    c.depends.iter().filter_map(|d| cx.model.components.get_key_value(&d.component))
        .flat_map(|(id, dep)| dep.boundaries.iter().map(move |b| (id.as_str(), b))).collect()
}

/// The marked functions of a test file this unit's marks name, with their same-file helpers and
/// the file's common lines, as `file#function` → digest; `None` when any of them cannot be sliced.
fn test_functions(cx: &Context, file: &str, links: &[Link]) -> Option<Vec<(String, String)>> {
    let text = crate::verify::hashed_text(&cx.tree, file)?;
    links.iter().filter(|l| l.file == file).map(|l| {
        crate::functions::slice(file, &text, l.line).map(|(name, part)| (format!("{file}#{name}"), digest(json!(part))))
    }).collect()
}

pub struct Evaluation {
    pub items: Vec<Item>,
    pub status: RuleStatus,
    pub review: Option<(String, Vec<String>)>,
    /// What the joint review's fingerprint rests on.
    pub review_inputs: Vec<ledger::Input>,
    pub judgments: Vec<Judgment>,
    checks: Vec<(String, Check, bool)>,
}

impl Evaluation {
    /// State of a single declared method, independent of the joint review.
    pub fn method_state(&self, method: &str) -> &'static str {
        self.items.iter().find(|i| i.method.as_deref() == Some(method)).map_or("valid", |i| i.state)
    }

    /// Where each check records its result, and at which fingerprint.
    #[cfg(test)]
    pub fn fingerprints(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.checks.iter().map(|(_, check, _)| (check.path.as_path(), check.fp.as_str()))
    }

    /// What each check's fingerprint rests on.
    #[cfg(test)]
    pub fn inputs(&self) -> Vec<&[ledger::Input]> {
        self.checks.iter().map(|(_, check, _)| check.fingerprint_inputs.as_slice()).collect()
    }

    /// The fingerprint of the check of a method with a runner and a marked test.
    pub fn fingerprint_of(&self, method: &str) -> Option<&str> {
        self.checks.iter().find(|(m, _, _)| m == method).map(|(_, check, _)| check.fp.as_str())
    }

    /// The exact hashed inputs of each runnable method. Keep the execution protocol private.
    pub fn runs(&self) -> impl Iterator<Item = (&str, &str, &BTreeSet<String>, &BTreeSet<String>)> {
        self.checks.iter().map(|(method, check, _)| (method.as_str(), check.id.as_str(), &check.review_files, &check.inputs))
    }
}

/// A runner or shared input can reopen checks outside the selected files' owners.
pub fn affected_runners(model: &Model, given: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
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
    pub inputs: Vec<ledger::Input>,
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
    let mut review_inputs = Inputs::default();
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
            changed: vec![],
            fingerprint: None,
            by: None,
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
            let mut ji = Inputs::default();
            ji.add("meaning", "rule", meaning.clone());
            ji.add("method", method, digest(json!(["judgment/1", j.kind, j.by])));
            ji.add("criteria", "rule", digest(json!(criteria)));
            for (f, h) in &files {
                ji.add("evidence", f.clone(), h.clone());
            }
            if !j.looks_at_files() {
                missing = scopes.iter().find(|p| !cx.files.iter().any(|f| path_matches(p, f))).map(|p| format!("scope `{p}` matches no file"));
                let code = code_read(cx, c, &reference, &scopes);
                if code.is_empty() && missing.is_none() {
                    missing = Some("no code to read: no file implements it, matches its scopes or belongs to its component".into());
                }
                let code: Vec<(String, String)> = code.into_iter().map(|f| { let h = cx.file_hash(&f); (f, h) }).collect();
                if missing.is_none() {
                    missing = code.iter().find(|(_, h)| h == MISSING).map(|(f, _)| format!("code `{f}` is missing or unreadable"));
                }
                for (f, h) in code {
                    item.read.push(format!("[{method}] code {f}"));
                    ji.add("code", f, h);
                }
            }
            if missing.is_none() {
                missing.clone_from(&gone);
            }
            let fp = ji.fingerprint();
            item.by = Some(j.by.clone());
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
                None => {
                    item.fingerprint = Some(fp.clone());
                    let (s, changed) = state_of(cx, &path, &fp, &ji)?;
                    item.changed = changed;
                    s
                }
            };
            judgments.push(Judgment { method: method.into(), by: j.by.clone(), path, fingerprint: fp, evidence: files, missing, read: item.read.clone(), inputs: ji.list() });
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
            item.read.extend(cx.model.unadded.get(method).map(|why| format!("[{method}] {why}")));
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
        let mut roles: Vec<(&str, String)> = files.iter().map(|f| ("test", f.clone())).collect();
        roles.extend(cx.owned_files(c).iter().map(|f| ("owned", f.clone())));
        if let Some(mapped)=cx.implementations.get(&reference){roles.extend(mapped.iter().map(|f| ("implementation", f.clone())));}
        // A file deleted from the folder is in no commit of it, staged or not.
        let versioned: Vec<&String> = cx.files.iter().filter(|f| !cx.tree.deleted(f)).collect();
        for path in &scopes {
            let matched:Vec<_>=versioned.iter().copied().filter(|f|path_matches(path,f)).cloned().collect();
            if matched.is_empty(){return Err(format!("unmatched scope {path} on {reference}"))}
            roles.extend(matched.into_iter().map(|f| ("scope", f)));
        }
        let (_, patterns, _) = settings(d)?;
        for pattern in patterns {
            let matched: Vec<_> = versioned.iter().copied().filter(|f| path_matches(&pattern, f)).cloned().collect();
            if matched.is_empty() {
                return Err(format!("runner {method}: input `{pattern}` matches no tracked file"));
            }
            roles.extend(matched.into_iter().map(|f| ("runner-input", f)));
        }
        let package=cx.model.packages.get(method);
        if let Some(pkg)=package {
            // Files no component owns stay shared, and the files that select the tests always
            // count. Another component's files count only through its contracts, below. An
            // explicit mapping isolates a file this rule does not need.
            let mapped = cx.implementations.contains_key(&reference);
            let foreign = cx.foreign_owned(c);
            roles.extend(versioned.iter().copied().filter(|f| {
                let selects = pkg.selectors.iter().any(|p| path_matches(p, f));
                !f.starts_with(".probata/") && !f.ends_with(".probata")
                    && (selects || (!foreign.contains(f.as_str()) && (!mapped || !cx.assigned.contains(*f))))
            }).map(|f| ("shared", f.clone())));
            roles.extend(pkg.files().into_iter().map(|f| ("package", f.clone())));
        }
        roles.push(("runner", d.path.clone()));
        if runs_suite(d) {
            let counted: BTreeSet<String> = roles.iter().map(|(_, f)| f.clone()).collect();
            roles.extend(versioned.iter().copied()
                .filter(|f| !f.starts_with(".probata/") && !f.ends_with(".probata") && !counted.contains(*f))
                .map(|f| ("suite", f.clone())));
        }
        roles.retain(|(role, f)| *role == "runner" || !cx.tree.deleted(f));
        let mut fpi = Inputs::default();
        for (role, f) in &roles {
            let h = cx.file_hash(f);
            if h == MISSING {
                return Err(format!("runner {method}: missing or unreadable input {f}"));
            }
            fpi.add(role, f.clone(), h);
        }
        let inputs: BTreeSet<String> = roles.into_iter().map(|(_, f)| f).collect();
        for (dep, b) in contracts(cx, c) {
            fpi.add("boundary", format!("{dep}/{}", b.id), digest(crate::rules::props_json(&b.props)));
            if let Some(path) = crate::boundaries::contract(b) {
                if !cx.files.contains(&path) {
                    return Err(format!("runner {method}: contract `{path}` of boundary `{dep}/{}` is not a versioned file", b.id));
                }
                let h = cx.file_hash(&path);
                if h == MISSING {
                    return Err(format!("runner {method}: missing or unreadable input {path}"));
                }
                fpi.add("contract", path.clone(), h);
            }
        }
        let id = format!("{reference}[{method}]");
        let config = crate::rules::props_json(&d.settings);
        let config=package.map_or(config,|p|json!({"uses":p.uses}));
        fpi.add("meaning", "rule", meaning.clone());
        fpi.add("method", method, digest(json!([PROTOCOL, d.path, config])));
        let fp = fpi.fingerprint();
        selection.insert(method, json!([d.path, settings(d)?.0, cx.file_hash(&d.path)]));
        read.push(format!("[{method}] runner {}:{}", d.loc.file, d.loc.line));
        let path = cx
            .root
            .join(".probata/ledger")
            .join(&c.id)
            .join("methods")
            .join(&ledger_id)
            .join(format!("{method}.json"));
        let (current, changed) = state_of(cx, &path, &fp, &fpi)?;
        if current != "valid" {
            item.kind = "test";
            item.state = current;
            item.changed = changed;
            item.fingerprint = Some(fp.clone());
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
            match files.contains(f).then(|| test_functions(cx, f, &links)).flatten() {
                Some(parts) => parts.into_iter().for_each(|(id, d)| review_inputs.add("test-function", id, d)),
                None => review_inputs.add(if files.contains(f) { "test" } else { "selection-file" }, f.clone(), cx.file_hash(f)),
            }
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
                fingerprint_inputs: fpi.list(),
            },
            current == "valid",
        ));
    }
    let mut review = None;
    if !checks.is_empty() && items.iter().all(|i| i.kind == "manual" || i.kind == "judgment") {
        review_inputs.add("meaning", "rule", meaning.clone());
        for (m, s) in &selection {
            review_inputs.add("selection", m.to_string(), digest(s.clone()));
        }
        let fp = review_inputs.fingerprint();
        let (current, changed) = state_of(cx, &ledger::adequate_path(&cx.root, &c.id, &ledger_id), &fp, &review_inputs)?;
        if current != "valid" {
            items.push(Item {
                method: None,
                kind: "adequate",
                subject: reference.clone(),
                state: current,
                read: read.clone(),
                changed,
                fingerprint: Some(fp.clone()),
                by: None,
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
        review_inputs: review_inputs.list(),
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
    let package=cx.model.packages.get(&d.name);
    let wait = wait_limit(package, &limits(d)?);
    if let Some(t) = task {
        req["task"] = json!(t);
        req["limits"] = json!({ "execution": timeout.as_secs() });
        if let Some(dir) = cx.pass.borrow().as_ref() {
            req["pass"] = json!(dir.display().to_string());
        }
    }
    let mut exe=process::exe(d,&cx.root);
    if let Some(pkg)=package {
        req["uses"]=json!(pkg.uses);
        if task.is_none(){exe=cx.root.join(&pkg.resolve).canonicalize().map_err(|e|e.to_string())?;}
    }
    let mut response = process::call(
        &exe,
        &cx.root,
        &req,
        if task.is_some() { wait } else { timeout },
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

/// How long the host waits for a run: the whole `timeout`, unless the extension measures the
/// execution itself, when only `hang` bounds the call, queue included.
pub fn wait_limit(package: Option<&package::Package>, l: &Limits) -> Duration {
    if package.is_some_and(|p| p.measures_execution) { l.hang } else { l.timeout }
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
    let mut entry = stored_entry(&c.path)?;
    let mut result = Judgement { fingerprint: c.fp.clone(), verdict: verdict.into(), evidence, inputs: c.fingerprint_inputs.clone() };
    result.set_kind(Some("test"));
    ledger::add_judgement(&mut entry, result);
    ledger::write(&c.path, &entry)
}

fn run(cx: &Context, d: &RunnerDecl, checks: &[Check], task: &Task, ws: &crate::Workspace) -> Result<Vec<FileRun>, String> {
    ws.ensure_current()?;
    // Progress goes to stderr: stdout stays the command's answer, JSON included.
    eprintln!("▶ {} / {} ({} checks)", d.name, task.id, checks.len());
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
    // Summaries the extensions share within this pass, so a shared target runs once.
    let pass = dir.join("pass");
    if pass.exists() {
        std::fs::remove_dir_all(&pass).map_err(|e| e.to_string())?;
    }
    *cx.pass.borrow_mut() = Some(pass.clone());
    let out = execute_pass(cx, all, ws);
    *cx.pass.borrow_mut() = None;
    let _ = std::fs::remove_dir_all(&pass);
    out
}

fn execute_pass(cx: &Context, all: bool, ws: &crate::Workspace) -> Result<Vec<FileRun>, String> {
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
            if matches!(state(cx, &c.path, &c.fp)?, "valid" | "unmet") {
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
