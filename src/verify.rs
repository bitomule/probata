//! Verification, without declaring what to run:
//!
//! - What a test proves on its own is a **unit**: a rule, or a machine's event. Inside a rule, each
//!   case and each typed example is a part that a test must cite by name (`rule/case`): a rule is
//!   not verified while one of its conditions goes untested.
//! - A test cites the unit it proves (`spec:` mark). An extension with a **runner** (`bazel`, `mav`)
//!   knows how to run that file and read whether it passed. `probata verify` runs the pending files
//!   and writes a pass per file, at the fingerprint of that file, the component's code and the
//!   meaning of the rules it cites. Nobody types "pass".
//! - A passing test proves a rule only if it really checks it: an **adequate** judgement.
//! - A judged rule needs a **judged** judgement resting on its evidence.
//!
//! `probata validate` lists every item that is not valid; a validator (an agent that did not write
//! the work, per the validation skill) runs `verify` and records judgements with `probata judge`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::coverage::{self, path_matches};
use crate::extension::{self, CheckResult};
use crate::ledger::{self, JudgedEntry, Judgement, SuiteEntry};
use crate::model::{Binding, Component, ExtDecl, Machine, Model, Rule, Runner};
use crate::typed::TypeSchema;

const IMAGE: &[&str] = &["png", "jpg", "jpeg", "webp"];
const VIDEO: &[&str] = &["mov", "mp4", "webm"];

fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..32].to_string()
}

/// Fingerprint of a rule's meaning: its model without locations.
pub fn rule_hash(rule: &Rule) -> String {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("loc");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(rule).unwrap_or_default();
    strip(&mut v);
    if let Value::Object(m) = &mut v {
        m.remove("seen_in");
    }
    hash(v.to_string().as_bytes())
}

/// Fingerprint of a decision's meaning: its status, texts and replacement, without locations.
pub fn decision_hash(d: &crate::model::Decision) -> String {
    let mut v = serde_json::json!({ "status": d.status, "says": d.says, "because": d.because, "considered": d.considered, "superseded_by": d.superseded_by });
    if d.adr { v["supersedes"] = serde_json::json!(d.supersedes.as_ref().map(|l| &l.path)); }
    hash(v.to_string().as_bytes())
}

fn file_hash(root: &Path, f: &str) -> String {
    std::fs::read(root.join(f)).map(|b| hash(&b)).unwrap_or_else(|_| "missing".into())
}

fn owned(c: &Component, f: &str) -> bool {
    c.owns.iter().any(|p| path_matches(&p.path, f)) && !c.owns_not.iter().any(|p| path_matches(&p.path, f))
}

pub fn find_rule<'a>(model: &'a Model, reference: &str) -> Option<&'a Rule> {
    let (c, r) = reference.split_once('/')?;
    model.components.get(c)?.rules.iter().find(|x| x.id == r)
}

fn find_event<'a>(model: &'a Model, reference: &str) -> Option<(&'a Machine, &'a str)> {
    let [c, m, e] = reference.split('/').collect::<Vec<_>>()[..] else { return None };
    let machine = model.components.get(c)?.machines.iter().find(|x| x.id == m)?;
    let event = machine.transitions.iter().find(|t| t.event == e)?;
    Some((machine, event.event.as_str()))
}

/// The unit a mark proves: `comp/rule` for a rule or one of its parts, `comp/Machine/event`.
fn unit_of(reference: &str) -> String {
    let parts: Vec<&str> = reference.split('/').collect();
    match parts.as_slice() {
        [c, m, e] if m.starts_with(|ch: char| ch.is_ascii_uppercase()) => format!("{c}/{m}/{e}"),
        [c, r, ..] => format!("{c}/{r}"),
        _ => reference.to_string(),
    }
}

/// Fingerprint of a unit's meaning: a rule without locations, or an event's transitions.
fn unit_hash(model: &Model, unit: &str) -> Option<String> {
    if let Some(r) = find_rule(model, unit) {
        return Some(rule_hash(r));
    }
    let (m, e) = find_event(model, unit)?;
    let meaning: Vec<_> = m.transitions.iter().filter(|t| t.event == e).map(|t| (&t.from, &t.to, &t.guard)).collect();
    Some(hash(serde_json::to_string(&meaning).unwrap_or_default().as_bytes()))
}

/// The parts of a rule a test must cite by name: its cases and its typed examples. A prose
/// example illustrates; nothing checks it, so nothing has to cite it.
pub fn parts_to_cite(r: &Rule) -> Vec<&str> {
    let typed = |e: &&crate::model::Example| e.given.iter().chain(&e.expect).any(|b| matches!(b, Binding::Typed { .. }));
    r.cases.iter().map(|c| c.id.as_str()).chain(r.examples.iter().filter(typed).map(|e| e.id.as_str())).collect()
}

/// Every unit of the model: rules, then machine events.
pub fn units(model: &Model) -> Vec<(&Component, String)> {
    let mut out = vec![];
    for c in model.components.values() {
        out.extend(c.rules.iter().map(|r| (c, format!("{}/{}", c.id, r.id))));
        for m in &c.machines {
            let mut seen = BTreeSet::new();
            for t in m.transitions.iter().filter(|t| seen.insert(t.event.clone())) {
                out.push((c, format!("{}/{}/{}", c.id, m.id, t.event)));
            }
        }
    }
    out
}

/// The values a judged rule's `across` dimension takes: the listed ones, or all of its kind.
fn across_values(model: &Model, comp: &Component, a: &crate::model::Across) -> Vec<String> {
    if !a.values.is_empty() {
        return a.values.clone();
    }
    let (c, k) = match a.kind.split_once('/') {
        Some((c, k)) => (model.components.get(c), k),
        None => (Some(comp), a.kind.as_str()),
    };
    c.and_then(|c| c.kinds.iter().find(|x| x.id == k)).map(|k| k.values.clone()).unwrap_or_default()
}

/// Everything the commands need, computed once from the model and the files git tracks.
pub struct Context<'a> {
    pub model: &'a Model,
    pub root: PathBuf,
    pub files: Vec<String>,
    /// File → the units (`component/rule`, `component/Machine/event`) it cites.
    pub cites: BTreeMap<String, BTreeSet<String>>,
    /// File → exactly what it cites, parts included (`component/rule/case`).
    pub marks: BTreeMap<String, BTreeSet<String>>,
    /// Rule → method → locations of explicit test links.
    pub implementations: crate::impact::Index,
    pub assigned: BTreeSet<String>,
    pub method_links: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// Rule → the evidence files its extension facts find.
    pub found_evidence: BTreeMap<String, Vec<String>>,
    /// The citing files some runner runs, found once: the questions below ask it per unit.
    pub run_files: BTreeSet<String>,
    /// The `check` answer of each typed rule, asked once per command.
    checks: RefCell<BTreeMap<String, Result<CheckResult, String>>>,
    /// While set, every file a fingerprint hashes is noted here: what that fingerprint rests on.
    trace: RefCell<Option<BTreeSet<String>>>,
    /// File hashes, kept once `memoize_hashes` is called: for commands that change nothing on disk.
    hashes: RefCell<Option<HashMap<String, String>>>,
    /// Component → the versioned files it owns, and rule → the files it watches, found once.
    owned: RefCell<HashMap<String, Rc<Vec<String>>>>,
    watched: RefCell<HashMap<String, Rc<Vec<String>>>>,
    /// Whether `files` is sorted, as git lists it: then a pattern is looked up by bisection.
    sorted: bool,
}

/// The versioned files and their marks (`coverage::versioned_marks`: only the files the marks
/// cache does not answer for are read), and the evidence extensions find by name.
pub fn context<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let (files, marks) = coverage::versioned_marks(root)?;
    crate::timing::mark("versioned files and marks");
    let mut cx = Context::new(model, root, files);
    let exempt: Vec<_> = model.components.values().flat_map(|c| &c.exempt).collect();
    let mut direct=crate::impact::Index::new();
    for m in marks.iter().filter(|m| !exempt.iter().any(|e| path_matches(&e.path, &m.file))) {
        if m.method.as_deref()==Some(crate::impact::IMPLEMENTATION) {
            crate::impact::resolve(model,m)?;
            direct.entry(m.reference.clone()).or_default().insert(m.file.clone());
        } else if coverage::resolves(model,&m.reference) {cx.add_mark(m);}
    }
    cx.implementations = crate::impact::expand(model, &direct);
    cx.assigned = cx.implementations.values().flatten().cloned().collect();
    let found: Vec<coverage::Mark> = coverage::fact_evidence(model, &cx.files)
        .into_iter()
        .flat_map(|(c, r, _, _, fs)| fs.into_iter().map(move |p| coverage::Mark { method: None, file: p.clone(), line: 0, reference: format!("{}/{}", c.id, r.id) }))
        .collect();
    found.iter().for_each(|m| cx.add_mark(m));
    cx.run_files = cx.cites.keys().filter(|f| cx.runner_for(f).is_some()).cloned().collect();
    Ok(cx)
}

/// The context as `coverage::report` builds it, reading every versioned file: what `context` is
/// compared with.
#[cfg(test)]
pub fn context_from_report<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let mut cx = Context::new(model, root, coverage::git_files(root)?);
    coverage::report(model, root)?.marks.iter().for_each(|m| cx.add_mark(m));
    cx.run_files = cx.cites.keys().filter(|f| cx.runner_for(f).is_some()).cloned().collect();
    Ok(cx)
}

