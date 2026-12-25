// implements: runtime
//! Verification, without declaring what to run:
//!
//! - What a test proves is a **unit**: a rule, or an event of a state machine. A rule lists the
//!   methods that prove it (a `@unit` tag), and a machine lists those of its events.
//! - A test cites the unit and the method it proves (`spec: component/rule [unit]`). The runner of
//!   that method knows how to run it and read whether it passed. `probata validate` runs the pending
//!   checks and writes a pass per check at its fingerprint. Nobody types "pass".
//! - Whether passing checks really check a unit is an **adequate** review, made on demand for one
//!   unit with `probata judge --kind adequate`: it prints its verdict and records nothing.
//! - A parent rule is proven by its children only if they cover it: a **composition** judgement.
//!
//! `probata validate` lists every item that is not valid; a validator (an agent that did not write
//! the work, per the validation skill) runs `validate` and records judgements with `probata judge`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;
use serde_json::Value;

use crate::coverage::{self, path_matches};
use crate::ledger::{self, Judgement};
use crate::model::{Component, Machine, Model, Rule};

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
        m.get_mut("props").into_iter().for_each(crate::links::blank_references_in);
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
pub fn hashed_text(root: &Path, f: &str) -> Option<String> {
    hashed_text_of(crate::folder::read(root, f).ok()?)
}

/// `hashed_text` of the normalized bytes of a file.
pub fn hashed_text_of(bytes: Vec<u8>) -> Option<String> {
    String::from_utf8(without_mark_references(bytes)).ok()
}

/// What `file_hash` gives a file that counts whose content cannot be read.
pub(crate) const MISSING: &str = "missing";

/// The hash of a file, or of one section of a Markdown file (`docs/design.md#States`), which is
/// the text of that section alone.
pub(crate) fn file_hash(root: &Path, f: &str) -> String {
    let (file, section) = crate::sections::split(f);
    let Ok(bytes) = crate::folder::read(root, file) else { return MISSING.into() };
    match section {
        None => content_hash(bytes),
        Some(section) => section_hash(bytes, section),
    }
}

/// The hash of a file's normalized bytes.
pub(crate) fn content_hash(bytes: Vec<u8>) -> String {
    hash(&without_mark_references(bytes))
}

/// The hash of one section of a Markdown file's normalized bytes.
pub(crate) fn section_hash(bytes: Vec<u8>, section: &str) -> String {
    String::from_utf8(bytes)
        .ok()
        .and_then(|text| crate::sections::body(&text, section))
        .map_or_else(|| MISSING.into(), |body| content_hash(body.into_bytes()))
}

/// Whether the words every mark starts with are there: most files are told apart without reading
/// their lines.
pub(crate) fn may_hold_marks(bytes: &[u8]) -> bool {
    bytes.iter().enumerate().any(|(at, b)| *b == b':' && (bytes[..at].ends_with(b"spec") || bytes[..at].ends_with(b"implements")))
}

/// A file's bytes with the reference of each `spec:` and `implements:` mark left out: which rule
/// a file marks is a link, not its content, so renaming a rule keeps the fingerprints of the
/// files that mark it.
fn without_mark_references(bytes: Vec<u8>) -> Vec<u8> {
    if !may_hold_marks(&bytes) {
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
    model.components.values().flat_map(|c| units_of(c).into_iter().map(move |reference| (c, reference))).collect()
}

/// Every unit of one component.
pub(crate) fn units_of(c: &Component) -> Vec<String> {
    let mut out: Vec<String> = c.rules.iter().map(|r| format!("{}/{}", c.id, r.id)).collect();
    for m in &c.machines {
        let mut seen = BTreeSet::new();
        for t in m.transitions.iter().filter(|t| seen.insert(t.event.clone())) {
            out.push(format!("{}/{}/{}", c.id, m.id, t.event));
        }
    }
    out
}

/// Everything the commands need, computed once from the model and the files that count.
pub struct Context<'a> {
    pub model: &'a Model,
    pub root: PathBuf,
    pub files: Vec<String>,
    /// File → the units (`component/rule`, `component/Machine/event`) it cites.
    pub cites: BTreeMap<String, BTreeSet<String>>,
    /// File → exactly what it cites.
    pub marks: BTreeMap<String, BTreeSet<String>>,
    /// Unit → the production files that declare they implement it.
    pub implementations: crate::impact::Index,
    /// Reference (component or rule) → the files that name it in an `implements:` mark.
    pub direct: crate::impact::Index,
    /// Unit → method → locations of explicit test links.
    pub method_links: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// Reference → the file and line of every `spec:` mark that cites it, whatever its method: the
    /// tests a convention reads of a rule it is checked on.
    pub mark_lines: BTreeMap<String, BTreeSet<(String, u32)>>,
    /// File hashes, kept once `memoize_hashes` is called: for commands that change nothing on disk.
    hashes: Mutex<Option<HashMap<String, String>>>,
    /// The hashes known when the files were listed, which count from `memoize_hashes` on.
    known: Known,
    /// The files as they were found; none in a context of a part of the project.
    pub(crate) survey: Option<Arc<crate::survey::Survey>>,
    /// Method → how it runs, the same for every unit it proves.
    pub(crate) plans: Mutex<HashMap<String, Arc<crate::methods::Plan>>>,
    /// Component → its state, worked out once: a context is of the files as they were.
    states: BTreeMap<String, OnceLock<crate::methods::component::ComponentState>>,
    ledger: OnceLock<Result<Arc<ledger::store::Store>, String>>,
    /// The folder where the extensions of this verification pass share their results.
    pub pass: Mutex<Option<PathBuf>>,
}

/// The hash of a file, when it is known without reading it.
type Known = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The counted files and their marks (`survey::of`).
pub fn context<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let survey = Arc::new(crate::survey::of(root)?);
    crate::timing::mark("counted files and marks");
    let exempt: Vec<_> = model.components.values().flat_map(|c| &c.exempt).collect();
    let marks = survey.marks().filter(|(file, _)| !exempt.iter().any(|e| path_matches(&e.path, file)));
    let known = survey.clone();
    let mut cx = Context::of_marks(model, root, survey.files.clone(), marks, Arc::new(move |f: &str| known.hash(f)))?;
    cx.survey = Some(survey);
    Ok(cx)
}

