//! Verification, without declaring what to run:
//!
//! - What a test proves is a **unit**: a rule, or an event of a state machine. A rule lists the
//!   methods that prove it (`verify: [unit]`), and a machine lists those of its events.
//! - A test cites the unit and the method it proves (`spec: component/rule [unit]`). The runner of
//!   that method knows how to run it and read whether it passed. `probata validate` runs the pending
//!   checks and writes a pass per check at its fingerprint. Nobody types "pass".
//! - Passing checks prove a unit only if they really check it: an **adequate** judgement.
//! - A parent rule is proven by its children only if they cover it: a **composition** judgement.
//!
//! `probata validate` lists every item that is not valid; a validator (an agent that did not write
//! the work, per the validation skill) runs `validate` and records judgements with `probata judge`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use crate::coverage::{self, path_matches};
use crate::ledger::{self, Judgement};
use crate::model::{Component, Machine, Model, Rule};
use crate::tree::{Git, Tree};

fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..32].to_string()
}

/// Fingerprint of a rule's meaning: its model without locations, and without its id, title and
/// parent, so a rename keeps what was proven.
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
        for name in ["id", "title", "parent"] {
            m.remove(name);
        }
    }
    hash(crate::canonical::json(&v).as_bytes())
}

/// Fingerprint of a decision's meaning: its status, texts and links, without locations.
pub fn decision_hash(d: &crate::model::Decision) -> String {
    let v = serde_json::json!({ "status": d.status, "title": d.title, "body": d.body, "supersedes": d.supersedes.as_ref().map(|l| &l.path), "superseded_by": d.superseded_by });
    hash(crate::canonical::json(&v).as_bytes())
}

/// Fingerprint of an event's meaning: its transitions and the methods that prove it.
pub fn event_hash(m: &Machine, event: &str) -> String {
    let meaning: Vec<_> = m.transitions.iter().filter(|t| t.event == event).map(|t| (&t.from, &t.to, &t.guard)).collect();
    hash(crate::canonical::json(&serde_json::json!([meaning, m.verify])).as_bytes())
}

/// A file's text as it is hashed, with the references of its marks left out; `None` when it is
/// not readable text.
pub fn hashed_text(project: &Tree, f: &str) -> Option<String> {
    String::from_utf8(without_mark_references(project.read(f).ok()??)).ok()
}

/// What `file_hash` gives a file git tracks whose content cannot be read.
pub(crate) const MISSING: &str = "missing";

fn file_hash(project: &Tree, f: &str) -> String {
    match project.read(f) {
        Ok(Some(bytes)) => hash(&without_mark_references(bytes)),
        _ => MISSING.into(),
    }
}

/// A file's bytes with the reference of each `spec:` and `implements:` mark left out: which rule
/// a file marks is a link, not its content, so renaming a rule keeps the fingerprints of the
/// files that mark it.
fn without_mark_references(bytes: Vec<u8>) -> Vec<u8> {
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    if !has(b"spec:") && !has(b"implements:") {
        return bytes;
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => return e.into_bytes(),
    };
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut spans: Vec<(usize, usize)> = coverage::mark_spans(line);
        spans.extend(crate::impact::mark_spans(line));
        if spans.is_empty() {
            out.push_str(line);
            continue;
        }
        spans.sort();
        let mut at = 0;
        for (start, end) in spans {
            if start >= at {
                out.push_str(&line[at..start]);
                at = end;
            }
        }
        out.push_str(&line[at..]);
    }
    out.into_bytes()
}

fn owned(c: &Component, f: &str) -> bool {
    c.owns.iter().any(|p| path_matches(&p.path, f)) && !c.owns_not.iter().any(|p| path_matches(&p.path, f))
}

pub fn find_rule<'a>(model: &'a Model, reference: &str) -> Option<&'a Rule> {
    let (c, r) = reference.split_once('/')?;
    model.components.get(c)?.rules.iter().find(|x| x.id == r)
}

/// The machine and event a reference `component/Machine/event` names.
pub fn find_event<'a>(model: &'a Model, reference: &str) -> Option<(&'a Component, &'a Machine, &'a str)> {
    let [c, m, e] = reference.split('/').collect::<Vec<_>>()[..] else { return None };
    let comp = model.components.get(c)?;
    let machine = comp.machines.iter().find(|x| x.id == m)?;
    let event = machine.transitions.iter().find(|t| t.event == e)?;
    Some((comp, machine, event.event.as_str()))
}

/// The methods that prove a unit: a rule's `verify`, or its machine's for an event.
fn unit_methods<'a>(model: &'a Model, reference: &str) -> Option<Vec<&'a str>> {
    if let Some(r) = find_rule(model, reference) {
        return r.methods().map(|m| m.collect());
    }
    find_event(model, reference).map(|(_, m, _)| m.verify.iter().map(String::as_str).collect())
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