impl<'a> Context<'a> {
    fn new(model: &'a Model, root: &Path, files: Vec<String>) -> Self {
        Context {
            model,
            root: root.to_path_buf(),
            cites: BTreeMap::new(),
            marks: BTreeMap::new(),
            implementations: Default::default(),
            assigned: BTreeSet::new(),
            method_links: BTreeMap::new(),
            found_evidence: BTreeMap::new(),
            run_files: BTreeSet::new(),
            checks: RefCell::new(BTreeMap::new()),
            trace: RefCell::new(None),
            hashes: RefCell::new(None),
            owned: RefCell::new(HashMap::new()),
            watched: RefCell::new(HashMap::new()),
            sorted: files.is_sorted(),
            files,
        }
    }

    fn add_mark(&mut self, m: &coverage::Mark) {
        if let Some(mut methods) = find_rule(self.model, &m.reference).and_then(Rule::methods) {
            let Some(method) = m.method.as_ref().filter(|name| methods.any(|n| n == name.as_str())) else { return };
            self.method_links.entry(m.reference.clone()).or_default()
                .entry(method.clone()).or_default().push(format!("{}:{}", m.file, m.line));
        }
        self.cites.entry(m.file.clone()).or_default().insert(unit_of(&m.reference));
        self.marks.entry(m.file.clone()).or_default().insert(m.reference.clone());
        if m.line == 0 {
            self.found_evidence.entry(m.reference.clone()).or_default().push(m.file.clone());
        }
    }
}

impl Context<'_> {
    /// From now on, each file is hashed once: for a command that changes nothing on disk while it runs.
    pub fn memoize_hashes(&self) {
        self.hashes.borrow_mut().get_or_insert_with(HashMap::new);
    }

    /// The versioned files a component owns.
    pub(crate) fn owned_files(&self, c: &Component) -> Rc<Vec<String>> {
        if let Some(v) = self.owned.borrow().get(&c.id) {
            return v.clone();
        }
        let v: Rc<Vec<String>> = Rc::new(self.matching(c.owns.iter().map(|o| o.path.as_str())).into_iter().filter(|f| owned(c, f)).cloned().collect());
        self.owned.borrow_mut().insert(c.id.clone(), v.clone());
        v
    }

    /// The versioned files any of `patterns` match (`coverage::path_matches`), in their order.
    /// Git lists them sorted: each pattern looks only among the paths that start with what it
    /// fixes before its first wildcard, found by bisection.
    fn matching<'p>(&self, patterns: impl IntoIterator<Item = &'p str>) -> Vec<&String> {
        self.matching_at(patterns).into_iter().map(|i| &self.files[i]).collect()
    }

    fn matching_at<'p>(&self, patterns: impl IntoIterator<Item = &'p str>) -> BTreeSet<usize> {
        let mut at: BTreeSet<usize> = BTreeSet::new();
        for p in patterns {
            let range = if self.sorted {
                let fixed = &p[..p.find(['*', '?']).unwrap_or(p.len())];
                let lo = self.files.partition_point(|f| f.as_str() < fixed);
                lo..lo + self.files[lo..].partition_point(|f| f.starts_with(fixed))
            } else {
                0..self.files.len()
            };
            at.extend(range.filter(|i| path_matches(p, &self.files[*i])));
        }
        at
    }

    /// The versioned files a rule (`component/rule`) watches.
    fn watched_by(&self, reference: &str, r: &Rule) -> Rc<Vec<String>> {
        if let Some(v) = self.watched.borrow().get(reference) {
            return v.clone();
        }
        let mut files:BTreeSet<_>=self.matching(r.watches.iter().map(|w| w.path.as_str())).into_iter().cloned().collect();
        if let Some(links)=self.implementations.get(reference){files.extend(links.iter().cloned());}
        let v:Rc<Vec<String>>=Rc::new(files.into_iter().collect());
        self.watched.borrow_mut().insert(reference.to_string(), v.clone());
        v
    }

    /// The hash of a versioned file, as every fingerprint reads it.
    pub(crate) fn file_hash(&self, f: &str) -> String {
        if let Some(t) = self.trace.borrow_mut().as_mut() {
            t.insert(f.to_string());
        }
        if let Some(memo) = self.hashes.borrow_mut().as_mut() {
            return memo.entry(f.to_string()).or_insert_with(|| file_hash(&self.root, f)).clone();
        }
        file_hash(&self.root, f)
    }

    /// Runs `f` (a fingerprint) and returns, with its result, the files it hashed: exactly the
    /// files whose change would change that fingerprint. `probata context` asks this to say what
    /// a change to some files reopens, without changing them.
    pub fn files_hashed_by<T>(&self, f: impl FnOnce() -> T) -> (T, BTreeSet<String>) {
        let outer = self.trace.replace(Some(BTreeSet::new()));
        let out = f();
        let seen = self.trace.replace(outer).unwrap_or_default();
        if let Some(t) = self.trace.borrow_mut().as_mut() {
            t.extend(seen.iter().cloned());
        }
        (out, seen)
    }

    /// A rule whose type an extension offers, with its type and that extension.
    pub fn typed_ext(&self, reference: &str) -> Option<(&Rule, &TypeSchema, &ExtDecl)> {
        let r = find_rule(self.model, reference)?;
        let schema = self.model.types.get(r.ty.as_deref()?)?;
        let ext = schema.extension.as_deref()?;
        let d = self.model.ext_decls.iter().find(|d| d.name == ext)?;
        Some((r, schema, d))
    }

    /// A typed rule's evidence: the versioned files its type reads (its `evidence` globs) that
    /// cite the rule or one of its examples.
    pub fn typed_evidence(&self, reference: &str, schema: &TypeSchema) -> Vec<String> {
        let prefix = format!("{reference}/");
        self.marks
            .iter()
            .filter(|(_, ms)| ms.iter().any(|m| m == reference || m.starts_with(&prefix)))
            .filter(|(f, _)| schema.evidence.is_empty() || schema.evidence.iter().any(|g| path_matches(g, f)))
            .map(|(f, _)| f.clone())
            .collect()
    }

    /// The extension's `check` of a typed rule, asked once.
    pub fn typed_check(&self, reference: &str) -> Result<CheckResult, String> {
        if let Some(hit) = self.checks.borrow().get(reference) {
            return hit.clone();
        }
        let (r, schema, d) = self.typed_ext(reference).ok_or_else(|| format!("`{reference}` is not a rule whose type an extension offers"))?;
        let evidence = self.typed_evidence(reference, schema);
        let got = extension::check(d, &self.root, reference, r, &evidence, &self.files);
        self.checks.borrow_mut().insert(reference.to_string(), got.clone());
        got
    }

    /// A typed rule's pass holds while the rule's meaning (its properties), the files the
    /// extension said its answer rests on (`inputs`), the component's code and the files the
    /// rule watches stay as they were.
    pub fn typed_fingerprint(&self, c: &Component, reference: &str, inputs: &[String]) -> String {
        let r = find_rule(self.model, reference);
        let mut text = format!("typed/1\n{reference}\0{}\n", r.map(rule_hash).unwrap_or_default());
        for f in inputs {
            text.push_str(&format!("input\0{f}\0{}\n", self.file_hash(f)));
        }
        for f in self.owned_files(c).iter() {
            text.push_str(&format!("{f}\0{}\n", self.file_hash(f)));
        }
        for f in r.map(|r| self.watched_by(reference, r)).unwrap_or_default().iter() {
            text.push_str(&format!("watch\0{f}\0{}\n", self.file_hash(f)));
        }
        hash(text.as_bytes())
    }

    /// An adequate judgement of a typed rule rests on its meaning, the decisions it rests on and
    /// the files the extension's answer rests on.
    pub fn typed_adequate_fingerprint(&self, reference: &str, inputs: &[String]) -> String {
        let mut text = format!("adequate-typed/1\n{}\n", unit_hash(self.model, reference).unwrap_or_default());
        for l in find_rule(self.model, reference).map(|r| r.rests_on.as_slice()).unwrap_or(&[]) {
            let h = crate::types::find_decision(self.model, &l.path).map(decision_hash).unwrap_or_default();
            text.push_str(&format!("rests on\0{}\0{h}\n", l.path));
        }
        for f in inputs {
            text.push_str(&format!("{f}\0{}\n", self.file_hash(f)));
        }
        hash(text.as_bytes())
    }

    /// The runner that runs a file, from the extensions the citing components use: the first whose
    /// `runs` globs match it. Production code and evidence that cite a rule are not tests.
    pub fn runner_for(&self, file: &str) -> Option<&Runner> {
        let comps: BTreeSet<&str> = self.cites.get(file)?.iter().filter(|r| find_rule(self.model, r).and_then(Rule::methods).is_none()).filter_map(|r| r.split_once('/').map(|x| x.0)).collect();
        let mut runners: Vec<&Runner> = vec![];
        for c in comps.iter().filter_map(|c| self.model.components.get(*c)) {
            for u in &c.uses {
                if let Some((_, e)) = crate::types::find_extension(self.model, c, &u.component) {
                    runners.extend(e.runner.as_ref());
                }
            }
        }
        runners.iter().find(|r| r.runs.iter().any(|g| path_matches(g, file))).copied()
    }

    /// Whether a test a runner runs cites this exact reference (`component/rule/case`).
    fn tested(&self, reference: &str) -> bool {
        self.marks.iter().any(|(f, ms)| ms.contains(reference) && self.run_files.contains(f))
    }

    /// The parts of a rule no test a runner runs cites by name. A judged rule's judge reads all
    /// of it, so its parts need no test of their own.
    pub fn untested_parts(&self, reference: &str, r: &Rule) -> Vec<String> {
        if r.judged.is_some() {
            return vec![];
        }
        parts_to_cite(r).into_iter().map(|p| format!("{reference}/{p}")).filter(|p| !self.tested(p)).collect()
    }

    /// Files that cite a unit and that some runner runs.
    pub fn tests_citing(&self, reference: &str) -> Vec<&String> {
        self.cites.iter().filter(|(f, rs)| rs.contains(reference) && self.run_files.contains(*f)).map(|(f, _)| f).collect()
    }

    /// A test file's pass for one component holds while the file, the component's code, the
    /// meaning of the component's rules the file cites and the files those rules watch stay as
    /// they were.
    pub fn test_fingerprint(&self, c: &Component, file: &str) -> String {
        let mut text = format!("test/1\n{file}\0{}\n", self.file_hash(file));
        for f in self.owned_files(c).iter() {
            text.push_str(&format!("{f}\0{}\n", self.file_hash(f)));
        }
        let mut watched_files: BTreeSet<String> = BTreeSet::new();
        for u in self.cites.get(file).into_iter().flatten().filter(|u| u.starts_with(&format!("{}/", c.id))) {
            if let Some(h) = unit_hash(self.model, u) {
                text.push_str(&format!("{u}\0{h}\n"));
            }
            if let Some(r) = find_rule(self.model, u) {
                watched_files.extend(self.watched_by(u, r).iter().cloned());
            }
        }
        for f in &watched_files {
            text.push_str(&format!("watch\0{f}\0{}\n", self.file_hash(f)));
        }
        hash(text.as_bytes())
    }

    /// An adequate judgement says the tests really check the unit: it rests on the unit's meaning,
    /// the meaning of every decision it rests on, and every test file that cites it. Change any
    /// and the judgement is open again.
    pub fn adequate_fingerprint(&self, reference: &str) -> String {
        let mut text = format!("adequate/1\n{}\n", unit_hash(self.model, reference).unwrap_or_default());
        // The judge reads the decisions the rule rests on: a change to one re-opens the judgement.
        for l in find_rule(self.model, reference).map(|r| r.rests_on.as_slice()).unwrap_or(&[]) {
            let h = crate::types::find_decision(self.model, &l.path).map(decision_hash).unwrap_or_default();
            text.push_str(&format!("rests on\0{}\0{h}\n", l.path));
        }
        for f in self.tests_citing(reference) {
            text.push_str(&format!("{f}\0{}\n", self.file_hash(f)));
        }
        hash(text.as_bytes())
    }

    /// The files a judged rule rests on: what its `evidence` paths match (each `{Dimension}`
    /// place open) and what its extension facts find.
    pub fn evidence_of(&self, reference: &str, r: &Rule) -> Vec<&String> {
        let globs: Vec<String> = r.judged.iter().flat_map(|j| j.evidence.iter().map(|e| coverage::open_slots(e))).collect();
        let mut at = self.matching_at(globs.iter().map(String::as_str));
        if let Some(found) = self.found_evidence.get(reference) {
            at.extend(self.files.iter().enumerate().filter(|(_, f)| found.contains(f)).map(|(i, _)| i));
        }
        at.into_iter().map(|i| &self.files[i]).collect()
    }

    /// The `across` combinations of a judged rule that no evidence file covers yet.
    fn missing_combinations(&self, c: &Component, r: &Rule) -> Vec<String> {
        let Some(j) = &r.judged else { return vec![] };
        if j.across.is_empty() {
            return vec![];
        }
        let dims: Vec<(String, Vec<String>)> = j
            .across
            .iter()
            .map(|a| (a.kind.rsplit('/').next().unwrap_or(&a.kind).to_string(), across_values(self.model, c, a)))
            .collect();
        let mut combos: Vec<Vec<(String, String)>> = vec![vec![]];
        for (name, values) in &dims {
            combos = combos.into_iter().flat_map(|base| values.iter().map(move |v| [base.clone(), vec![(name.clone(), v.clone())]].concat())).collect();
        }
        combos
            .into_iter()
            .filter(|combo| {
                !j.evidence.iter().any(|e| {
                    let filled = combo.iter().fold(e.clone(), |acc, (n, v)| acc.replace(&format!("{{{n}}}"), v));
                    let glob = coverage::open_slots(&filled);
                    !self.matching([glob.as_str()]).is_empty()
                })
            })
            .map(|combo| combo.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(" "))
            .collect()
    }

    pub fn judged_fingerprint(&self, reference: &str, r: &Rule) -> (String, Vec<String>) {
        let mut text = format!("judged/1\n{}\n", rule_hash(r));
        for file in self.watched_by(reference,r).iter(){
            text.push_str(&format!("{file}\0{}\n",self.file_hash(file)));
        }
        let mut evidence = vec![];
        for f in self.evidence_of(reference, r) {
            let h = self.file_hash(f);
            text.push_str(&format!("{f}\0{h}\n"));
            evidence.push(format!("blake3:{h}"));
        }
        (hash(text.as_bytes()), evidence)
    }

    /// The components whose rules a file cites.
    pub fn components_of(&self, file: &str) -> Vec<&Component> {
        let ids: BTreeSet<&str> = self.cites.get(file).into_iter().flatten().filter(|r| find_rule(self.model, r).and_then(Rule::methods).is_none()).filter_map(|r| r.split_once('/').map(|x| x.0)).collect();
        ids.into_iter().filter_map(|c| self.model.components.get(c)).collect()
    }

    /// Whether a test file has a pass at the current fingerprint for every component it cites.
    pub fn test_state(&self, file: &str) -> Result<&'static str, String> {
        let mut state = "valid";
        for c in self.components_of(file) {
            let entry: SuiteEntry = ledger::read(&ledger::test_path(&self.root, &c.id, file))?;
            if !entry.passes.contains(&self.test_fingerprint(c, file)) {
                state = if entry.passes.is_empty() { "missing" } else { "stale" };
            }
        }
        Ok(state)
    }
}