/// `context`, with the ledger read while the files are.
pub fn context_with_ledger<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    std::thread::scope(|s| {
        let ledger = s.spawn(|| ledger::store::open(root));
        let cx = context(model, root)?;
        let _ = cx.ledger.set(ledger.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        Ok(cx)
    })
}

/// The context as `coverage::report` builds it, reading every counted file: what `context` is
/// compared with.
#[cfg(test)]
pub fn context_from_report<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let mut cx = Context::new(model, root, crate::folder::files(root)?);
    coverage::report(model, root)?.marks.iter().for_each(|m| cx.add_mark(m));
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
            direct: Default::default(),
            method_links: BTreeMap::new(),
            mark_lines: BTreeMap::new(),
            hashes: Mutex::new(None),
            known: Arc::new(|_: &str| None),
            survey: None,
            plans: Default::default(),
            states: model.components.keys().map(|id| (id.clone(), OnceLock::new())).collect(),
            ledger: OnceLock::new(),
            pass: Mutex::new(None),
            files,
        }
    }

    /// A context of `files`, sorted, whose `marks` are those of the files no component leaves out.
    pub(crate) fn of_marks<'m>(model: &'a Model, root: &Path, files: Vec<String>, marks: impl Iterator<Item = (&'m str, &'m crate::survey::Noted)>, known: Known) -> Result<Self, String> {
        let mut cx = Context::new(model, root, files);
        cx.known = known;
        let mut direct = crate::impact::Index::new();
        for (file, noted) in marks {
            let m = noted.mark(file);
            if noted.implements() {
                crate::impact::resolve(model, &m)?;
                direct.entry(m.reference).or_default().insert(noted.bound(file));
            } else if coverage::resolves(model, &m.reference) {
                cx.add_mark(&m);
            }
        }
        cx.implementations = crate::impact::expand(model, &direct);
        cx.direct = direct;
        Ok(cx)
    }

    /// Reads the ledger from `store`.
    pub(crate) fn with_ledger(self, store: Arc<ledger::store::Store>) -> Self {
        let _ = self.ledger.set(Ok(store));
        self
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
        self.mark_lines.entry(m.reference.clone()).or_default().insert((m.file.clone(), m.line));
        self.cites.entry(m.file.clone()).or_default().insert(m.reference.clone());
        self.marks.entry(m.file.clone()).or_default().insert(m.reference.clone());
    }
}

impl Context<'_> {
    /// The ledger, read once per context however many entries are looked up. What this process
    /// writes shows in it; what another process writes shows in the next context.
    pub fn ledger(&self) -> Result<&ledger::store::Store, String> {
        self.ledger.get_or_init(|| ledger::store::open(&self.root)).as_ref().map(|s| &**s).map_err(String::clone)
    }

    /// The state of a component of the model.
    pub(crate) fn component_state(&self, c: &Component) -> &crate::methods::component::ComponentState {
        self.states[&c.id].get_or_init(|| crate::methods::component::ComponentState::of(self, c))
    }

    /// Whether `file` is one of the files that count.
    pub fn counts(&self, file: &str) -> bool {
        self.files.binary_search_by(|f| f.as_str().cmp(file)).is_ok()
    }

    /// From now on, each file is hashed once: for a command that changes nothing on disk while it runs.
    pub fn memoize_hashes(&self) {
        self.hashes.lock().unwrap().get_or_insert_with(HashMap::new);
    }

    /// The hash of a counted file, as every fingerprint reads it.
    pub fn file_hash(&self, f: &str) -> String {
        let kept = self.hashes.lock().unwrap().as_ref().map(|memo| memo.get(f).cloned());
        if let Some(Some(hash)) = &kept {
            return hash.clone();
        }
        let hash = kept.and_then(|_| (self.known)(f)).unwrap_or_else(|| file_hash(&self.root, f));
        if let Some(memo) = self.hashes.lock().unwrap().as_mut() {
            memo.insert(f.to_string(), hash.clone());
        }
        hash
    }
}

#[derive(Debug, Serialize)]
pub struct FileRun {
    pub file: String,
    pub passed: bool,
    pub detail: String,
}

// ---------- judge ----------

#[derive(Default)]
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
    /// For a judgment of a convention: the rule it is judged on, one that rests on the decision
    /// the convention applies to.
    pub on: Option<String>,
    /// The model that judged, kept in the ledger entry. It is not part of the fingerprint.
    pub model: Option<String>,
}

/// What a judgement gave: where it was recorded (none for an adequate review, which is only
/// printed), the fingerprint it holds at, its verdict and what it read.
#[derive(Debug, Serialize)]
pub struct Judged {
    #[serde(rename = "ref")]
    pub reference: String,
    pub kind: String,
    pub verdict: String,
    pub fingerprint: String,
    pub read: Vec<String>,
    /// For a judgment of a convention, the rule it was judged on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Where it was recorded, as a person reads it: `refs/probata/ledger:<file>` in a git
    /// project, `.probata/ledger/<file>` elsewhere.
    pub recorded: Option<String>,
    /// The address of the ledger file it was recorded in (`ledger::address`).
    #[serde(skip)]
    pub address: Option<PathBuf>,
}