/// Everything the commands need, computed once from the model and the files git tracks.
pub struct Context<'a> {
    pub model: &'a Model,
    pub root: PathBuf,
    /// Where the files and the ledger are read from.
    pub tree: Arc<Tree>,
    pub files: Vec<String>,
    /// File → the units (`component/rule`, `component/Machine/event`) it cites.
    pub cites: BTreeMap<String, BTreeSet<String>>,
    /// File → exactly what it cites.
    pub marks: BTreeMap<String, BTreeSet<String>>,
    /// Unit → the production files that declare they implement it.
    pub implementations: crate::impact::Index,
    pub assigned: BTreeSet<String>,
    /// Unit → method → locations of explicit test links.
    pub method_links: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// File hashes, kept once `memoize_hashes` is called: for commands that change nothing on disk.
    hashes: RefCell<Option<HashMap<String, String>>>,
    /// Component → the versioned files it owns, found once.
    owned: RefCell<HashMap<String, Rc<Vec<String>>>>,
    foreign: RefCell<HashMap<String, Rc<std::collections::HashSet<String>>>>,
    /// The folder where the extensions of this verification pass share their results.
    pub pass: RefCell<Option<PathBuf>>,
    /// Whether `files` is sorted, as git lists it: then a pattern is looked up by bisection.
    sorted: bool,
}

/// The versioned files and their marks (`coverage::versioned_marks`: only the files the marks
/// cache does not answer for are read).
pub fn context<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let tree = Arc::new(Tree::Git(Git::working(root)?));
    let (files, marks) = coverage::tree_marks(&tree);
    crate::timing::mark("versioned files and marks");
    context_from(model, root, tree, files, &marks)
}

/// The context of the versioned `files` of `project` and the `marks` found in them.
pub(crate) fn context_from<'a>(model: &'a Model, root: &Path, project: Arc<Tree>, files: Vec<String>, marks: &[coverage::Mark]) -> Result<Context<'a>, String> {
    let mut cx = Context::new(model, root, files);
    cx.tree = project;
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
    Ok(cx)
}

/// The context as `coverage::report` builds it, reading every versioned file: what `context` is
/// compared with.
#[cfg(test)]
pub fn context_from_report<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let mut cx = Context::new(model, root, coverage::git_files(root)?);
    coverage::report(model, root)?.marks.iter().for_each(|m| cx.add_mark(m));
    Ok(cx)
}

impl<'a> Context<'a> {
    fn new(model: &'a Model, root: &Path, files: Vec<String>) -> Self {
        Context {
            model,
            root: root.to_path_buf(),
            tree: Arc::new(Tree::Folder(root.to_path_buf())),
            cites: BTreeMap::new(),
            marks: BTreeMap::new(),
            implementations: Default::default(),
            assigned: BTreeSet::new(),
            method_links: BTreeMap::new(),
            hashes: RefCell::new(None),
            owned: RefCell::new(HashMap::new()),
            foreign: RefCell::new(HashMap::new()),
            pass: RefCell::new(None),
            sorted: files.is_sorted(),
            files,
        }
    }

    /// Those of `files` git does not track.
    pub(crate) fn untracked<'f>(&self, files: &'f [PathBuf]) -> Vec<&'f PathBuf> {
        match &*self.tree {
            Tree::Git(g) => g.untracked(files),
            Tree::Folder(_) => vec![],
        }
    }

    fn add_mark(&mut self, m: &coverage::Mark) {
        if let Some(methods) = unit_methods(self.model, &m.reference) {
            let Some(method) = m.method.as_ref().filter(|name| methods.contains(&name.as_str())) else { return };
            let locations = self.method_links.entry(m.reference.clone()).or_default().entry(method.clone()).or_default();
            let location = format!("{}:{}", m.file, m.line);
            if let Err(at) = locations.binary_search(&location) {
                locations.insert(at, location);
            }
        }
        self.cites.entry(m.file.clone()).or_default().insert(m.reference.clone());
        self.marks.entry(m.file.clone()).or_default().insert(m.reference.clone());
    }
}

impl Context<'_> {
    /// From now on, each file is hashed once: for a command that changes nothing on disk while it runs.
    pub fn memoize_hashes(&self) {
        self.hashes.borrow_mut().get_or_insert_with(HashMap::new);
    }

    /// The versioned files other components own.
    pub fn foreign_owned(&self, c: &Component) -> Rc<std::collections::HashSet<String>> {
        if let Some(v) = self.foreign.borrow().get(&c.id) {
            return v.clone();
        }
        let v: Rc<std::collections::HashSet<String>> = Rc::new(self.model.components.values().filter(|o| o.id != c.id)
            .flat_map(|o| self.owned_files(o).iter().cloned().collect::<Vec<_>>()).collect());
        self.foreign.borrow_mut().insert(c.id.clone(), v.clone());
        v
    }

    /// The versioned files a component owns.
    pub fn owned_files(&self, c: &Component) -> Rc<Vec<String>> {
        if let Some(v) = self.owned.borrow().get(&c.id) {
            return v.clone();
        }
        let v: Rc<Vec<String>> = Rc::new(if c.owns_rest.is_some() {
            self.files.iter().filter(|f| crate::boundaries::owns(self.model, c, f)).cloned().collect()
        } else {
            self.matching(c.owns.iter().map(|o| o.path.as_str())).into_iter().filter(|f| owned(c, f)).cloned().collect()
        });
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

    /// The hash of a versioned file, as every fingerprint reads it.
    pub fn file_hash(&self, f: &str) -> String {
        if let Some(memo) = self.hashes.borrow_mut().as_mut() {
            return memo.entry(f.to_string()).or_insert_with(|| file_hash(&self.tree, f)).clone();
        }
        file_hash(&self.tree, f)
    }
}

#[derive(Debug, Serialize)]
pub struct FileRun {
    pub file: String,
    pub passed: bool,
    pub detail: String,
}

// ---------- judge ----------