// ---------- running ----------

/// Runs a command in its own process group, writing its output to `log`, killing the group at
/// the limit. Returns whether it exited 0 and a one-line account.
fn run_command(root: &Path, argv: &[String], timeout: u64, log: &Path) -> (bool, String) {
    let Ok(out) = std::fs::OpenOptions::new().create(true).append(true).open(log) else {
        return (false, format!("cannot write {}", log.display()));
    };
    let err = out.try_clone().unwrap();
    let started = Instant::now();
    let child = Command::new(&argv[0]).args(&argv[1..]).current_dir(root).stdin(Stdio::null()).stdout(out).stderr(err).process_group(0).spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return (false, format!("cannot start `{}`: {e}", argv[0])),
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let secs = started.elapsed().as_secs();
                return (status.success(), if status.success() { format!("passed in {secs}s") } else { format!("failed ({status}) after {secs}s") });
            }
            Ok(None) if started.elapsed() > Duration::from_secs(timeout) => {
                let _ = Command::new("kill").args(["-TERM", &format!("-{}", child.id())]).status();
                std::thread::sleep(Duration::from_secs(2));
                let _ = Command::new("kill").args(["-KILL", &format!("-{}", child.id())]).status();
                let _ = child.wait();
                return (false, format!("killed at its {timeout}s limit"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return (false, e.to_string()),
        }
    }
}

/// Output of a short command, trimmed.
fn capture(root: &Path, argv: &[String]) -> Result<String, String> {
    let out = Command::new(&argv[0]).args(&argv[1..]).current_dir(root).stdin(Stdio::null()).stderr(Stdio::null()).output();
    match out {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => Err(format!("`{}` failed ({})", argv.join(" "), o.status)),
        Err(e) => Err(format!("cannot run `{}`: {e}", argv[0])),
    }
}

/// The Bazel test targets that hold a file: its label, then the tests in its package that depend on it.
fn bazel_targets(root: &Path, r: &Runner, file: &str) -> Result<Vec<String>, String> {
    let mut q = r.command.clone();
    q.extend(["query".into(), file.into()]);
    let label = capture(root, &q).map_err(|e| format!("{file}: Bazel does not know this file ({e})"))?;
    let label = label.lines().last().unwrap_or("").to_string();
    let package = label.split(':').next().unwrap_or("").to_string();
    let mut q = r.command.clone();
    q.extend(["query".into(), format!("tests(rdeps({package}/..., {label}))")]);
    let targets: Vec<String> = capture(root, &q)?.lines().filter(|l| l.starts_with("//") || l.starts_with('@')).map(str::to_string).collect();
    if targets.is_empty() {
        return Err(format!("{file}: no Bazel test target in {package} holds it"));
    }
    Ok(targets)
}