/// Records a judgement: its fingerprint goes to the ledger, its reasoning to the local record
/// (`.probata/runs/judgements.jsonl`, never committed). An adequate review is on demand: it is
/// checked and returned, and nothing is written. Probata does not check who judged: the
/// validation skill asks for an agent that did not write the work.
pub fn judge(cx: &Context, a: &JudgeArgs) -> Result<Judged, String> {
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
    if a.on.is_some() && a.kind != "judgment" {
        return Err("--on names the rule a convention is judged on: it goes with --method".into());
    }
    let comp = reference.split_once('/').unwrap().0;
    let mut evidence = vec![];
    let mut inputs = vec![];
    let mut carried = None;
    let (path, fingerprint, read): (Option<PathBuf>, String, Vec<String>) = match a.kind.as_str() {
        "judgment" => {
            let method = a.method.as_deref().ok_or("name the judgment method with --method")?;
            let r = rule.filter(|r| r.methods().is_some()).ok_or_else(|| format!("`{reference}` is not a rule that lists methods"))?;
            let evaluation = crate::methods::evaluate(cx, &cx.model.components[comp], r)?;
            let mine: Vec<_> = evaluation.judgments.into_iter().filter(|j| j.method == method).collect();
            let j = convention_judgment(cx, reference, r, method, a.on.as_deref(), mine)?;
            match a.by.as_deref() {
                Some(by) if by == j.by => {}
                _ => return Err(format!("`{method}` is judged by {}: pass --by {}", j.by, j.by)),
            }
            if let Some(why) = j.missing {
                return Err(format!("{why}: add it before judging"));
            }
            evidence = j.evidence.iter().map(|(f, h)| format!("{f} {h}")).collect();
            inputs = j.inputs;
            (Some(j.path), j.fingerprint, j.read)
        }
        "composition" => {
            let parent = rule.filter(|r| r.has_children).ok_or("composition requires a parent rule")?;
            let review = crate::reviews::composition(cx, &cx.model.components[comp], parent)?;
            inputs = review.inputs;
            carried = review.carried;
            (Some(review.path), review.fingerprint, review.read)
        }
        "adequate" => {
            let evaluation = match (rule, event) {
                (Some(r), _) if r.methods().is_some() => crate::methods::evaluate(cx, &cx.model.components[comp], r)?,
                (Some(_), _) => return Err(format!("`{reference}` lists no methods: its children prove it, judge its --kind composition")),
                (None, Some((c, m, e))) => crate::methods::evaluate_event(cx, c, m, e)?,
                (None, None) => unreachable!(),
            };
            if rule.is_some_and(crate::conventions::is_convention) {
                return Err(format!("`{reference}` is a convention: its checks run on the rules that follow it, so judge the adequacy of their tests"));
            }
            let review = evaluation.review.ok_or("every automated method must pass before an adequate review")?;
            (None, review.0, review.1)
        }
        k => return Err(format!("`{k}` is not a kind of judgement: adequate, composition, or judgment with --method")),
    };
    let judged = Judged { reference: reference.into(), kind: a.kind.clone(), verdict: a.verdict.clone(), fingerprint: fingerprint.clone(), read: read.clone(), on: a.on.clone(), recorded: path.as_deref().map(ledger::shown), address: path.clone() };
    let Some(path) = path else { return Ok(judged) };
    let sources=crate::reviews::sources(cx,reference,&a.kind)?;
    let mut entry = ledger::read_judged(&path)?;
    entry.entries.retain(|j| Some(&j.fingerprint) != carried.as_ref());
    ledger::add_judgement(&mut entry, Judgement { fingerprint: fingerprint.clone(), verdict: a.verdict.clone(), evidence, inputs: vec![], model: a.model.clone() });
    ledger::write_entry(&path, &entry)?;
    ledger::remember(cx.ledger()?, &path, &fingerprint, &inputs)?;
    let runs = cx.root.join(".probata/runs");
    std::fs::create_dir_all(&runs).map_err(|e| e.to_string())?;
    let ignore = cx.root.join(".probata/.gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "*\n");
    }
    let record = serde_json::json!({
        "kind": a.kind, "rule": reference, "method": a.method, "by": a.by, "on": a.on, "model": a.model, "fingerprint": fingerprint, "verdict": a.verdict,
        "sources": sources, "reasoning": a.reasoning, "nearest_wrong": a.nearest_wrong, "read": read,
        "at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    });
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(runs.join("judgements.jsonl")).map_err(|e| e.to_string())?;
    writeln!(f, "{record}").map_err(|e| e.to_string())?;
    Ok(judged)
}

/// The judgment of `method` that `judge` records: for a convention judged on each rule that rests
/// on its decision, the one on `on`; otherwise the rule's own, and `on` must be absent.
fn convention_judgment(cx: &Context, reference: &str, r: &crate::model::Rule, method: &str, on: Option<&str>, mine: Vec<crate::methods::Judgment>) -> Result<crate::methods::Judgment, String> {
    let per_rule = r.applies_to.is_some() && cx.model.judged.get(method).is_some_and(|j| !j.looks_at_files());
    if !per_rule || mine.is_empty() {
        if per_rule && r.methods().into_iter().flatten().any(|m| m == method) {
            let decision = r.applies_to.as_ref().map(|l| l.path.as_str()).unwrap_or_default();
            return Err(format!("no rule rests on {decision}: the convention `{reference}` has nothing to judge"));
        }
        if on.is_some() {
            return Err(format!("--on names the rule a convention is judged on, and `{reference}` [{method}] is judged once: leave it out"));
        }
        return mine.into_iter().next().ok_or_else(|| format!("`{reference}` lists no judgment method `{method}`"));
    }
    let subjects: Vec<&str> = mine.iter().filter_map(|j| j.on.as_deref()).collect();
    let Some(on) = on else {
        return Err(format!("`{reference}` is a convention, judged on each rule that follows it: pass --on with one of {}", subjects.join(", ")));
    };
    if !subjects.contains(&on) {
        return Err(format!("`{reference}` does not apply to `{on}`: pass --on with one of {}", subjects.join(", ")));
    }
    Ok(mine.into_iter().find(|j| j.on.as_deref() == Some(on)).expect("a subject"))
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
    /// What verifies it: its methods, and for a parent its children and composition.
    pub by: Vec<String>,
    pub why: Option<String>,
    /// For a convention: each check of an automated method on a rule it applies to, with its state.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<ConventionState>,
}

/// The state of one check of a convention: a method on one rule that rests on its decision, or,
/// with no such rule, on none.
#[derive(Debug, Clone, Serialize)]
pub struct ConventionState {
    pub method: String,
    /// The rule the check is on; none when no rule rests on the convention's decision.
    pub on: Option<String>,
    pub state: State,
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
    let kept: Vec<_> = units(cx.model).into_iter().filter(|(_, r)| nested || keep(r)).collect();
    let evaluated = crate::parallel::map(&kept, |(c, reference)| evaluation(cx, c, reference));
    for ((_, reference), evaluated) in kept.into_iter().zip(evaluated) {
        match evaluated? {
            Some(e) => out.push(e.status),
            None => out.push(RuleStatus { reference, state: State::Passed, by: vec![], why: None, checks: vec![] }),
        }
    }
    crate::reviews::aggregate(cx,&mut out)?;
    if nested {out.retain(|row| keep(&row.reference));}
    Ok(out)
}

/// A state as `status` prints it.
pub fn state_label(s: State) -> &'static str {
    match s {
        State::Manual => "manual",
        State::Passed => "passed",
        State::Failed => "failed",
        State::Stale => "stale",
        State::NotVerified => "not verified",
    }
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
        for c in &r.checks {
            let on = c.on.as_deref().map_or("no rule rests on its decision".to_string(), |o| format!("on {o}"));
            println!("  {:w$}  {} {on}: {}", "", c.method, state_label(c.state));
        }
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
    /// untested, unrun, test, manual, judgment or composition.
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
    /// For a check of a convention, the rule it is checked on: one that rests on the decision the
    /// convention applies to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
}

/// Every item that is not valid at the current fingerprints. Never runs anything.
///
/// - `untested`: a method of a unit that no test cites. Its author writes the test.
/// - `unrun`: a cited method with no runner installed.
/// - `test`: a check with no pass at its current fingerprint: `probata validate`.
/// - `manual`: a reminder for a person; it never blocks.
/// - `judgment`, `composition`: a judgement to make: `probata judge`.
pub fn validate(cx: &Context) -> Result<Vec<Item>, String> {
    validate_where(cx, |_| true)
}

/// `validate` of the components `keep` accepts, by id.
pub(crate) fn validate_where(cx: &Context, keep: impl Fn(&str) -> bool) -> Result<Vec<Item>, String> {
    let units: Vec<_> = units(cx.model).into_iter().filter(|(c, _)| keep(&c.id)).collect();
    let listed = crate::parallel::map(&units, |(c, reference)| -> Result<Vec<Item>, String> {
        let mut out = vec![];
        if let Some(parent) = find_rule(cx.model, reference).filter(|r| r.has_children) {
            let review = crate::reviews::composition(cx,c,parent)?;
            if review.state != "met" {
                out.push(Item { method: None, kind: "composition", subject: reference.clone(), state: review.state, read: review.read, changed: review.changed, on: None });
            }
        }
        if let Some(e) = evaluation(cx, c, reference)? {
            out.extend(e.items);
        }
        Ok(out)
    });
    Ok(listed.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
}

/// One check of the project, valid or not.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    /// A unit: `component/rule` or `component/Machine/event`.
    pub subject: String,
    /// The method that proves the unit; none for the composition of a parent rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// A kind of [`Item`].
    pub kind: &'static str,
    /// valid, or a state of [`Item`].
    pub state: &'static str,
    /// What its result is recorded at; none while nothing can be recorded: no test, no runner, a
    /// missing evidence file or asset, a manual reminder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// What the fingerprint rests on: the files read, the rule and how it is run or judged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<ledger::Input>,
    /// Whether the remote's ledger, as this clone last read it, holds a result at the fingerprint;
    /// none without a fingerprint or a remote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared: Option<bool>,
    /// Who gives a judgment: agent or person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The files a capture or a video judge looks at.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    /// The spec and the files to read.
    pub read: Vec<String>,
    /// For a stale check, what changed since it was recorded.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// For a check of a convention, the rule it is checked on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
}

/// Every check of the project, in the order `validate` lists those that are not valid. Never runs
/// anything.
pub fn checks(cx: &Context) -> Result<Vec<Check>, String> {
    let remote = cx.ledger()?.remote()?;
    let units = units(cx.model);
    let listed = crate::parallel::map(&units, |(c, subject)| -> Result<Vec<Check>, String> {
        let mut out = vec![];
        if let Some(parent) = find_rule(cx.model, subject).filter(|r| r.has_children) {
            let review = crate::reviews::composition(cx, c, parent)?;
            out.push(Check {
                subject: subject.clone(),
                method: None,
                kind: "composition",
                state: if review.state == "met" { "valid" } else { review.state },
                shared: remote.as_ref().map(|files| ledger::holds(files, &review.path, &review.fingerprint)),
                fingerprint: Some(review.fingerprint),
                inputs: review.inputs,
                by: None,
                evidence: vec![],
                read: review.read,
                changed: review.changed,
                on: None,
            });
        }
        if let Some(e) = evaluation(cx, c, subject)? {
            out.extend(e.listed(remote.as_ref()));
        }
        Ok(out)
    });
    Ok(listed.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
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
        std::fs::create_dir_all(&root).unwrap();
        let ledger = |path: &str| path.strip_prefix(".probata/ledger/").map(str::to_string);
        for (path, text) in files.iter().filter(|(p, _)| ledger(p).is_none()) {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        stage(&root, &["init", "-q"]);
        stage(&root, &["add", "-A"]);
        // A ledger file of the fixture is recorded where a git project keeps it: its ref.
        let store = crate::ledger::store::open(&root).unwrap();
        for (key, text) in files.iter().filter_map(|(p, t)| ledger(p).map(|k| (k, t))) {
            store.write(&key, text).unwrap();
        }
        store.save().unwrap();
        root
    }

    pub fn stage(root: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(root).args(args).output().unwrap().status.success();
        assert!(ok, "git {args:?}");
    }

    /// The project file of the monorepo: its two methods.
    const CHECKS: &str = "[method.unit]\n\n[method.manual]\n";

    const MONO_SHOP: &str = "Feature: Shop\n\n  @unit\n  Scenario: Hold\n    Rests on: hold-payments\n    When a buyer pays\n    Then the payment is held until the buyer confirms\n\n  @unit @manual\n  Scenario: Refund\n    When a buyer asks for a refund\n    Then it is paid within 48 hours\n";

    /// What the shop has beside its feature: the state machine of an order.
    const MONO_SHOP_TOML: &str = "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid\", \"shipped!\"]\ntransitions = [\n  { event = \"pay\", from = \"placed\", to = \"paid\" },\n  { event = \"ship\", from = \"paid\", to = \"shipped\" },\n]\n";

    const MONO_SHOP_ADR: &str = "---\ntitle: Hold the payment until the buyer confirms\n---\n\nBuyers trust a shop that can give the money back.\n";

    const MONO_PAY: &str = "Feature: Pay\n\n  @unit\n  Scenario: Charge\n    When an order is paid\n    Then the card is charged once\n";

    /// Three components with hundreds of files, tests that cite across components, a mark with no
    /// space, one in a symlink, one in a binary file, one in production code and one naming nothing.
    pub fn monorepo(name: &str) -> PathBuf {
        let mut files: Vec<(String, String)> = vec![
            ("specs/probata.toml".into(), CHECKS.into()),
            ("specs/shop/shop.feature".into(), MONO_SHOP.into()),
            ("specs/shop/shop.toml".into(), MONO_SHOP_TOML.into()),
            ("specs/shop/adr/hold-payments.md".into(), MONO_SHOP_ADR.into()),
            ("specs/pay/pay.feature".into(), MONO_PAY.into()),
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
        std::fs::write(root.join("specs/shop/shop.toml"), MONO_SHOP_TOML.replace("verify = [\"unit\"]", "verify = [\"unit\", \"manual\"]")).unwrap();
        let edited = crate::load(&[root.join("specs")], &root);
        assert_ne!(event_hash(&edited.model.components["shop"].machines[0], "pay"), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_judgement_needs_a_unit_its_kind_applies_to() {
        let root = monorepo("judge-kinds");
        let ws = monorepo_model(&root);
        let cx = context(&ws.model, &root).unwrap();
        let args = |reference: &str, kind: &str| JudgeArgs { reference: reference.into(), kind: kind.into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: Some("w".into()), method: None, by: None, on: None, model: None };
        assert!(judge(&cx, &args("shop/nothing", "adequate")).unwrap_err().contains("is not a rule or an event"));
        assert!(judge(&cx, &args("shop/hold", "judged")).unwrap_err().contains("adequate, composition, or judgment"));
        assert!(judge(&cx, &args("shop/Order/pay", "adequate")).unwrap_err().contains("every automated method must pass"));
        assert!(judge(&cx, &args("shop/hold", "composition")).unwrap_err().contains("requires a parent rule"));
        let _ = std::fs::remove_dir_all(&root);
    }

    const JUDGED_METHODS: &str = "[method.look]\njudged = \"capture\"\n\n[method.read]\njudged = \"agent\"\n";

    const JUDGED: &str = "Feature: X\n\n  @look @read\n  Scenario: Badge\n    Criteria: The badge reads shipped\n    Evidence: shots/*.png\n    When an order ships\n    Then the badge says shipped\n";

    fn judgment_fingerprints(root: &Path) -> Vec<String> {
        let ws = crate::load(&[root.join("specs")], root);
        let cx = context(&ws.model, root).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        e.judgments.iter().map(|j| j.fingerprint.clone()).collect()
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment [unit]
    #[test]
    fn a_judgment_rests_on_its_meaning_criteria_judge_and_evidence() {
        let root = repo("judgment", &[("specs/probata.toml", JUDGED_METHODS), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n")), ("notes.txt", "n")]);
        let [look, read] = <[String; 2]>::try_from(judgment_fingerprints(&root)).unwrap();
        std::fs::write(root.join("notes.txt"), "changed").unwrap();
        assert_eq!(judgment_fingerprints(&root), [look.clone(), read.clone()]);
        std::fs::write(root.join("src/x.rs"), concat!("// ", "implements: x/badge\nfn x() { 1; }\n")).unwrap();
        let edited = judgment_fingerprints(&root);
        assert_eq!(edited[0], look, "a capture judge does not read the code");
        assert_ne!(edited[1], read, "an agent judge reads the code that implements the rule");
        let read = edited[1].clone();
        std::fs::write(root.join("shots/a.png"), "second").unwrap();
        let after = judgment_fingerprints(&root);
        assert_ne!(after[0], look);
        assert_eq!(after[1], read);
        std::fs::write(root.join("specs/x.feature"), JUDGED.replace("reads shipped", "reads sent")).unwrap();
        assert_ne!(judgment_fingerprints(&root)[0], after[0], "reads sent");
        std::fs::write(root.join("specs/x.feature"), JUDGED).unwrap();
        std::fs::write(root.join("specs/probata.toml"), JUDGED_METHODS.replace("judged = \"capture\"", "judged = \"capture\"\nby = \"person\"")).unwrap();
        assert_ne!(judgment_fingerprints(&root)[0], after[0], "by person");
        std::fs::write(root.join("specs/probata.toml"), JUDGED_METHODS).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let args = |method: &str, by: &str| JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some(method.into()), by: Some(by.into()), on: None, model: None };
        assert!(judge(&cx, &args("look", "person")).unwrap_err().contains("judged by agent"));
        let path = judge(&cx, &args("look", "agent")).unwrap().address.unwrap();
        let entry = ledger::read_judged(&path).unwrap();
        assert_eq!(entry.entries[0].evidence.len(), 1);
        assert!(entry.entries[0].evidence[0].starts_with("shots/a.png "));
        judge(&cx, &args("read", "agent")).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        assert!(e.items.is_empty() && e.review.is_none(), "{:?}", e.items);
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment [unit]
    #[test]
    fn a_judgment_is_recorded_at_the_fingerprint_of_the_files_as_they_are_when_it_is_recorded() {
        let root = repo("judge-now", &[("specs/probata.toml", JUDGED_METHODS), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
        let args = JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("look".into()), by: Some("agent".into()), on: None, model: None };
        let judged = |root: &Path| {
            let ws = crate::load(&[root.join("specs")], root);
            judge(&context(&ws.model, root).unwrap(), &args).unwrap().address.unwrap()
        };
        let path = judged(&root);
        let first = judgment_fingerprints(&root)[0].clone();
        std::fs::write(root.join("shots/a.png"), "second").unwrap();
        let second = judgment_fingerprints(&root)[0].clone();
        assert_ne!(first, second);
        assert_eq!(judged(&root), path);
        let entry = ledger::read_judged(&path).unwrap();
        let fingerprints: Vec<_> = entry.entries.iter().map(|e| e.fingerprint.as_str()).collect();
        assert_eq!(fingerprints, [second.as_str(), first.as_str()]);
        assert!(entry.entries.iter().all(|e| e.inputs.is_empty()), "what a judgment rests on stays in this clone");
        assert!(!ledger::rested_on(&ledger::store::open(&root).unwrap(), &path, &entry).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
    #[test]
    fn an_incomplete_verdict_in_a_judged_file_stops_the_command_that_reads_it() {
        let spec = "Feature: X\n\n  Rule: Parent\n\n    @unit\n    Scenario: Child\n      When a\n      Then b\n";
        let root = repo("incomplete-judged", &[("specs/probata.toml", "[method.unit]\n"), ("specs/x.feature", spec)]);
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let parent = find_rule(&ws.model, "x/parent").unwrap();
        let path = crate::reviews::composition(&cx, &ws.model.components["x"], parent).unwrap().path;
        crate::ledger::store::open(&root).unwrap().write("x/composition/parent.json", r#"{"format":1,"entries":[{"fingerprint":"f","verdict":"incomplete","evidence":[]}]}"#).unwrap();
        assert_eq!(path, ledger::address(&root, "x/composition/parent.json"));
        let refused = "`incomplete` is a verdict of a method check only";
        assert!(crate::reviews::composition(&cx, &ws.model.components["x"], parent).err().unwrap().ends_with(refused));
        let args = JudgeArgs { reference: "x/parent".into(), kind: "composition".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: Some("w".into()), method: None, by: None, on: None, model: None };
        assert!(judge(&cx, &args).unwrap_err().ends_with(refused));
        let _ = std::fs::remove_dir_all(&root);
    }

    const READ_METHOD: &str = "[method.read]\njudged = \"agent\"\n";

    const CODE_JUDGED: &str = "Feature: X\n\n  @read\n  Scenario: Safe\n    Criteria: Nothing is allowed\n    When a request arrives\n    Then it is refused\n";

    // spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-rests-on-the-code-it-reads [unit]
    #[test]
    fn a_code_judgment_rests_on_the_code_it_reads() {
        let linked = concat!("// ", "implements: x/safe\nfn allowed() -> bool { false }\n");
        let root = repo("code-judgment", &[
            ("specs/probata.toml", READ_METHOD),
            ("specs/x.feature", CODE_JUDGED),
            ("src/safe.rs", linked),
            ("src/other.rs", "fn other() {}\n"),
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
        assert!(read.iter().any(|l| l == "[read] code src/safe.rs"), "{read:?}");
        assert!(!read.iter().any(|l| l == "[read] code src/other.rs"), "{read:?}");
        std::fs::write(root.join("lib/z.rs"), "fn z() { 1; }\n").unwrap();
        std::fs::write(root.join("src/other.rs"), "fn other() { 1; }\n").unwrap();
        assert_eq!(judgment().0, before, "a file that implements nothing");
        std::fs::write(root.join("src/safe.rs"), linked.replace("false", "true")).unwrap();
        let implementation = judgment().0;
        assert_ne!(implementation, before, "the file that implements the rule");
        std::fs::write(root.join("src/other.rs"), concat!("// ", "implements: x\nfn other() { 2; }\n")).unwrap();
        let component = judgment().0;
        assert_ne!(component, implementation, "a file that implements the component");
        std::fs::write(root.join("src/other.rs"), concat!("// ", "implements: x\nfn other() { 3; }\n")).unwrap();
        assert_ne!(judgment().0, component);
        let _ = std::fs::remove_dir_all(&root);
    }

    const NO_CODE: &str = "Feature: Sample\n\n  @review\n  Scenario: Check\n    Criteria: the check is implemented\n    When starting\n    Then Inspect the code\n";

    const REVIEW_METHOD: &str = "[method.review]\njudged = \"agent\"\n";

    /// What validate lists for `sample/check`, and what judging it `met` answers.
    fn review_of_check(root: &Path) -> (Vec<(&'static str, Vec<String>)>, Result<PathBuf, String>) {
        let ws = crate::load(&[root.join("specs")], root);
        let cx = context(&ws.model, root).unwrap();
        cx.memoize_hashes();
        let listed = validate(&cx).unwrap().into_iter().filter(|i| i.subject == "sample/check")
            .map(|i| (i.state, i.read.into_iter().filter(|l| l.starts_with("[review] ")).collect())).collect();
        let args = JudgeArgs { reference: "sample/check".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "checked".into(), nearest_wrong: None, method: Some("review".into()), by: Some("agent".into()), on: None, model: None };
        (listed, judge(&context(&ws.model, root).unwrap(), &args).map(|j| j.address.unwrap()))
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-needs-code-to-read [unit]
    #[test]
    fn a_code_judgment_is_refused_once_the_file_it_reads_is_gone_from_disk() {
        let root = repo("code-gone", &[("specs/probata.toml", REVIEW_METHOD), ("specs/sample.feature", NO_CODE), ("src/file.rs", concat!("// ", "implements: sample/check\nfn check() {}\n"))]);
        let moved = root.with_extension("file.rs");
        std::fs::rename(root.join("src/file.rs"), &moved).unwrap();
        let why = "no code to read: no file says `implements:` this rule, its parent or its component";
        let (_, judged) = review_of_check(&root);
        assert_eq!(judged.unwrap_err(), format!("{why}: add it before judging"));
        assert!(ledger::read_text(&ledger::address(&root, "sample/methods/check/review.json")).unwrap().is_none(), "nothing is recorded");
        std::fs::rename(&moved, root.join("src/file.rs")).unwrap();
        review_of_check(&root).1.unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-needs-code-to-read [unit]
    #[test]
    fn a_code_judgment_is_refused_without_code_to_read() {
        let root = repo("no-code", &[("specs/probata.toml", REVIEW_METHOD), ("specs/sample.feature", NO_CODE)]);
        let ws = crate::load(&[root.join("specs")], &root);
        assert!(ws.diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{:?}", ws.diags);
        let why = "no code to read: no file says `implements:` this rule, its parent or its component";
        let (listed, judged) = review_of_check(&root);
        assert_eq!(listed, [("missing", vec![format!("[review] criterion: the check is implemented"), format!("[review] {why}")])]);
        assert_eq!(judged.unwrap_err(), format!("{why}: add it before judging"));
        std::fs::write(root.join("code.rs"), "fn check() {}\n").unwrap();
        stage(&root, &["add", "-A"]);
        assert_eq!(review_of_check(&root).1.unwrap_err(), format!("{why}: add it before judging"), "a file nothing links stays outside the review");
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets [unit]
    #[test]
    fn a_new_version_of_an_asset_reopens_the_rule() {
        let spec = JUDGED.replace("    Evidence:", "    Assets: design/*.png\n    Evidence:");
        let root = repo("assets", &[("specs/probata.toml", JUDGED_METHODS), ("specs/x.feature", &spec), ("shots/a.png", "shot"), ("design/badge.png", "v1"), ("design/notes.txt", "n"), ("src/x.rs", "fn x() {}\n")]);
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
        std::fs::write(root.join("specs/x.feature"), spec.replace("design/*.png", "design/*.jpg")).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let error = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).err().unwrap();
        assert_eq!(error, "asset `design/*.jpg` of x/badge matches no file");
        let _ = std::fs::remove_dir_all(&root);
    }

    const ON_DEMAND_PROJECT: &str = "[method.unit]\n\n[runner.unit]\npath = \"run.sh\"\n";

    const ON_DEMAND: &str = "Feature: X\n\n  @unit\n  Scenario: Pay\n    When a buyer pays\n    Then the payment is held\n";

    /// Every file below `root` but git's own, with its bytes.
    fn files_of(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path.file_name() != Some(".git".as_ref()) {
                        dirs.push(path);
                    }
                } else {
                    out.insert(path.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&path).unwrap());
                }
            }
        }
        out
    }

    // spec: verification/adequacy-is-judged-on-demand [unit]
    #[test]
    fn an_adequate_review_is_printed_never_recorded_and_never_waited_for() {
        let old = r#"{"format":1,"entries":[{"fingerprint":"f","verdict":"met","evidence":[]}]}"#;
        let root = repo("adequate-on-demand", &[
            ("specs/probata.toml", ON_DEMAND_PROJECT),
            ("specs/x.feature", ON_DEMAND),
            ("run.sh", "#!/bin/sh\n"),
            ("tests/pay.rs", concat!("// ", "spec: x/pay [unit]\n")),
            (".probata/ledger/x/adequate/pay.json", old),
        ]);
        let ws = crate::load(&[root.join("specs")], &root);
        let args = JudgeArgs { reference: "x/pay".into(), kind: "adequate".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: Some("w".into()), method: None, by: None, on: None, model: None };
        let cx = context(&ws.model, &root).unwrap();
        assert!(judge(&cx, &args).unwrap_err().contains("every automated method must pass"), "refused before the check passes");
        let pay = find_rule(&ws.model, "x/pay").unwrap();
        let evaluation = crate::methods::evaluate(&cx, &ws.model.components["x"], pay).unwrap();
        evaluation.pass(&cx);
        crate::methods::settle(&cx, None).unwrap();

        let cx = context(&ws.model, &root).unwrap();
        assert!(validate(&cx).unwrap().is_empty(), "a passed check leaves nothing to judge");
        let row = status(&cx).unwrap().into_iter().find(|r| r.reference == "x/pay").unwrap();
        assert_eq!((row.state, row.by), (State::Passed, vec!["unit".to_string()]));
        let before = files_of(&root);
        for verdict in ["met", "unmet"] {
            let judged = judge(&cx, &JudgeArgs { verdict: verdict.into(), ..args_clone(&args) }).unwrap();
            assert_eq!((judged.verdict.as_str(), judged.recorded.as_ref()), (verdict, None));
            let review = crate::methods::evaluate(&cx, &ws.model.components["x"], pay).unwrap().review.unwrap();
            assert_eq!((judged.fingerprint, judged.read), review);
        }
        assert_eq!(files_of(&root), before, "nothing is written: no ledger entry, no local record");
        assert!(validate(&cx).unwrap().is_empty());

        assert_eq!(ledger::retire_adequate(&root).unwrap(), ["refs/probata/ledger:x/adequate"]);
        assert!(ledger::read_text(&ledger::address(&root, "x/adequate/pay.json")).unwrap().is_none());
        assert!(ledger::read_text(&ledger::address(&root, &ledger::lines::key("x"))).unwrap().is_some());
        assert!(ledger::retire_adequate(&root).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn args_clone(a: &JudgeArgs) -> JudgeArgs {
        JudgeArgs { reference: a.reference.clone(), kind: a.kind.clone(), verdict: a.verdict.clone(), reasoning: a.reasoning.clone(), nearest_wrong: a.nearest_wrong.clone(), method: a.method.clone(), by: a.by.clone(), on: a.on.clone(), model: a.model.clone() }
    }

    const DESIGN: &str = "# Design\n\n## States\n<!-- implements: x/badge -->\nstates v1\n\n## Costs\ncosts v1\n";

    fn design_repo(name: &str, design: &str) -> PathBuf {
        repo(name, &[("specs/probata.toml", JUDGED_METHODS), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("docs/design.md", design)])
    }

    fn read_fingerprint(root: &Path) -> String {
        judgment_fingerprints(root)[1].clone()
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section [unit]
    #[test]
    fn a_mark_in_a_section_reopens_only_when_that_section_changes() {
        let root = design_repo("section-mark", DESIGN);
        let before = read_fingerprint(&root);
        std::fs::write(root.join("docs/design.md"), DESIGN.replace("costs v1", "costs v2")).unwrap();
        assert_eq!(read_fingerprint(&root), before, "another section of the document changed");
        std::fs::write(root.join("docs/design.md"), DESIGN.replace("states v1", "states v2")).unwrap();
        assert_ne!(read_fingerprint(&root), before, "the marked section changed");
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section [unit]
    #[test]
    fn a_section_is_named_by_its_titles_in_the_inputs_of_the_fingerprint() {
        let root = design_repo("section-name", DESIGN);
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        assert_eq!(cx.implementations["x/badge"].iter().collect::<Vec<_>>(), ["docs/design.md#Design > States"]);
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        assert!(e.judgments[1].inputs.iter().any(|i| i.role == "code" && i.id == "docs/design.md#Design > States"), "{:?}", e.judgments[1].inputs);
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-before-the-first-heading-binds-the-whole-file [unit]
    #[test]
    fn a_mark_before_the_first_heading_reopens_when_any_part_of_the_file_changes() {
        let whole = format!("<!-- implements: x/badge -->\n{}", DESIGN.replace("<!-- implements: x/badge -->\n", ""));
        let root = design_repo("whole-file-mark", &whole);
        let before = read_fingerprint(&root);
        std::fs::write(root.join("docs/design.md"), whole.replace("costs v1", "costs v2")).unwrap();
        assert_ne!(read_fingerprint(&root), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section [unit]
    #[test]
    fn a_mark_in_a_code_file_still_binds_the_whole_file() {
        let root = repo("code-mark", &[("specs/probata.toml", JUDGED_METHODS), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn a() {}\n# not a section\nfn b() {}\n"))]);
        let before = read_fingerprint(&root);
        std::fs::write(root.join("src/x.rs"), concat!("// ", "implements: x/badge\nfn a() {}\n# not a section\nfn b() { 1; }\n")).unwrap();
        assert_ne!(read_fingerprint(&root), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    const WITH_INSTRUCTIONS: &str = "[method.look]\njudged = \"capture\"\n\n[method.read]\njudged = \"agent\"\ninstructions = \"docs/judge.md\"\n";

    // spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/instructions-are-part-of-the-fingerprint [unit]
    #[test]
    fn a_judgment_reopens_when_its_instructions_change() {
        let root = repo("instructions", &[("specs/probata.toml", WITH_INSTRUCTIONS), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("docs/judge.md", "read the code"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
        let [look, read] = <[String; 2]>::try_from(judgment_fingerprints(&root)).unwrap();
        std::fs::write(root.join("docs/judge.md"), "read the code twice").unwrap();
        let edited = judgment_fingerprints(&root);
        assert_eq!(edited[0], look, "a method without instructions is not affected");
        assert_ne!(edited[1], read);
        std::fs::remove_file(root.join("docs/judge.md")).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        assert!(e.judgments[1].missing.as_deref().is_some_and(|m| m.contains("docs/judge.md")), "{:?}", e.judgments[1].missing);
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/instructions-are-part-of-the-fingerprint [unit]
    #[test]
    fn a_method_without_instructions_fingerprints_as_it_always_did() {
        let files = |methods: &'static str| repo("no-instructions", &[("specs/probata.toml", methods), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("docs/judge.md", "unread"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
        let without = judgment_fingerprints(&files(JUDGED_METHODS));
        assert_eq!(without, judgment_fingerprints(&files(JUDGED_METHODS)));
        assert_ne!(without[1], judgment_fingerprints(&files(WITH_INSTRUCTIONS))[1]);
    }

    // spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/the-model-that-judged-is-kept-not-fingerprinted [unit]
    #[test]
    fn the_model_that_judged_is_kept_and_changing_it_reopens_nothing() {
        let root = repo("model", &[("specs/probata.toml", JUDGED_METHODS), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
        let before = judgment_fingerprints(&root);
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let args = |model: &str| JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("read".into()), by: Some("agent".into()), on: None, model: Some(model.into()) };
        let path = judge(&cx, &args("model-a")).unwrap().address.unwrap();
        assert_eq!(ledger::read_judged(&path).unwrap().entries[0].model.as_deref(), Some("model-a"));
        assert_eq!(judgment_fingerprints(&root), before);
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
        assert!(e.items.iter().all(|i| i.method.as_deref() != Some("read")), "{:?}", e.items);
        judge(&cx, &args("model-b")).unwrap();
        assert_eq!(judgment_fingerprints(&root), before);
        assert_eq!(ledger::read_judged(&path).unwrap().entries.len(), 1, "the same fingerprint, so the same judgment");
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/the-model-that-judged-is-kept-not-fingerprinted [unit]
    #[test]
    fn an_entry_recorded_without_a_model_still_reads() {
        let old = r#"{"fingerprint":"f","verdict":"met","evidence":[]}"#;
        assert_eq!(serde_json::from_str::<Judgement>(old).unwrap().model, None);
    }

    const RULES: usize = 12;

    fn history_feature() -> String {
        let scenarios: String = (1..=RULES).map(|i| format!("\n  @read\n  Scenario: Rule {i}\n    Criteria: Reads section {i}\n    When a caller asks\n    Then nothing is allowed\n")).collect();
        format!("Feature: X\n{scenarios}")
    }

    /// A design document of `RULES` sections, each implementing one rule; its marks sit under their
    /// headings, or all before the first heading.
    fn history_document(by_section: bool, edited: &[usize]) -> String {
        let mark = |i: usize| format!("<!-- implements: x/rule-{i} -->\n");
        let top: String = if by_section { String::new() } else { (1..=RULES).map(mark).collect() };
        let sections: String = (1..=RULES)
            .map(|i| {
                let marked = if by_section { mark(i) } else { String::new() };
                let edit = if edited.contains(&i) { " edited" } else { "" };
                format!("## Section {i}\n{marked}Text of section {i}{edit}.\n\n")
            })
            .collect();
        format!("{top}# Design\n\n{sections}")
    }

    fn history_reopened(by_section: bool) -> usize {
        let name = if by_section { "history-sections" } else { "history-file" };
        let root = repo(name, &[("specs/probata.toml", JUDGED_METHODS), ("specs/x.feature", &history_feature()), ("docs/design.md", &history_document(by_section, &[]))]);
        let fingerprints = |root: &Path| -> Vec<String> {
            let ws = crate::load(&[root.join("specs")], root);
            let cx = context(&ws.model, root).unwrap();
            (1..=RULES).map(|i| {
                let rule = find_rule(&ws.model, &format!("x/rule-{i}")).unwrap();
                crate::methods::evaluate(&cx, &ws.model.components["x"], rule).unwrap().judgments[0].fingerprint.clone()
            }).collect()
        };
        let validated = fingerprints(&root);
        // Two small changes, each validated on its own branch, merged into one tree.
        std::fs::write(root.join("docs/design.md"), history_document(by_section, &[1])).unwrap();
        let first = fingerprints(&root).iter().zip(&validated).filter(|(a, b)| a != b).count();
        std::fs::write(root.join("docs/design.md"), history_document(by_section, &[1, 2])).unwrap();
        let merged = fingerprints(&root).iter().zip(&validated).filter(|(a, b)| a != b).count();
        eprintln!("{}: the first change reopens {first} validations, the merge of both {merged}", if by_section { "marks by section" } else { "marks on the whole file" });
        let _ = std::fs::remove_dir_all(&root);
        merged
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section [unit]
    #[test]
    fn merging_two_small_changes_to_a_document_reopens_only_the_sections_they_touch() {
        assert_eq!(history_reopened(false), RULES, "a document bound whole reopens every rule that cites it");
        assert_eq!(history_reopened(true), 2, "a document bound by section reopens the two rules of the sections that changed");
    }
}