pub struct JudgeArgs {
    pub reference: String,
    /// adequate, composition or judgment.
    pub kind: String,
    pub verdict: String,
    pub reasoning: String,
    pub nearest_wrong: Option<String>,
    /// For a judgment: the judgment method and who judged, agent or person.
    pub method: Option<String>,
    pub by: Option<String>,
}

/// Records a judgement: its fingerprint goes to the ledger, its reasoning to the local record
/// (`.probata/runs/judgements.jsonl`, never committed). Probata does not check who judged: the
/// validation skill asks for an agent that did not write the work.
pub fn judge(cx: &Context, a: &JudgeArgs) -> Result<PathBuf, String> {
    let reference = a.reference.as_str();
    let rule = find_rule(cx.model, reference);
    let event = find_event(cx.model, reference);
    if rule.is_none() && event.is_none() {
        return Err(format!("`{reference}` is not a rule or an event: judge `component/rule` or `component/Machine/event`"));
    }
    if a.verdict != "met" && a.verdict != "unmet" {
        return Err(format!("`{}` is not a verdict: met or unmet", a.verdict));
    }
    if a.reasoning.trim().is_empty() {
        return Err("a judgement says what was read and why it holds or not: --reasoning \"…\"".into());
    }
    if a.kind != "judgment" && a.nearest_wrong.as_deref().is_none_or(|w| w.trim().is_empty()) {
        return Err(match a.kind.as_str() {
            "composition" => "describe a possible gap with --nearest-wrong".into(),
            _ => "name the nearest wrong behaviour with --nearest-wrong".into(),
        });
    }
    let (comp, unit_id) = reference.split_once('/').unwrap();
    let mut evidence = vec![];
    let mut inputs = vec![];
    let (path, fingerprint, read): (PathBuf, String, Vec<String>) = match a.kind.as_str() {
        "judgment" => {
            let method = a.method.as_deref().ok_or("name the judgment method with --method")?;
            let r = rule.filter(|r| r.methods().is_some()).ok_or_else(|| format!("`{reference}` is not a rule that lists methods"))?;
            let evaluation = crate::methods::evaluate(cx, &cx.model.components[comp], r)?;
            let j = evaluation.judgments.into_iter().find(|j| j.method == method)
                .ok_or_else(|| format!("`{reference}` lists no judgment method `{method}`"))?;
            match a.by.as_deref() {
                Some(by) if by == j.by => {}
                _ => return Err(format!("`{method}` is judged by {}: pass --by {}", j.by, j.by)),
            }
            if let Some(why) = j.missing {
                return Err(nothing_to_judge(&why));
            }
            evidence = j.evidence.iter().map(|(f, h)| format!("{f} {h}")).collect();
            inputs = j.inputs;
            (j.path, j.fingerprint, j.read)
        }
        "composition" => {
            let parent = rule.filter(|r| r.has_children).ok_or("composition requires a parent rule")?;
            let review = crate::reviews::composition(cx, &cx.model.components[comp], parent)?;
            inputs = review.inputs;
            (review.path, review.fingerprint, review.read)
        }
        "adequate" => {
            let evaluation = match (rule, event) {
                (Some(r), _) if r.methods().is_some() => crate::methods::evaluate(cx, &cx.model.components[comp], r)?,
                (Some(_), _) => return Err(format!("`{reference}` lists no methods: its children prove it, judge its --kind composition")),
                (None, Some((c, m, e))) => crate::methods::evaluate_event(cx, c, m, e)?,
                (None, None) => unreachable!(),
            };
            inputs = evaluation.review_inputs;
            let review = evaluation.review.ok_or("every automated method must pass before a joint review")?;
            (ledger::adequate_path(&cx.root, comp, unit_id), review.0, review.1)
        }
        k => return Err(format!("`{k}` is not a kind of judgement: adequate, composition, or judgment with --method")),
    };
    let sources=crate::reviews::sources(cx,reference,&a.kind)?;
    let mut entry = ledger::read_judged(&path)?;
    let mut judgement = Judgement { fingerprint: fingerprint.clone(), verdict: a.verdict.clone(), evidence, inputs };
    judgement.set_kind((a.kind == "judgment").then_some("judgment"));
    ledger::add_judgement(&mut entry, judgement);
    ledger::write(&path, &entry)?;
    let runs = cx.root.join(".probata/runs");
    std::fs::create_dir_all(&runs).map_err(|e| e.to_string())?;
    let ignore = cx.root.join(".probata/.gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "runs/\n");
    }
    let record = serde_json::json!({
        "kind": a.kind, "rule": reference, "method": a.method, "by": a.by, "fingerprint": fingerprint, "verdict": a.verdict,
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
    /// What verifies it: its methods and the adequate judgement.
    pub by: Vec<String>,
    pub why: Option<String>,
}

pub fn status(cx: &Context) -> Result<Vec<RuleStatus>, String> {
    status_where(cx, |_| true)
}

/// The evaluation of a unit's methods; none for a parent rule that only groups its children.
pub fn evaluation(cx: &Context, c: &Component, reference: &str) -> Result<Option<crate::methods::Evaluation>, String> {
    if let Some(r) = find_rule(cx.model, reference) {
        return match r.methods() {
            Some(_) => crate::methods::evaluate(cx, c, r).map(Some),
            None => Ok(None),
        };
    }
    match find_event(cx.model, reference) {
        Some((c, m, e)) => crate::methods::evaluate_event(cx, c, m, e).map(Some),
        None => Ok(None),
    }
}

/// The status of the units `keep` accepts (by reference). A parent's state comes from its
/// children, so with nested rules every unit is computed and the rows are filtered after.
pub fn status_where(cx: &Context, keep: impl Fn(&str) -> bool) -> Result<Vec<RuleStatus>, String> {
    let mut out = vec![];
    let nested=cx.model.components.values().any(|c|c.rules.iter().any(|r|r.has_children));
    for (c, reference) in units(cx.model).into_iter().filter(|(_, r)| nested || keep(r)) {
        match evaluation(cx, c, &reference)? {
            Some(e) => out.push(e.status),
            None => out.push(RuleStatus { reference, state: State::Passed, by: vec![], why: None }),
        }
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
    /// untested, unrun, test, manual, judgment, adequate or composition.
    pub kind: &'static str,
    /// A unit: `component/rule` or `component/Machine/event`.
    pub subject: String,
    /// missing, stale, unmet, incomplete or advice.
    pub state: &'static str,
    /// The spec and the files to read.
    pub read: Vec<String>,
    /// For a stale item, what changed since it was recorded: `added|removed|changed <role> <id>`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// What a result for this item is recorded at; none while there is nothing to record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// Who judges a judgment item: agent or person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// Why a judgment cannot be recorded yet, the same from `judge` and `fingerprint`.
fn nothing_to_judge(why: &str) -> String {
    format!("{why}: add it before judging")
}

/// The current fingerprint of one result of `subject`: the check of a test method (`test`), a
/// judgment method's (`judgment`), the joint review (`adequate`) or a parent's (`composition`).
/// Only `test` and `judgment` name a method. An error says why there is none.
pub fn fingerprint(cx: &Context, subject: &str, kind: &str, method: Option<&str>) -> Result<String, String> {
    let comp = subject.split_once('/').and_then(|(c, _)| cx.model.components.get(c))
        .ok_or_else(|| format!("`{subject}` is not a rule or an event"))?;
    let rule = find_rule(cx.model, subject);
    if rule.is_none() && find_event(cx.model, subject).is_none() {
        return Err(format!("`{subject}` is not a rule or an event"));
    }
    match (kind, method) {
        ("adequate" | "composition", Some(_)) => Err(format!("a `{kind}` result names no method")),
        ("test" | "judgment", None) => Err(format!("name the method of a `{kind}` result")),
        ("composition", None) => {
            let parent = rule.filter(|r| r.has_children).ok_or("composition requires a parent rule")?;
            Ok(crate::reviews::composition(cx, comp, parent)?.fingerprint)
        }
        ("adequate", None) => {
            let review = evaluation(cx, comp, subject)?.and_then(|e| e.review);
            review.map(|r| r.0).ok_or_else(|| format!("`{subject}` has no joint review: every automated method must pass first"))
        }
        ("test" | "judgment", Some(method)) => {
            let evaluation = evaluation(cx, comp, subject)?;
            let found = match (kind, &evaluation) {
                ("judgment", Some(e)) => match e.judgments.iter().find(|j| j.method == method) {
                    Some(j) => match &j.missing {
                        Some(why) => return Err(nothing_to_judge(why)),
                        None => Some(j.fingerprint.clone()),
                    },
                    None => None,
                },
                (_, Some(e)) => e.fingerprint_of(method).map(str::to_string),
                _ => None,
            };
            found.ok_or_else(|| format!("`{subject}` has no {kind} of `{method}` to record: no such method, no test cites it or it has no runner"))
        }
        _ => Err(format!("`{kind}` is not a kind of result: test, judgment, adequate or composition")),
    }
}

/// Every item that is not valid at the current fingerprints. Never runs anything.
///
/// - `untested`: a method of a unit that no test cites. Its author writes the test.
/// - `unrun`: a cited method with no runner installed.
/// - `test`: a check with no pass at its current fingerprint: `probata validate`.
/// - `manual`: a reminder for a person; it never blocks.
/// - `adequate`, `composition`: a judgement to make: `probata judge`.
pub fn validate(cx: &Context) -> Result<Vec<Item>, String> {
    let mut out = vec![];
    for (c, reference) in units(cx.model) {
        if let Some(parent) = find_rule(cx.model, &reference).filter(|r| r.has_children) {
            let review = crate::reviews::composition(cx,c,parent)?;
            if review.state != "met" {
                out.push(Item { method: None, kind: "composition", subject: reference.clone(), state: review.state, read: review.read, changed: review.changed, fingerprint: Some(review.fingerprint), by: None });
            }
        }
        if let Some(e) = evaluation(cx, c, &reference)? {
            out.extend(e.items);
        }
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::process::Command;

    /// A git repository (files staged, nothing committed) holding `files`, in a fresh folder.
    pub fn repo(name: &str, files: &[(&str, &str)]) -> PathBuf {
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

    pub fn stage(root: &Path, args: &[&str]) {
        let out = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    const SUITE: &str = "component suite;\n\nmethod unit;\nmethod manual;\n";

    const MONO_SHOP: &str = "component shop {\n  owns \"src/shop/\"\n  owns not \"src/shop/gen/\"\n}\n\nadr hold-payments {\n  title: \"Hold the payment until the buyer confirms\"\n  body: \"Buyers trust a shop that can give the money back.\"\n}\n\nrule \"Hold\" {\n  when: \"a buyer pays\"\n  then: \"the payment is held until the buyer confirms\"\n  verify: [unit]\n  rests on: [\"hold-payments\"]\n}\n\nrule \"Refund\" {\n  when: \"a buyer asks for a refund\"\n  then: \"it is paid within 48 hours\"\n  verify: [unit, manual]\n}\n\nmachine Order {\n  verify: [unit];\n  states placed*, paid, shipped!;\n  pay: placed -> paid;\n  ship: paid -> shipped;\n}\n";

    const MONO_PAY: &str = "component pay {\n  owns \"src/pay/\"\n}\n\nrule \"Charge\" {\n  when: \"an order is paid\"\n  then: \"the card is charged once\"\n  verify: [unit]\n}\n";

    /// Three components with hundreds of files, tests that cite across components, a mark with no
    /// space, one in a symlink, one in a binary file, one in production code and one naming nothing.
    pub fn monorepo(name: &str) -> PathBuf {
        let mut files: Vec<(String, String)> = vec![
            ("specs/suite.probata".into(), SUITE.into()),
            ("specs/shop.probata".into(), MONO_SHOP.into()),
            ("specs/pay.probata".into(), MONO_PAY.into()),
            ("src/shop/gen/api.rs".into(), "// generated\n".into()),
            ("src/pay/cites.rs".into(), concat!("// ", "spec: shop/hold [unit]\nfn cites() {}\n").into()),
            ("app/routes.rs".into(), "routes\n".into()),
            ("tests/hold_test.rs".into(), concat!("// ", "spec: shop/hold [unit]\n").into()),
            ("tests/refund_test.rs".into(), concat!("# ", "spec: shop/refund [unit]\n// ", "spec: pay/charge [unit]\n").into()),
            ("tests/tight_test.rs".into(), concat!("//", "spec:pay/charge [unit]\n").into()),
            ("tests/order_test.rs".into(), concat!("// ", "spec: shop/Order/pay [unit]\n").into()),
            ("tests/unknown_test.rs".into(), concat!("// ", "spec: nobody/rule [unit]\n").into()),
            ("data.bin".into(), concat!("// ", "spec: shop/hold [unit]\n\0").into()),
            ("docs/notes.txt".into(), "notes\n".into()),
        ];
        files.extend((0..150).map(|i| (format!("src/shop/a{i:03}.rs"), format!("fn a{i}() {{}}\n"))));
        files.extend((0..150).map(|i| (format!("src/pay/b{i:03}.rs"), format!("fn b{i}() {{}}\n"))));
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let root = repo(name, &refs);
        std::os::unix::fs::symlink("hold_test.rs", root.join("tests/link_test.rs")).unwrap();
        stage(&root, &["add", "-A"]);
        root
    }

    pub fn monorepo_model(root: &Path) -> crate::Workspace {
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
        assert_eq!(a.method_links, b.method_links);
        a.marks
    }

    #[test]
    fn the_marks_cache_finds_what_reading_every_file_finds() {
        let root = monorepo("marks-cache");
        let ws = monorepo_model(&root);
        // Cold: hundreds of new blobs, one `git grep` says which to read.
        let marks = same_as_reading_every_file(&ws.model, &root);
        assert!(root.join(".git/probata/marks-4").is_file());
        assert_eq!(marks["tests/link_test.rs"], BTreeSet::from(["shop/hold".to_string()]), "a symlink is read");
        assert_eq!(marks["tests/tight_test.rs"], BTreeSet::from(["pay/charge".to_string()]));
        assert!(!marks.contains_key("data.bin") && !marks.contains_key("tests/unknown_test.rs"));
        // Warm: every blob is known.
        same_as_reading_every_file(&ws.model, &root);
        // Edits not staged are read from disk: a mark added, a mark removed, a file deleted.
        std::fs::write(root.join("src/pay/b001.rs"), concat!("// ", "spec: pay/charge [unit]\n")).unwrap();
        std::fs::write(root.join("tests/hold_test.rs"), "fn none() {}\n").unwrap();
        std::fs::remove_file(root.join("src/pay/cites.rs")).unwrap();
        let marks = same_as_reading_every_file(&ws.model, &root);
        assert!(marks.contains_key("src/pay/b001.rs") && !marks.contains_key("tests/hold_test.rs") && !marks.contains_key("src/pay/cites.rs"));
        // A staged file the cache has never seen: a few new blobs are read one by one.
        std::fs::write(root.join("tests/new_test.rs"), concat!("// ", "spec: shop/refund [unit]\n")).unwrap();
        stage(&root, &["add", "-A"]);
        assert!(same_as_reading_every_file(&ws.model, &root).contains_key("tests/new_test.rs"));
        // A cache that is not one is read as nothing known.
        std::fs::write(root.join(".git/probata/marks-4"), "garbage\n\0\t:\n").unwrap();
        same_as_reading_every_file(&ws.model, &root);
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/machine-events-are-checks [unit]
    #[test]
    fn each_event_of_a_machine_is_a_check_of_its_methods() {
        let root = monorepo("events");
        let ws = monorepo_model(&root);
        let cx = context(&ws.model, &root).unwrap();
        assert_eq!(cx.method_links["shop/Order/pay"]["unit"], ["tests/order_test.rs:1"]);
        let items: Vec<String> = validate(&cx).unwrap().iter().filter(|i| i.subject.starts_with("shop/Order/"))
            .map(|i| format!("{} {} {} {}", i.kind, i.method.as_deref().unwrap_or("-"), i.state, i.subject)).collect();
        assert_eq!(items, ["unrun unit missing shop/Order/pay", "untested unit missing shop/Order/ship"]);
        let rows = status(&cx).unwrap();
        let pay = rows.iter().find(|r| r.reference == "shop/Order/pay").unwrap();
        assert_eq!((pay.state, pay.by.as_slice()), (State::NotVerified, ["unit".to_string()].as_slice()));
        // The event's meaning is its transitions and its machine's methods.
        let order = &ws.model.components["shop"].machines[0];
        let before = event_hash(order, "pay");
        let edited = crate::load(&[root.join("specs")], &root);
        assert_eq!(event_hash(&edited.model.components["shop"].machines[0], "pay"), before);
        std::fs::write(root.join("specs/shop.probata"), MONO_SHOP.replace("verify: [unit];", "verify: [unit, manual];")).unwrap();
        let edited = crate::load(&[root.join("specs")], &root);
        assert_ne!(event_hash(&edited.model.components["shop"].machines[0], "pay"), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_judgement_needs_a_unit_its_kind_applies_to() {
        let root = monorepo("judge-kinds");
        let ws = monorepo_model(&root);
        let cx = context(&ws.model, &root).unwrap();
        let args = |reference: &str, kind: &str| JudgeArgs { reference: reference.into(), kind: kind.into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: Some("w".into()), method: None, by: None };
        assert!(judge(&cx, &args("shop/nothing", "adequate")).unwrap_err().contains("is not a rule or an event"));
        assert!(judge(&cx, &args("shop/hold", "judged")).unwrap_err().contains("adequate, composition, or judgment"));
        assert!(judge(&cx, &args("shop/Order/pay", "adequate")).unwrap_err().contains("every automated method must pass"));
        assert!(judge(&cx, &args("shop/hold", "composition")).unwrap_err().contains("requires a parent rule"));
        let _ = std::fs::remove_dir_all(&root);
    }

    const JUDGED: &str = "component x {\n  owns \"src/\"\n}\n\nmethod look judged capture;\nmethod read judged agent;\n\nrule \"Badge\" {\n  when: \"an order ships\"\n  then: \"the badge says shipped\"\n  verify: [look, read]\n  criteria: [\"The badge reads shipped\"]\n  evidence: [\"shots/*.png\"]\n}\n";

    fn judgment_fingerprints(root: &Path) -> Vec<String> {
        let ws = crate::load(&[root.join("specs")], root);
        let cx = context(&ws.model, root).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        e.judgments.iter().map(|j| j.fingerprint.clone()).collect()
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment [unit]
    #[test]
    fn a_judgment_rests_on_its_meaning_criteria_judge_and_evidence() {
        let root = repo("judgment", &[("specs/x.probata", JUDGED), ("shots/a.png", "first"), ("src/x.rs", "fn x() {}\n"), ("notes.txt", "n")]);
        let [look, read] = <[String; 2]>::try_from(judgment_fingerprints(&root)).unwrap();
        std::fs::write(root.join("notes.txt"), "changed").unwrap();
        assert_eq!(judgment_fingerprints(&root), [look.clone(), read.clone()]);
        std::fs::write(root.join("src/x.rs"), "fn x() { 1; }\n").unwrap();
        let edited = judgment_fingerprints(&root);
        assert_eq!(edited[0], look, "a capture judge does not read the code");
        assert_ne!(edited[1], read, "an agent judge reads the code its component owns");
        let read = edited[1].clone();
        std::fs::write(root.join("shots/a.png"), "second").unwrap();
        let after = judgment_fingerprints(&root);
        assert_ne!(after[0], look);
        assert_eq!(after[1], read);
        for (from, to) in [("reads shipped", "reads sent"), ("look judged capture", "look judged capture by person")] {
            std::fs::write(root.join("specs/x.probata"), JUDGED.replace(from, to)).unwrap();
            assert_ne!(judgment_fingerprints(&root)[0], after[0], "{to}");
        }
        std::fs::write(root.join("specs/x.probata"), JUDGED).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let args = |method: &str, by: &str| JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some(method.into()), by: Some(by.into()) };
        assert!(judge(&cx, &args("look", "person")).unwrap_err().contains("judged by agent"));
        let path = judge(&cx, &args("look", "agent")).unwrap();
        let entry: ledger::JudgedEntry = ledger::read(&path).unwrap();
        assert_eq!(entry.entries[0].evidence.len(), 1);
        assert!(entry.entries[0].evidence[0].starts_with("shots/a.png "));
        judge(&cx, &args("read", "agent")).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        assert!(e.items.is_empty() && e.review.is_none(), "{:?}", e.items);
        let _ = std::fs::remove_dir_all(&root);
    }

    const CODE_JUDGED: &str = "component x {\n  owns \"src/\"\n}\n\nmethod read judged agent;\n\nrule \"Safe\" {\n  scope \"shared/flags.rs\"\n\n  when: \"a request arrives\"\n  then: \"it is refused\"\n  verify: [read]\n  criteria: [\"Nothing is allowed\"]\n}\n";

    // spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-rests-on-the-code-it-reads [unit]
    #[test]
    fn a_code_judgment_rests_on_the_code_it_reads() {
        let linked = concat!("// ", "implements: x/safe\nfn allowed() -> bool { false }\n");
        let root = repo("code-judgment", &[
            ("specs/x.probata", CODE_JUDGED),
            ("src/safe.rs", linked),
            ("src/other.rs", "fn other() {}\n"),
            ("shared/flags.rs", "const FLAG: bool = false;\n"),
            ("lib/z.rs", "fn z() {}\n"),
        ]);
        let judgment = || {
            let ws = crate::load(&[root.join("specs")], &root);
            let cx = context(&ws.model, &root).unwrap();
            let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/safe").unwrap()).unwrap();
            let j = e.judgments.into_iter().next().unwrap();
            (j.fingerprint, j.read)
        };
        let (before, read) = judgment();
        assert!(read.iter().any(|l| l == "[read] code src/safe.rs") && read.iter().any(|l| l == "[read] code shared/flags.rs"), "{read:?}");
        assert!(!read.iter().any(|l| l == "[read] code src/other.rs"), "{read:?}");
        std::fs::write(root.join("lib/z.rs"), "fn z() { 1; }\n").unwrap();
        std::fs::write(root.join("src/other.rs"), "fn other() { 1; }\n").unwrap();
        assert_eq!(judgment().0, before, "neither linked nor in scope");
        std::fs::write(root.join("src/safe.rs"), linked.replace("false", "true")).unwrap();
        let implementation = judgment().0;
        assert_ne!(implementation, before, "the linked implementation");
        std::fs::write(root.join("shared/flags.rs"), "const FLAG: bool = true;\n").unwrap();
        let scoped = judgment().0;
        assert_ne!(scoped, implementation, "a scoped file");
        std::fs::write(root.join("src/safe.rs"), "fn allowed() -> bool { true }\n").unwrap();
        let unlinked = judgment().0;
        std::fs::write(root.join("src/other.rs"), "fn other() { 2; }\n").unwrap();
        assert_ne!(judgment().0, unlinked, "without a link, every file the component owns");
        let _ = std::fs::remove_dir_all(&root);
    }

    const NO_CODE: &str = "component sample {\n  scope \"src/\"\n}\n\nmethod review judged agent;\n\nrule \"Check\" {\n  when: \"starting\"\n  then: \"Inspect the code\"\n  verify: [review]\n  criteria: [\"the check is implemented\"]\n}\n";

    /// What validate lists for `sample/check`, and what judging it `met` answers.
    fn review_of_check(root: &Path) -> (Vec<(&'static str, Vec<String>)>, Result<PathBuf, String>) {
        let ws = crate::load(&[root.join("specs")], root);
        let cx = context(&ws.model, root).unwrap();
        cx.memoize_hashes();
        let listed = validate(&cx).unwrap().into_iter().filter(|i| i.subject == "sample/check")
            .map(|i| (i.state, i.read.into_iter().filter(|l| l.starts_with("[review] ")).collect())).collect();
        let args = JudgeArgs { reference: "sample/check".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "checked".into(), nearest_wrong: None, method: Some("review".into()), by: Some("agent".into()) };
        (listed, judge(&context(&ws.model, root).unwrap(), &args))
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-needs-code-to-read [unit]
    #[test]
    fn a_code_judgment_is_refused_while_its_scope_matches_no_file() {
        let root = repo("no-code-scope", &[("specs/sample.probata", NO_CODE)]);
        let (listed, judged) = review_of_check(&root);
        let why = "scope `src/` matches no file";
        assert_eq!(listed, [("missing", vec![format!("[review] criterion: the check is implemented"), format!("[review] {why}")])]);
        assert_eq!(judged.unwrap_err(), format!("{why}: add it before judging"));

        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/code.rs"), "fn check() {}\n").unwrap();
        stage(&root, &["add", "-A"]);
        let (listed, judged) = review_of_check(&root);
        assert_eq!(listed.len(), 1, "{listed:?}");
        judged.unwrap();
        assert!(review_of_check(&root).0.is_empty(), "the judgment is valid once the scope holds code");

        std::fs::write(root.join("src/more.rs"), "fn more() {}\n").unwrap();
        stage(&root, &["add", "-A"]);
        review_of_check(&root).1.unwrap();
        let moved = root.with_extension("moved.rs");
        std::fs::rename(root.join("src/code.rs"), &moved).unwrap();
        let gone = "code `src/code.rs` is missing or unreadable";
        let (listed, judged) = review_of_check(&root);
        assert_eq!(listed.iter().map(|(state, read)| (*state, read.last().unwrap().as_str())).collect::<Vec<_>>(), [("missing", format!("[review] {gone}").as_str())], "{listed:?}");
        assert_eq!(judged.unwrap_err(), format!("{gone}: add it before judging"), "a deletion git has not staged, while src/more.rs is still readable");
        std::fs::rename(&moved, root.join("src/code.rs")).unwrap();

        stage(&root, &["rm", "-q", "-f", "src/code.rs", "src/more.rs"]);
        let (listed, judged) = review_of_check(&root);
        assert_eq!(listed, [("missing", vec![format!("[review] criterion: the check is implemented"), format!("[review] {why}")])]);
        assert_eq!(judged.unwrap_err(), format!("{why}: add it before judging"));
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-needs-code-to-read [unit]
    #[test]
    fn a_code_judgment_is_refused_while_a_file_it_reads_is_gone_from_disk() {
        let root = repo("code-gone", &[("specs/sample.probata", NO_CODE), ("src/file.rs", "fn check() {}\n")]);
        let moved = root.with_extension("file.rs");
        std::fs::rename(root.join("src/file.rs"), &moved).unwrap();
        let gone = "code `src/file.rs` is missing or unreadable";
        let (listed, judged) = review_of_check(&root);
        assert_eq!(listed.iter().map(|(state, read)| (*state, read.last().unwrap().as_str())).collect::<Vec<_>>(), [("missing", format!("[review] {gone}").as_str())], "{listed:?}");
        assert_eq!(judged.unwrap_err(), format!("{gone}: add it before judging"));
        assert!(!root.join(".probata/ledger/sample/methods/check/review.json").exists(), "nothing is recorded");
        std::fs::rename(&moved, root.join("src/file.rs")).unwrap();
        review_of_check(&root).1.unwrap();
        assert!(review_of_check(&root).0.is_empty(), "the judgment is valid once the file is back");
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-needs-code-to-read [unit]
    #[test]
    fn a_code_judgment_is_refused_without_code_to_read() {
        let spec = NO_CODE.replace("component sample {\n  scope \"src/\"\n}", "component sample;");
        let root = repo("no-code", &[("specs/sample.probata", &spec)]);
        let ws = crate::load(&[root.join("specs")], &root);
        assert!(ws.diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{:?}", ws.diags);
        let why = "no code to read: no file implements it, matches its scopes or belongs to its component";
        let (listed, judged) = review_of_check(&root);
        assert_eq!(listed, [("missing", vec![format!("[review] criterion: the check is implemented"), format!("[review] {why}")])]);
        assert_eq!(judged.unwrap_err(), format!("{why}: add it before judging"));
        std::fs::write(root.join("code.rs"), "fn check() {}\n").unwrap();
        stage(&root, &["add", "-A"]);
        assert_eq!(review_of_check(&root).1.unwrap_err(), format!("{why}: add it before judging"), "a file nothing links stays outside the review");
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment [unit]
    #[test]
    fn a_judgment_is_refused_while_an_evidence_file_is_gone_from_disk() {
        let root = repo("evidence-gone", &[("specs/x.probata", JUDGED), ("shots/a.png", "first"), ("shots/b.png", "second"), ("src/x.rs", "fn x() {}\n")]);
        let moved = root.with_extension("b.png");
        std::fs::rename(root.join("shots/b.png"), &moved).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        let look = e.items.iter().find(|i| i.method.as_deref() == Some("look")).unwrap();
        assert_eq!((look.state, look.read.last().unwrap().as_str()), ("missing", "[look] evidence `shots/b.png` is missing or unreadable"), "a deletion git has not staged, while shots/a.png is still readable");
        let args = JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("look".into()), by: Some("agent".into()) };
        assert_eq!(judge(&cx, &args).unwrap_err(), "evidence `shots/b.png` is missing or unreadable: add it before judging");
        assert!(!root.join(".probata/ledger/x/methods/badge/look.json").exists(), "nothing is recorded");
        std::fs::rename(&moved, root.join("shots/b.png")).unwrap();
        judge(&context(&ws.model, &root).unwrap(), &args).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets [unit]
    #[test]
    fn a_new_version_of_an_asset_reopens_the_rule() {
        let spec = JUDGED.replace("  evidence:", "  assets: [\"design/*.png\"]\n  evidence:");
        let root = repo("assets", &[("specs/x.probata", &spec), ("shots/a.png", "shot"), ("design/badge.png", "v1"), ("design/notes.txt", "n"), ("src/x.rs", "fn x() {}\n")]);
        let before = judgment_fingerprints(&root);
        std::fs::write(root.join("design/notes.txt"), "changed").unwrap();
        assert_eq!(judgment_fingerprints(&root), before);
        std::fs::write(root.join("design/badge.png"), "v2").unwrap();
        let after = judgment_fingerprints(&root);
        assert!(after.iter().zip(&before).all(|(a, b)| a != b), "{after:?}");
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        let look = e.judgments.iter().find(|j| j.method == "look").unwrap();
        assert!(look.read.iter().any(|l| l == "[look] asset design/badge.png"), "{:?}", look.read);
        std::fs::write(root.join("specs/x.probata"), spec.replace("design/*.png", "design/*.jpg")).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let error = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).err().unwrap();
        assert_eq!(error, "asset `design/*.jpg` of x/badge matches no tracked file");
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets [unit]
    #[test]
    fn an_asset_gone_from_disk_leaves_the_rule_missing_and_refuses_judging() {
        let spec = JUDGED.replace("  evidence:", "  assets: [\"design/*.png\"]\n  evidence:");
        let root = repo("asset-gone", &[("specs/x.probata", &spec), ("shots/a.png", "shot"), ("design/badge.png", "v1"), ("src/x.rs", "fn x() {}\n")]);
        let moved = root.with_extension("badge.png");
        std::fs::rename(root.join("design/badge.png"), &moved).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        let gone = "asset `design/badge.png` is missing or unreadable";
        let listed: Vec<_> = e.items.iter().map(|i| (i.method.as_deref().unwrap(), i.state, i.read.last().unwrap().clone())).collect();
        assert_eq!(listed, [("look", "missing", format!("[look] {gone}")), ("read", "missing", format!("[read] {gone}"))], "a deletion git has not staged");
        let args = JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("look".into()), by: Some("agent".into()) };
        assert_eq!(judge(&cx, &args).unwrap_err(), format!("{gone}: add it before judging"));
        assert!(!root.join(".probata/ledger/x/methods/badge/look.json").exists(), "nothing is recorded");
        std::fs::rename(&moved, root.join("design/badge.png")).unwrap();
        judge(&context(&ws.model, &root).unwrap(), &args).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