fn tail(path: &Path, n: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

pub struct VerifyOptions {
    /// Run every test file, not only the pending ones.
    pub all: bool,
}

pub struct FileRun {
    pub file: String,
    pub passed: bool,
    pub detail: String,
}

/// Runs every test file with no pass at its current fingerprint through its runner, and writes a
/// pass for each that passes.
pub fn verify(cx: &Context, opts: &VerifyOptions) -> Result<Vec<FileRun>, String> {
    let runs_dir = cx.root.join(".probata/runs");
    std::fs::create_dir_all(&runs_dir).map_err(|e| e.to_string())?;
    let ignore = cx.root.join(".probata/.gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "runs/\n");
    }
    let mut pending: Vec<(&String, &Runner)> = vec![];
    for f in cx.cites.keys() {
        if let Some(r) = cx.runner_for(f) {
            if opts.all || cx.test_state(f)? != "valid" {
                pending.push((f, r));
            }
        }
    }
    let mut out = vec![];
    // Bazel: each file's targets, each target run once.
    let mut by_target: BTreeMap<String, (Vec<&String>, &Runner)> = BTreeMap::new();
    for (f, r) in pending.iter().filter(|(_, r)| r.kind == "bazel") {
        match bazel_targets(&cx.root, r, f) {
            Ok(ts) => {
                for t in ts {
                    by_target.entry(t).or_insert_with(|| (vec![], r)).0.push(f);
                }
            }
            Err(e) => out.push(FileRun { file: f.to_string(), passed: false, detail: e }),
        }
    }
    let mut target_ok: BTreeMap<String, (bool, String)> = BTreeMap::new();
    for (t, (_, r)) in &by_target {
        let mut argv = r.command.clone();
        argv.push("test".into());
        argv.extend(r.test_args.iter().cloned());
        argv.push(t.clone());
        println!("▶ {}", argv.join(" "));
        let _ = std::io::stdout().flush();
        let log = runs_dir.join(format!("{}.log", t.trim_start_matches('/').replace(['/', ':'], "_")));
        let _ = std::fs::remove_file(&log);
        let (ok, mut detail) = run_command(&cx.root, &argv, r.timeout_secs, &log);
        if !ok {
            detail = format!("{t} {detail}; log {}\n{}", log.display(), tail(&log, 12));
        }
        target_ok.insert(t.clone(), (ok, detail));
    }
    for (f, r) in pending.iter().filter(|(_, r)| r.kind == "bazel") {
        let targets: Vec<&String> = by_target.iter().filter(|(_, (fs, _))| fs.contains(f)).map(|(t, _)| t).collect();
        if targets.is_empty() {
            continue; // reported above
        }
        let failed: Vec<&(bool, String)> = targets.iter().map(|t| &target_ok[*t]).filter(|(ok, _)| !ok).collect();
        let _ = r;
        match failed.first() {
            Some((_, d)) => out.push(FileRun { file: f.to_string(), passed: false, detail: d.clone() }),
            None => out.push(record_pass(cx, f, format!("{} passed", targets.iter().map(|t| t.as_str()).collect::<Vec<_>>().join(", ")))?),
        }
    }
    // mav: each flow, with its parameters resolved by their commands.
    for (f, r) in pending.iter().filter(|(_, r)| r.kind == "mav") {
        let mut argv = r.command.clone();
        argv.extend(["run".into(), f.to_string()]);
        let mut failed = None;
        for (name, cmd) in &r.params {
            match capture(&cx.root, cmd) {
                Ok(v) => argv.push(format!("--param={name}={v}")),
                Err(e) => failed = Some(format!("param {name}: {e}")),
            }
        }
        if let Some(e) = failed {
            out.push(FileRun { file: f.to_string(), passed: false, detail: e });
            continue;
        }
        println!("▶ {} run {f}", r.command.join(" "));
        let _ = std::io::stdout().flush();
        let log = runs_dir.join(format!("{}.log", f.replace('/', "_")));
        let _ = std::fs::remove_file(&log);
        let (ok, detail) = run_command(&cx.root, &argv, r.timeout_secs, &log);
        if ok {
            out.push(record_pass(cx, f, detail)?);
        } else {
            out.push(FileRun { file: f.to_string(), passed: false, detail: format!("{detail}; log {}\n{}", log.display(), tail(&log, 12)) });
        }
    }
    out.extend(verify_typed(cx, opts)?);
    Ok(out)
}

/// Runs the evidence of every typed rule with no pass at its current fingerprint through the
/// rule's extension (`run`), and writes a pass for each that passes.
fn verify_typed(cx: &Context, opts: &VerifyOptions) -> Result<Vec<FileRun>, String> {
    let mut out = vec![];
    for (c, reference) in units(cx.model) {
        let Some((r, schema, d)) = cx.typed_ext(&reference) else { continue };
        let evidence = cx.typed_evidence(&reference, schema);
        if evidence.is_empty() {
            continue;
        }
        let failed = |detail: String| FileRun { file: reference.clone(), passed: false, detail };
        let chk = match cx.typed_check(&reference) {
            Ok(c) => c,
            Err(e) => {
                out.push(failed(e));
                continue;
            }
        };
        let fp = cx.typed_fingerprint(c, &reference, &chk.inputs);
        let path = ledger::typed_path(&cx.root, &c.id, &r.id);
        let mut entry: SuiteEntry = ledger::read(&path)?;
        if !opts.all && entry.passes.contains(&fp) {
            continue;
        }
        let params = match extension::params(d, &cx.root) {
            Ok(p) => p,
            Err(e) => {
                out.push(failed(e));
                continue;
            }
        };
        println!("▶ {} run {reference}", d.name);
        let _ = std::io::stdout().flush();
        match extension::run(d, &cx.root, &reference, r, &evidence, &cx.files, &params) {
            Err(e) => out.push(failed(e)),
            Ok(res) => {
                if let Some(x) = res.inputs.iter().find(|i| !chk.inputs.contains(i)) {
                    out.push(failed(format!("extension `{}` says the run rests on `{x}`, which its check did not name: rejected", d.name)));
                } else if !res.passed {
                    out.push(failed(res.detail));
                } else if cx.typed_fingerprint(c, &reference, &chk.inputs) != fp {
                    // Recomputed from disk: a file edited during the run would make the pass claim code it never saw.
                    out.push(failed("its files changed while it ran; verify again".into()));
                } else {
                    ledger::add_pass(&mut entry, &fp);
                    ledger::write(&path, &entry)?;
                    out.push(FileRun { file: reference.clone(), passed: true, detail: res.detail });
                }
            }
        }
    }
    Ok(out)
}

/// What `validate` lists for a typed rule whose type an extension offers.
fn validate_typed(cx: &Context, c: &Component, reference: &str, spec: &str, out: &mut Vec<Item>) -> Result<(), String> {
    let (r, schema, d) = cx.typed_ext(reference).expect("a typed rule");
    let evidence = cx.typed_evidence(reference, schema);
    if evidence.is_empty() {
        let reads = if schema.evidence.is_empty() { String::new() } else { format!(" among {}", schema.evidence.join(", ")) };
        out.push(Item { method: None, kind: "untested", subject: reference.to_string(), state: "missing", read: vec![spec.to_string(), format!("no file{reads} cites it")] });
        return Ok(());
    }
    let chk = cx.typed_check(reference)?;
    let gaps: Vec<String> = chk.findings.iter().filter(|f| !f.covered).map(|f| format!("{}: {}", f.property, f.detail)).collect();
    if !gaps.is_empty() {
        let mut read = vec![spec.to_string()];
        read.extend(gaps.iter().cloned());
        out.push(Item { method: None, kind: "check", subject: reference.to_string(), state: "missing", read });
    }
    let entry: SuiteEntry = ledger::read(&ledger::typed_path(&cx.root, &c.id, &r.id))?;
    if !entry.passes.contains(&cx.typed_fingerprint(c, reference, &chk.inputs)) {
        let mut read = vec![format!("extension {}", d.name)];
        read.extend(evidence.iter().cloned());
        out.push(Item { method: None, kind: "test", subject: reference.to_string(), state: if entry.passes.is_empty() { "missing" } else { "stale" }, read });
    }
    // What `check` cannot decide is left to an adequate judgement, once the evidence has no gaps:
    // required by the type's policy (or the project's), else only an `unmet` one counts.
    let undecided = extension::undecided(r, &chk);
    if gaps.is_empty() && !undecided.is_empty() {
        let required = extension::adequate_required(d, schema);
        let entry: JudgedEntry = ledger::read(&ledger::adequate_path(&cx.root, &c.id, &r.id))?;
        let fp = cx.typed_adequate_fingerprint(reference, &chk.inputs);
        let state = match entry.entries.iter().find(|e| e.fingerprint == fp) {
            Some(e) if e.verdict == "met" => return Ok(()),
            Some(_) => "unmet",
            None if !required => return Ok(()),
            None if entry.entries.is_empty() => "missing",
            None => "stale",
        };
        let mut read = vec![spec.to_string(), format!("judge: {}", undecided.join(", "))];
        read.extend(chk.inputs.iter().cloned());
        out.push(Item { method: None, kind: "adequate", subject: reference.to_string(), state, read });
    }
    Ok(())
}

/// The state of a typed rule whose type an extension offers.
fn status_typed(cx: &Context, c: &Component, reference: &str) -> Result<RuleStatus, String> {
    let (r, schema, d) = cx.typed_ext(reference).expect("a typed rule");
    let mut parts: Vec<(State, String, Option<String>)> = vec![];
    if cx.typed_evidence(reference, schema).is_empty() {
        parts.push((State::NotVerified, d.name.clone(), Some(format!("no file that extension `{}` reads cites it", d.name))));
    } else {
        let chk = cx.typed_check(reference)?;
        let gaps: Vec<&str> = chk.findings.iter().filter(|f| !f.covered).map(|f| f.property.as_str()).collect();
        if !gaps.is_empty() {
            parts.push((State::NotVerified, "check".into(), Some(format!("its evidence does not cover {}", gaps.join(", ")))));
        }
        let entry: SuiteEntry = ledger::read(&ledger::typed_path(&cx.root, &c.id, &r.id))?;
        parts.push(if entry.passes.contains(&cx.typed_fingerprint(c, reference, &chk.inputs)) {
            (State::Passed, d.name.clone(), None)
        } else if entry.passes.is_empty() {
            (State::NotVerified, d.name.clone(), Some("its evidence has not passed yet: probata verify".into()))
        } else {
            (State::Stale, d.name.clone(), Some("its evidence passed before it, the rule or the code changed: probata verify".into()))
        });
        let undecided = extension::undecided(r, &chk);
        if gaps.is_empty() && !undecided.is_empty() {
            let entry: JudgedEntry = ledger::read(&ledger::adequate_path(&cx.root, &c.id, &r.id))?;
            let part = judgement_state(
                &entry,
                &cx.typed_adequate_fingerprint(reference, &chk.inputs),
                "adequate".into(),
                format!("waiting for a validator to judge that its evidence checks {}", undecided.join(", ")),
                "its evidence or its meaning changed since a validator judged it adequate",
            );
            // Optional for its type: a passing run is enough, but a judgement at the current
            // fingerprint counts (an `unmet` one fails the rule).
            if extension::adequate_required(d, schema) || matches!(part.0, State::Passed | State::Failed) {
                parts.push(part);
            }
        }
    }
    let (state, why) = parts.iter().min_by_key(|p| p.0).map(|(s, _, w)| (*s, w.clone())).unwrap();
    Ok(RuleStatus { reference: reference.to_string(), state, by: parts.into_iter().map(|p| p.1).collect(), why })
}

/// Writes a pass for a file in every component it cites, unless its files changed while it ran.
fn record_pass(cx: &Context, file: &str, detail: String) -> Result<FileRun, String> {
    // Recompute from disk: a file edited during the run would make the pass claim code it never saw.
    let fresh = context(cx.model, &cx.root)?;
    for c in cx.components_of(file) {
        let fp = cx.test_fingerprint(c, file);
        if fresh.test_fingerprint(c, file) != fp {
            return Ok(FileRun { file: file.into(), passed: false, detail: "its files changed while it ran; verify again".into() });
        }
        let path = ledger::test_path(&cx.root, &c.id, file);
        let mut entry: SuiteEntry = ledger::read(&path)?;
        ledger::add_pass(&mut entry, &fp);
        ledger::write(&path, &entry)?;
    }
    Ok(FileRun { file: file.into(), passed: true, detail })
}

// ---------- judge ----------

pub struct JudgeArgs {
    pub reference: String,
    /// adequate or judged.
    pub kind: String,
    pub verdict: String,
    pub reasoning: String,
    pub nearest_wrong: Option<String>,
}

/// Records a judgement: its fingerprint goes to the ledger, its reasoning to the local record
/// (`.probata/runs/judgements.jsonl`, never committed). Probata does not check who judged: the
/// validation skill asks for an agent that did not write the work.
pub fn judge(cx: &Context, a: &JudgeArgs) -> Result<PathBuf, String> {
    let reference = a.reference.as_str();
    let rule = find_rule(cx.model, reference);
    if rule.is_none() && find_event(cx.model, reference).is_none() {
        return Err(format!("`{reference}` is not a rule or an event: judge `component/rule` or `component/Machine/event`"));
    }
    if a.verdict != "met" && a.verdict != "unmet" {
        return Err(format!("`{}` is not a verdict: met or unmet", a.verdict));
    }
    if a.reasoning.trim().is_empty() {
        return Err("a judgement says what was read and why it holds or not: --reasoning \"…\"".into());
    }
    let (comp, unit_id) = reference.split_once('/').unwrap();
    let (path, fingerprint, evidence, read): (PathBuf, String, Vec<String>, Vec<String>) = match a.kind.as_str() {
        "composition" => {
            let parent = rule.filter(|r| r.has_children).ok_or("composition requires a parent rule")?;
            if a.nearest_wrong.as_deref().is_none_or(|s|s.trim().is_empty()) {return Err("describe a possible gap with --nearest-wrong".into())}
            let review=crate::reviews::composition(cx,&cx.model.components[comp],parent)?;
            (review.path,review.fingerprint,vec![],review.read)
        }
        "adequate" if rule.is_some_and(|r| r.methods().is_some()) => {
            if a.nearest_wrong.as_deref().is_none_or(|w| w.trim().is_empty()) {
                return Err("name the nearest wrong behaviour with --nearest-wrong".into());
            }
            let review = crate::methods::evaluate(cx, &cx.model.components[comp], rule.unwrap())?
                .review.ok_or("every automated method must pass before a joint review")?;
            (ledger::adequate_path(&cx.root, comp, unit_id), review.0, vec![], review.1)
        }
        "adequate" if cx.typed_ext(reference).is_some() => {
            let (_, schema, d) = cx.typed_ext(reference).unwrap();
            if cx.typed_evidence(reference, schema).is_empty() {
                return Err(format!("no file that extension `{}` reads cites `{reference}`: there is nothing to judge adequate", d.name));
            }
            if a.nearest_wrong.as_deref().is_none_or(|w| w.trim().is_empty()) {
                return Err("an adequate judgement names the nearest wrong behaviour the evidence would still accept: --nearest-wrong \"…\"".into());
            }
            let chk = cx.typed_check(reference)?;
            let gaps: Vec<&str> = chk.findings.iter().filter(|f| !f.covered).map(|f| f.property.as_str()).collect();
            if !gaps.is_empty() {
                return Err(format!("the evidence of `{reference}` does not cover {} yet (probata validate): its author completes it first", gaps.join(", ")));
            }
            if extension::undecided(rule.unwrap(), &chk).is_empty() {
                return Err(format!("extension `{}` decides every property of `{reference}`: there is nothing to judge adequate", d.name));
            }
            (ledger::adequate_path(&cx.root, comp, unit_id), cx.typed_adequate_fingerprint(reference, &chk.inputs), vec![], chk.inputs.clone())
        }
        "adequate" => {
            let tests = cx.tests_citing(reference);
            if tests.is_empty() {
                return Err(format!("`{reference}` has no test that a runner runs: there is nothing to judge adequate"));
            }
            if a.nearest_wrong.as_deref().is_none_or(|w| w.trim().is_empty()) {
                return Err("an adequate judgement names the nearest wrong behaviour the tests would still accept: --nearest-wrong \"…\"".into());
            }
            if let Some(r) = rule {
                let untested = cx.untested_parts(reference, r);
                if !untested.is_empty() {
                    return Err(format!("no test cites {} yet: an adequate judgement covers the whole rule", untested.join(", ")));
                }
            }
            (ledger::adequate_path(&cx.root, comp, unit_id), cx.adequate_fingerprint(reference), vec![], tests.into_iter().cloned().collect())
        }
        "judged" => {
            let not_judged = || format!("`{reference}` is not judged: judge it --kind adequate, its tests verify it");
            let rule = rule.ok_or_else(not_judged)?;
            let j = rule.judged.as_ref().ok_or_else(not_judged)?;
            let c = &cx.model.components[comp];
            let missing = cx.missing_combinations(c, rule);
            if !missing.is_empty() {
                return Err(format!("evidence_required: `{reference}` is judged across {}; no evidence file covers {}", j.across.iter().map(|a| a.kind.as_str()).collect::<Vec<_>>().join(" × "), missing.join(", ")));
            }
            let files = cx.evidence_of(reference, rule);
            let ext = |f: &str| f.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            let need: Option<&[&str]> = match j.by.as_str() {
                "capture" => Some(IMAGE),
                "video" => Some(VIDEO),
                _ => None,
            };
            if j.by != "person" && files.is_empty() {
                return Err(format!("evidence_required: `{reference}` is judged by {}, and its evidence ({}) matches no versioned file", j.by, j.evidence.join(", ")));
            }
            if let Some(kinds) = need {
                if !files.iter().any(|f| kinds.contains(&ext(f).as_str())) {
                    return Err(format!("evidence_required: a {} judgement needs a {} file among its evidence", j.by, kinds.join("/")));
                }
            }
            let (fp, ev) = cx.judged_fingerprint(reference, rule);
            (ledger::judged_path(&cx.root, comp, unit_id), fp, ev, files.into_iter().cloned().collect())
        }
        k => return Err(format!("`{k}` is not a kind of judgement: adequate, composition or judged")),
    };
    let sources=crate::reviews::sources(cx,reference,&a.kind)?;
    let mut entry: JudgedEntry = ledger::read(&path)?;
    ledger::add_judgement(&mut entry, Judgement { fingerprint: fingerprint.clone(), verdict: a.verdict.clone(), evidence });
    ledger::write(&path, &entry)?;
    let runs = cx.root.join(".probata/runs");
    std::fs::create_dir_all(&runs).map_err(|e| e.to_string())?;
    let ignore = cx.root.join(".probata/.gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "runs/\n");
    }
    let record = serde_json::json!({
        "kind": a.kind, "rule": reference, "fingerprint": fingerprint, "verdict": a.verdict,
        "sources": sources, "reasoning": a.reasoning, "nearest_wrong": a.nearest_wrong, "read": read,
        "at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    });
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(runs.join("judgements.jsonl")).map_err(|e| e.to_string())?;
    writeln!(f, "{record}").map_err(|e| e.to_string())?;
    Ok(path)
}

// ---------- status ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Failed,
    Stale,
    NotVerified,
    Manual,
    Passed,
}

#[derive(Debug, Serialize)]
pub struct RuleStatus {
    #[serde(rename = "ref")]
    pub reference: String,
    pub state: State,
    /// What verifies it: its tests, the adequate judgement, a judge.
    pub by: Vec<String>,
    pub why: Option<String>,
}

fn judgement_state(entry: &JudgedEntry, fp: &str, name: String, waiting: String, stale: &str) -> (State, String, Option<String>) {
    match entry.entries.iter().find(|e| e.fingerprint == fp) {
        Some(e) if e.verdict == "met" => (State::Passed, name, None),
        Some(_) => (State::Failed, name.clone(), Some(format!("{name}: unmet"))),
        None if entry.entries.is_empty() => (State::NotVerified, name, Some(waiting)),
        None => (State::Stale, name, Some(stale.to_string())),
    }
}

pub fn status(cx: &Context) -> Result<Vec<RuleStatus>, String> {
    status_where(cx, |_| true)
}

/// The status of the units `keep` accepts (by reference): only theirs are computed, so a typed
/// rule left out asks its extension nothing.
pub fn status_where(cx: &Context, keep: impl Fn(&str) -> bool) -> Result<Vec<RuleStatus>, String> {
    let mut out = vec![];
    let nested=cx.model.components.values().any(|c|c.rules.iter().any(|r|r.has_children));
    for (c, reference) in units(cx.model).into_iter().filter(|(_, r)| nested || keep(r)) {
        if find_rule(cx.model, &reference).is_some_and(|r| r.has_children && r.props.is_empty()) {
            out.push(RuleStatus { reference, state: State::Passed, by: vec![], why: None });
            continue;
        }
        if let Some(rule) = find_rule(cx.model, &reference).filter(|r| r.methods().is_some()) {
            out.push(crate::methods::evaluate(cx, c, rule)?.status);
            continue;
        }
        if cx.typed_ext(&reference).is_some() {
            out.push(status_typed(cx, c, &reference)?);
            continue;
        }
        let rule = find_rule(cx.model, &reference);
        let unit_id = &reference[c.id.len() + 1..];
        let mut parts: Vec<(State, String, Option<String>)> = vec![];
        let citing: Vec<&String> = cx.cites.iter().filter(|(_, us)| us.contains(&reference)).map(|(f, _)| f).collect();
        let run: Vec<&&String> = citing.iter().filter(|f| cx.run_files.contains(**f)).collect();
        for f in &run {
            let entry: SuiteEntry = ledger::read(&ledger::test_path(&cx.root, &c.id, f))?;
            let fp = cx.test_fingerprint(c, f);
            let name = f.rsplit('/').next().unwrap_or(f).to_string();
            parts.push(if entry.passes.contains(&fp) {
                (State::Passed, name, None)
            } else if entry.passes.is_empty() {
                (State::NotVerified, name, Some(format!("{f} has not passed yet: probata verify")))
            } else {
                (State::Stale, name, Some(format!("{f} passed before it, the code, the rule or a file it watches changed: probata verify")))
            });
        }
        let untested = rule.map(|r| cx.untested_parts(&reference, r)).unwrap_or_default();
        if !untested.is_empty() {
            let names: Vec<&str> = untested.iter().map(|p| p.rsplit('/').next().unwrap_or(p)).collect();
            parts.push((State::NotVerified, "parts".into(), Some(format!("no test cites {}", names.join(", ")))));
        }
        if !run.is_empty() {
            let entry: JudgedEntry = ledger::read(&ledger::adequate_path(&cx.root, &c.id, unit_id))?;
            parts.push(judgement_state(
                &entry,
                &cx.adequate_fingerprint(&reference),
                "adequate".into(),
                "waiting for a validator to judge that its tests really check it".into(),
                "its tests, its meaning or a decision it rests on changed since a validator judged them adequate",
            ));
        }
        let judged = rule.and_then(|r| r.judged.as_ref());
        let loose: Vec<&&String> = citing.iter().filter(|f| !cx.run_files.contains(**f)).collect();
        if let (true, None, Some(f)) = (parts.is_empty(), judged, loose.first()) {
            parts.push((State::NotVerified, "no runner".into(), Some(format!("{f} cites it, but no extension this component uses runs it"))));
        }
        if let (Some(r), Some(j)) = (rule, judged) {
            let entry: JudgedEntry = ledger::read(&ledger::judged_path(&cx.root, &c.id, &r.id))?;
            parts.push(judgement_state(
                &entry,
                &cx.judged_fingerprint(&reference, r).0,
                format!("judged by {}", j.by),
                format!("waiting for a validator to judge it ({})", j.by),
                "judged before the rule or its evidence changed",
            ));
        }
        let (state, why) = match parts.iter().min_by_key(|p| p.0) {
            Some((s, _, w)) => (*s, w.clone()),
            None if rule.is_some() => (State::NotVerified, Some("no test cites it and it is not judged".into())),
            None => (State::NotVerified, Some("no test cites this event".into())),
        };
        out.push(RuleStatus { reference, state, by: parts.into_iter().map(|p| p.1).collect(), why });
    }
    crate::reviews::aggregate(cx,&mut out)?;
    if nested {out.retain(|row| keep(&row.reference));}
    Ok(out)
}

pub fn print_status(rows: &[RuleStatus]) {
    let w = rows.iter().map(|r| r.reference.len()).max().unwrap_or(0);
    let mut sorted: Vec<&RuleStatus> = rows.iter().collect();
    sorted.sort_by(|a, b| (a.state, &a.reference).cmp(&(b.state, &b.reference)));
    for r in sorted {
        let (mark, label) = match r.state {
            State::Manual => ("!", "manual"),
            State::Passed => ("✓", "passed"),
            State::Failed => ("✗", "failed"),
            State::Stale => ("⟳", "stale"),
            State::NotVerified => ("·", "not verified"),
        };
        let by = if r.by.is_empty() { String::new() } else { format!(" ({})", r.by.join(", ")) };
        let why = r.why.as_deref().map(|w| format!(" — {w}")).unwrap_or_default();
        println!("{mark} {:w$}  {label}{by}{why}", r.reference);
    }
    let n = |s: State| rows.iter().filter(|r| r.state == s).count();
    if n(State::Manual) > 0 {
        println!("{} manual checks", n(State::Manual));
    }
    println!(
        "\n{} rules and events: {} passed, {} failed, {} stale, {} not verified",
        rows.len(),
        n(State::Passed),
        n(State::Failed),
        n(State::Stale),
        n(State::NotVerified)
    );
}

// ---------- validate ----------

/// One thing a validation round has to do.
#[derive(Debug, Serialize)]
pub struct Item {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// test, adequate or judged.
    pub kind: &'static str,
    /// A test file, or a rule.
    pub subject: String,
    /// missing, stale or unmet.
    pub state: &'static str,
    /// For a test, its runner; for a judgement, the spec and the files to read.
    pub read: Vec<String>,
}

/// Every item that is not valid at the current fingerprints. Never runs anything.
///
/// - `untested`: a unit, or a part of a rule, that no test a runner runs cites (and no judge
///   reads). Its author writes the test; nothing else can verify it.
/// - `test`: a test file with no pass at its current fingerprint: `probata verify`.
/// - `adequate`, `judged`: a judgement to make: `probata judge`.
pub fn validate(cx: &Context) -> Result<Vec<Item>, String> {
    let mut out = vec![];
    for f in cx.cites.keys() {
        if let Some(r) = cx.runner_for(f) {
            let state = cx.test_state(f)?;
            if state != "valid" {
                out.push(Item { method: None, kind: "test", subject: f.clone(), state, read: vec![format!("runner {}", r.kind)] });
            }
        }
    }
    for (c, reference) in units(cx.model) {
        let rule = find_rule(cx.model, &reference);
        let unit_id = &reference[c.id.len() + 1..];
        let loc = match rule {
            Some(r) => r.loc.clone(),
            None => c.machines.iter().find(|m| reference.starts_with(&format!("{}/{}/", c.id, m.id))).map(|m| m.loc.clone()).unwrap(),
        };
        let spec = format!("{}:{}", loc.file, loc.line);
        if let Some(parent) = rule.filter(|r| r.has_children) {
            let review = crate::reviews::composition(cx,c,parent)?;
            if review.state != "met" {
                out.push(Item { method: None, kind: "composition", subject: reference.clone(), state: review.state, read: review.read });
            }
            if parent.props.is_empty() { continue; }
        }
        if let Some(rule) = rule.filter(|r| r.methods().is_some()) {
            out.extend(crate::methods::evaluate(cx, c, rule)?.items);
            continue;
        }
        if cx.typed_ext(&reference).is_some() {
            validate_typed(cx, c, &reference, &spec, &mut out)?;
            continue;
        }
        let tests: Vec<String> = cx.tests_citing(&reference).into_iter().cloned().collect();
        let judged = rule.is_some_and(|r| r.judged.is_some());
        if tests.is_empty() && !judged {
            out.push(Item { method: None, kind: "untested", subject: reference.clone(), state: "missing", read: vec![spec.clone()] });
            continue;
        }
        let untested = rule.map(|r| cx.untested_parts(&reference, r)).unwrap_or_default();
        for p in &untested {
            out.push(Item { method: None, kind: "untested", subject: p.clone(), state: "missing", read: vec![spec.clone()] });
        }
        let mut check = |kind: &'static str, path: PathBuf, fp: String, files: Vec<String>| -> Result<(), String> {
            let entry: JudgedEntry = ledger::read(&path)?;
            let state = match entry.entries.iter().find(|e| e.fingerprint == fp) {
                Some(e) if e.verdict == "met" => return Ok(()),
                Some(_) => "unmet",
                None if entry.entries.is_empty() => "missing",
                None => "stale",
            };
            let mut read = vec![spec.clone()];
            read.extend(files);
            out.push(Item { method: None, kind, subject: reference.clone(), state, read });
            Ok(())
        };
        // A rule with an untested part is not ready to be judged adequate: the author goes first.
        if !tests.is_empty() && untested.is_empty() {
            check("adequate", ledger::adequate_path(&cx.root, &c.id, unit_id), cx.adequate_fingerprint(&reference), tests)?;
        }
        if let Some(r) = rule.filter(|r| r.judged.is_some()) {
            let files = cx.evidence_of(&reference, r).into_iter().cloned().collect();
            check("judged", ledger::judged_path(&cx.root, &c.id, &r.id), cx.judged_fingerprint(&reference, r).0, files)?;
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A git repository (files staged, nothing committed) holding `files`, in a fresh folder.
    pub(crate) fn repo(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in files {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        stage(&root, &["init", "-q"]);
        stage(&root, &["add", "-A"]);
        root
    }

    pub(crate) fn stage(root: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(root).args(args).output().unwrap().status.success();
        assert!(ok, "git {args:?}");
    }

    const TESTING: &str = "component testing;\n\nextension unit {\n  runner bazel;\n  runs \"tests/**\";\n}\n";

    const SHOP: &str = "component shop;\n\ndepends on testing;\nuses testing/unit;\n\nowns src/;\n\ndecision hold-payments {\n  status accepted;\n  says \"Hold the payment until the buyer confirms.\";\n  because \"trust\";\n}\n\nrule hold {\n  rests on hold-payments;\n  does \"hold the payment until the buyer confirms\";\n  case late {\n    when \"the item is late\";\n  }\n}\n\nrule refund {\n  does \"refund within 48 hours\";\n  watches \"app/routes.rs\";\n}\n";

    fn load(root: &Path) -> Model {
        let srcs = [
            ("testing.probata".to_string(), TESTING.to_string()),
            ("shop.probata".to_string(), std::fs::read_to_string(root.join("shop.probata")).unwrap()),
        ];
        let (m, diags) = crate::analyze(&srcs);
        assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
        m
    }

    fn items(cx: &Context) -> Vec<String> {
        validate(cx).unwrap().iter().map(|i| format!("{} {} {}", i.kind, i.state, i.subject)).collect()
    }

    fn adequate(reference: &str, verdict: &str) -> JudgeArgs {
        JudgeArgs { reference: reference.into(), kind: "adequate".into(), verdict: verdict.into(), reasoning: "r".into(), nearest_wrong: Some("w".into()) }
    }

    #[test]
    fn a_decision_a_rule_rests_on_is_part_of_its_adequate_judgement() {
        let root = repo("decisions", &[("shop.probata", SHOP), ("src/pay.rs", "fn pay() {}\n"), ("app/routes.rs", "routes\n"), ("tests/hold_test.rs", concat!("// ", "spec: shop/hold/late\n"))]);
        let model = load(&root);
        let cx = context(&model, &root).unwrap();
        let (judged_at, test) = (cx.adequate_fingerprint("shop/hold"), cx.test_fingerprint(&model.components["shop"], "tests/hold_test.rs"));
        // The decision changes: the judge who read it must read it again; the test need not run.
        std::fs::write(root.join("shop.probata"), SHOP.replace("because \"trust\";", "because \"buyers pay strangers\";")).unwrap();
        let model = load(&root);
        let cx = context(&model, &root).unwrap();
        assert_ne!(cx.adequate_fingerprint("shop/hold"), judged_at);
        assert_eq!(cx.test_fingerprint(&model.components["shop"], "tests/hold_test.rs"), test);
        // Judged adequate, then the decision changes again: only that judgement is open.
        assert!(record_pass(&cx, "tests/hold_test.rs", String::new()).unwrap().passed);
        judge(&cx, &adequate("shop/hold", "met")).unwrap();
        assert_eq!(items(&cx), ["untested missing shop/refund"]);
        std::fs::write(root.join("shop.probata"), SHOP.replace("status accepted;", "status proposed;")).unwrap();
        let model = load(&root);
        let cx = context(&model, &root).unwrap();
        assert_eq!(items(&cx), ["adequate stale shop/hold", "untested missing shop/refund"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_watched_file_reopens_the_tests_that_cite_the_rule() {
        let root = repo(
            "watches",
            &[
                ("shop.probata", SHOP),
                ("src/pay.rs", "fn pay() {}\n"),
                ("app/routes.rs", "routes\n"),
                ("tests/refund_test.rs", concat!("// ", "spec: shop/refund\n")),
                ("tests/hold_test.rs", concat!("// ", "spec: shop/hold/late\n")),
            ],
        );
        let model = load(&root);
        let cx = context(&model, &root).unwrap();
        let shop = &model.components["shop"];
        let (refund, hold) = (cx.test_fingerprint(shop, "tests/refund_test.rs"), cx.test_fingerprint(shop, "tests/hold_test.rs"));
        std::fs::write(root.join("app/routes.rs"), "routes, one more\n").unwrap();
        assert_ne!(cx.test_fingerprint(shop, "tests/refund_test.rs"), refund, "the watched file changed");
        assert_eq!(cx.test_fingerprint(shop, "tests/hold_test.rs"), hold, "`hold` watches nothing");
        // A watch is not ownership: the deletion test still finds no owner for the file.
        let rep = coverage::report(&model, &root).unwrap();
        let row = rep.files.iter().find(|f| f.file == "app/routes.rs").unwrap();
        assert_eq!(row.component, None);
        assert!(rep.problems.is_empty(), "{:?}", rep.problems.iter().map(|p| &p.message).collect::<Vec<_>>());
        // A watch that matches nothing is C010, at its line.
        std::fs::write(root.join("shop.probata"), SHOP.replace("app/routes.rs", "app/gone.rs")).unwrap();
        let model = load(&root);
        let rep = coverage::report(&model, &root).unwrap();
        let got: Vec<(&str, u32, &str)> = rep.problems.iter().map(|p| (p.code, p.line, p.message.as_str())).collect();
        assert_eq!(got, [("C010", 24, "`watches app/gone.rs` in `shop/refund` matches no versioned file")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rules_without_watches_or_decisions_keep_their_meaning_hash() {
        // `watches` and `rests on` are left out of the meaning when empty, so ledgers written
        // before they existed stay valid.
        let (m, _) = crate::analyze(&[("x.probata".into(), "component x;\n\nrule r {\n  does \"r\";\n}\n".into())]);
        let v = serde_json::to_value(&m.components["x"].rules[0]).unwrap();
        assert!(v.get("rests_on").is_none() && v.get("watches").is_none(), "{v}");
        assert!(v.get("title").is_none() && v.get("type").is_none() && v.get("props").is_none(), "{v}");
    }

    /// The deeplink example in a fresh repository, its extensions called by absolute path.
    pub(crate) fn deeplink_repo(name: &str) -> PathBuf {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let rel = p.strip_prefix(base).unwrap().display().to_string();
                if rel == "specs/extensions" || rel.starts_with(".probata") {
                    continue;
                }
                if p.is_dir() {
                    walk(&p, base, out);
                } else {
                    out.push((rel, std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        let example = Path::new("examples/deeplink");
        let mut files = vec![];
        walk(example, example, &mut files);
        let ext = std::fs::canonicalize("extensions").unwrap();
        for name in ["e2e", "unit"] {
            files.push((format!("specs/extensions/{name}"), format!("#!/bin/sh\nexec python3 {}/{name}/probata-{name} \"$@\"\n", ext.display())));
        }
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let root = repo(name, &refs);
        for (f, _) in files.iter().filter(|(f, _)| f.starts_with("tools/") || f.starts_with("specs/extensions/")) {
            std::fs::set_permissions(root.join(f), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        root
    }

    fn deeplink_model(root: &Path) -> Model {
        let srcs = [("specs/chatbot-deeplink.probata".to_string(), std::fs::read_to_string(root.join("specs/chatbot-deeplink.probata")).unwrap())];
        let (m, diags) = crate::analyze_at(&srcs, root);
        assert!(diags.is_empty(), "{diags:?}");
        m
    }

    const SUITE: &str = "component suite;\n\nextension unit {\n  runner bazel;\n  runs \"tests/**\";\n}\n";

    const MONO_SHOP: &str = "component shop;\n\ndepends on suite;\nuses suite/unit;\n\nowns src/shop/;\nowns not src/shop/gen/;\n\ndecision hold-payments {\n  status accepted;\n  says \"Hold the payment until the buyer confirms.\";\n  because \"trust\";\n}\n\nrule hold {\n  rests on hold-payments;\n  does \"hold the payment until the buyer confirms\";\n  case late {\n    when \"the item is late\";\n  }\n}\n\nrule refund {\n  does \"refund within 48 hours\";\n  watches \"app/routes.rs\";\n}\n\nrule looks {\n  says \"The receipt looks right.\";\n  judged by capture;\n  criteria { \"it looks right\"; }\n  evidence \"shots/shop-*.png\";\n}\n";

    const MONO_PAY: &str = "component pay;\n\ndepends on suite;\nuses suite/unit;\n\nowns src/pay/;\n\nrule charge {\n  does \"charge the card once\";\n  watches \"src/shop/a000.rs\";\n}\n";

    /// The deeplink example (typed rules, extensions) inside a larger repository: two more
    /// components with hundreds of files, tests that cite across components, a mark with no space,
    /// one in a symlink, one in a binary file, one in production code, one naming nothing, a
    /// judged rule with evidence and a rule watching another component's file.
    pub(crate) fn monorepo(name: &str) -> PathBuf {
        let root = deeplink_repo(name);
        let mut files: Vec<(String, String)> = vec![
            ("specs/suite.probata".into(), SUITE.into()),
            ("specs/shop.probata".into(), MONO_SHOP.into()),
            ("specs/pay.probata".into(), MONO_PAY.into()),
            ("src/shop/gen/api.rs".into(), "// generated\n".into()),
            ("src/pay/cites.rs".into(), concat!("// ", "spec: shop/hold\nfn cites() {}\n").into()),
            ("app/routes.rs".into(), "routes\n".into()),
            ("tests/hold_test.rs".into(), concat!("// ", "spec: shop/hold/late\n").into()),
            ("tests/refund_test.rs".into(), concat!("# ", "spec: shop/refund\n// ", "spec: pay/charge\n").into()),
            ("tests/tight_test.rs".into(), concat!("//", "spec:pay/charge\n").into()),
            ("tests/unknown_test.rs".into(), concat!("// ", "spec: nobody/rule\n").into()),
            ("data.bin".into(), concat!("// ", "spec: shop/hold\n\0").into()),
            ("shots/shop-light.png".into(), "png\n".into()),
            ("docs/notes.txt".into(), "notes\n".into()),
        ];
        files.extend((0..150).map(|i| (format!("src/shop/a{i:03}.rs"), format!("fn a{i}() {{}}\n"))));
        files.extend((0..150).map(|i| (format!("src/pay/b{i:03}.rs"), format!("fn b{i}() {{}}\n"))));
        for (f, text) in &files {
            std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            std::fs::write(root.join(f), text).unwrap();
        }
        std::os::unix::fs::symlink("hold_test.rs", root.join("tests/link_test.rs")).unwrap();
        stage(&root, &["add", "-A"]);
        root
    }

    pub(crate) fn monorepo_model(root: &Path) -> crate::Workspace {
        let ws = crate::load(&[root.join("specs")], root);
        assert!(ws.diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{:?}", ws.diags);
        ws
    }

    /// What `context` reads through the marks cache is what reading every file finds.
    fn same_as_reading_every_file(model: &Model, root: &Path) -> BTreeMap<String, BTreeSet<String>> {
        let (a, b) = (context(model, root).unwrap(), context_from_report(model, root).unwrap());
        assert_eq!(a.files, b.files);
        assert_eq!(a.cites, b.cites);
        assert_eq!(a.marks, b.marks);
        assert_eq!(a.found_evidence, b.found_evidence);
        assert_eq!(a.run_files, b.run_files);
        a.marks
    }

    #[test]
    fn the_marks_cache_finds_what_reading_every_file_finds() {
        let root = monorepo("marks-cache");
        let ws = monorepo_model(&root);
        // Cold: hundreds of new blobs, one `git grep` says which to read.
        let marks = same_as_reading_every_file(&ws.model, &root);
        assert!(root.join(".git/probata/marks-3").is_file());
        assert_eq!(marks["tests/link_test.rs"], BTreeSet::from(["shop/hold/late".to_string()]), "a symlink is read");
        assert_eq!(marks["tests/tight_test.rs"], BTreeSet::from(["pay/charge".to_string()]));
        assert!(!marks.contains_key("data.bin") && !marks.contains_key("tests/unknown_test.rs"));
        // Warm: every blob is known.
        same_as_reading_every_file(&ws.model, &root);
        // Edits not staged are read from disk: a mark added, a mark removed, a file deleted.
        std::fs::write(root.join("src/pay/b001.rs"), concat!("// ", "spec: pay/charge\n")).unwrap();
        std::fs::write(root.join("tests/hold_test.rs"), "fn none() {}\n").unwrap();
        std::fs::remove_file(root.join("src/pay/cites.rs")).unwrap();
        let marks = same_as_reading_every_file(&ws.model, &root);
        assert!(marks.contains_key("src/pay/b001.rs") && !marks.contains_key("tests/hold_test.rs") && !marks.contains_key("src/pay/cites.rs"));
        // A staged file the cache has never seen: a few new blobs are read one by one.
        std::fs::write(root.join("tests/new_test.rs"), concat!("// ", "spec: shop/refund\n")).unwrap();
        stage(&root, &["add", "-A"]);
        assert!(same_as_reading_every_file(&ws.model, &root).contains_key("tests/new_test.rs"));
        // A cache that is not one is read as nothing known.
        std::fs::write(root.join(".git/probata/marks-3"), "garbage\n\0\t:\n").unwrap();
        same_as_reading_every_file(&ws.model, &root);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn typed_rules_are_checked_run_and_judged_through_their_extensions() {
        let root = deeplink_repo("deeplink-typed");
        let model = deeplink_model(&root);
        let cx = context(&model, &root).unwrap();
        let (unit1, unit2, e2e1, e2e2) = (
            "chatbot-deeplink/opens-the-chatbot-with-source-sourceinfo-and-message",
            "chatbot-deeplink/ignores-unknown-keys",
            "chatbot-deeplink/a-logged-out-user-logs-in-before-the-chatbot-opens",
            "chatbot-deeplink/opens-on-top-of-the-current-screen",
        );
        let pending = |cx: &Context| items(cx);
        // Nothing about a unit rule's text is checked: its proof is its cited test passing.
        assert_eq!(
            pending(&cx),
            [
                format!("test missing {unit1}"),
                format!("test missing {unit2}"),
                format!("test missing {e2e1}"),
                format!("check missing {e2e2}"),
                format!("test missing {e2e2}"),
            ]
        );
        let gaps: Vec<String> = validate(&cx).unwrap().into_iter().filter(|i| i.kind == "check").map(|i| i.read[1].clone()).collect();
        assert!(gaps.len() == 1 && gaps[0].starts_with("back to: nothing closes what opened"), "{gaps:?}");
        // Run every rule's evidence through its extension: each pass goes to the ledger.
        let runs = verify(&cx, &VerifyOptions { all: false }).unwrap();
        assert_eq!(runs.iter().filter(|r| r.passed).count(), 4, "{:?}", runs.iter().map(|r| &r.detail).collect::<Vec<_>>());
        let cx = context(&model, &root).unwrap();
        // `unit` leaves every property undecided, but its adequate policy is optional: a pass is enough.
        assert_eq!(pending(&cx), [format!("check missing {e2e2}")]);
        let state = |cx: &Context, r: &str| status(cx).unwrap().into_iter().find(|s| s.reference == r).unwrap().state;
        assert_eq!((state(&cx, unit1), state(&cx, unit2)), (State::Passed, State::Passed));
        // A judgement may still be recorded, and counts: `unmet` fails the rule.
        judge(&cx, &adequate(unit2, "unmet")).unwrap();
        assert_eq!(pending(&cx), [format!("adequate unmet {unit2}"), format!("check missing {e2e2}")]);
        assert_eq!(state(&cx, unit2), State::Failed);
        // No adequate judgement where check decides every property, nor while a gap is open.
        let e = judge(&cx, &adequate(e2e1, "met")).unwrap_err();
        assert!(e.contains("decides every property"), "{e}");
        let e = judge(&cx, &adequate(e2e2, "met")).unwrap_err();
        assert!(e.contains("does not cover back to"), "{e}");
        // The author completes the flow: the gap closes, and its run is stale (its input changed).
        let flow = root.join("flows/chatbot_on_top.yaml");
        let text = std::fs::read_to_string(&flow).unwrap() + "  - tap: { id: \"close\" }\n  - wait: { text: \"Account\" }\n";
        std::fs::write(&flow, text).unwrap();
        let cx = context(&model, &root).unwrap();
        assert_eq!(pending(&cx), [format!("adequate unmet {unit2}"), format!("test stale {e2e2}")]);
        // A unit rule's examples are part of its meaning: reword one and that rule's test reopens, and no other's.
        let spec = root.join("specs/chatbot-deeplink.probata");
        let text = std::fs::read_to_string(&spec).unwrap().replace("change nothing", "are ignored");
        std::fs::write(&spec, text).unwrap();
        let model = deeplink_model(&root);
        let cx = context(&model, &root).unwrap();
        let now = pending(&cx);
        assert!(now.contains(&format!("test stale {unit2}")) && !now.iter().any(|p| p.ends_with(unit1) && p.starts_with("test")), "{now:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_project_may_require_the_adequate_judgement_a_type_leaves_optional() {
        let root = deeplink_repo("deeplink-required");
        let spec = root.join("specs/chatbot-deeplink.probata");
        let text = std::fs::read_to_string(&spec).unwrap().replacen("  test: [\"--config=testing\"]\n", "  test: [\"--config=testing\"]\n  adequate: required\n", 1);
        std::fs::write(&spec, text).unwrap();
        let model = deeplink_model(&root);
        // Probata reads the setting: the extension never sees it (it refuses settings it does not know).
        verify(&context(&model, &root).unwrap(), &VerifyOptions { all: false }).unwrap();
        let cx = context(&model, &root).unwrap();
        let (unit1, unit2) = ("chatbot-deeplink/opens-the-chatbot-with-source-sourceinfo-and-message", "chatbot-deeplink/ignores-unknown-keys");
        assert_eq!(items(&cx), [format!("adequate missing {unit1}"), format!("adequate missing {unit2}"), "check missing chatbot-deeplink/opens-on-top-of-the-current-screen".to_string()]);
        let item = validate(&cx).unwrap().into_iter().find(|i| i.kind == "adequate").unwrap();
        assert_eq!(item.read[1], "judge: when, then, examples");
        judge(&cx, &adequate(unit2, "met")).unwrap();
        let s = status(&cx).unwrap().into_iter().find(|s| s.reference == unit1).unwrap();
        assert_eq!(s.state, State::NotVerified);
        assert_eq!(items(&cx)[..1], [format!("adequate missing {unit1}")]);
        // Any other value is P117: the setting can only add the requirement.
        let text = std::fs::read_to_string(&spec).unwrap().replace("adequate: required", "adequate: optional");
        let (_, diags) = crate::analyze_at(&[("specs/chatbot-deeplink.probata".to_string(), text)], &root);
        assert_eq!(diags.iter().map(|d| d.code).collect::<Vec<_>>(), ["P117"], "{diags:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_run_that_rests_on_what_check_did_not_name_is_rejected() {
        let root = deeplink_repo("deeplink-overclaim");
        // An e2e extension whose run claims an input its check never named.
        let ext = std::fs::canonicalize("extensions/e2e/probata-e2e").unwrap();
        let wrapper = format!(
            "#!/bin/sh\nreq=$(cat)\ncase \"$req\" in\n  *'\"request\":\"run\"'*) echo '{{\"protocol\":\"probata.extension/1\",\"rule\":\"chatbot-deeplink/a-logged-out-user-logs-in-before-the-chatbot-opens\",\"passed\":true,\"inputs\":[\"tools/fake-mav\"]}}' ;;\n  *) printf '%s' \"$req\" | python3 {} ;;\nesac\n",
            ext.display()
        );
        std::fs::write(root.join("specs/extensions/e2e"), wrapper).unwrap();
        let model = deeplink_model(&root);
        let cx = context(&model, &root).unwrap();
        let runs = verify(&cx, &VerifyOptions { all: false }).unwrap();
        let r = runs.iter().find(|r| r.file.ends_with("a-logged-out-user-logs-in-before-the-chatbot-opens")).unwrap();
        assert!(!r.passed && r.detail.contains("which its check did not name: rejected"), "{}", r.detail);
        let _ = std::fs::remove_dir_all(&root);
    }
}
