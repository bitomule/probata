// implements: runtime
//! Verification, without declaring what to run:
//!
//! - What a test proves is a **unit**: a rule, or an event of a state machine. A rule lists the
//!   methods that prove it (a `@unit` tag), and a machine lists those of its events.
//! - A test cites the unit and the method it proves (`spec: component/rule`). The runner of
//!   that method knows how to run it and read whether it passed. `probata validate` runs the pending
//!   checks and writes a pass per check at its fingerprint. Nobody types "pass".
//! - Whether passing checks really check a unit is an **adequate** review, made on demand for one
//!   unit with `probata judge --kind adequate`: it prints its verdict and records nothing.
//! - A parent rule is proven by its children, and by its own tests when it promises something itself.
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

/// What proves a unit: a rule, or its machine for an event.
fn unit_methods<'a>(model: &'a Model, reference: &str) -> Option<Vec<&'a str>> {
    if let Some(r) = find_rule(model, reference) {
        return r.methods().map(|m| m.collect());
    }
    find_event(model, reference).map(|(_, m, _)| m.methods().collect())
}

/// What runs the tests of a unit.
pub(crate) fn unit_runner<'a>(model: &'a Model, reference: &str) -> Option<&'a str> {
    match find_rule(model, reference) {
        Some(r) => r.runner.as_deref(),
        None => find_event(model, reference).and_then(|(_, m, _)| m.runner.as_deref()),
    }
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
    /// Unit → the documents that cite it, or their sections: a `spec:` mark of a Markdown file.
    pub documents: crate::impact::Index,
    /// Reference → the file and line of every `spec:` mark of a test that cites it, whatever its method: the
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
    /// What a complete run passes at (`content`).
    content: OnceLock<Result<String, String>>,
    runs: OnceLock<Result<crate::methods::runs::Runs, String>>,
    ledger: OnceLock<Result<Arc<ledger::store::Store>, String>>,
    /// The folder where the extensions of this verification pass share their results.
    pub pass: Mutex<Option<PathBuf>>,
}

/// The hash of a file, when it is known without reading it.
type Known = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The counted files and their marks (`survey::of`).
pub fn context<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    context_of(model, root, Arc::new(crate::survey::of(root)?))
}

pub(crate) fn context_of<'a>(model: &'a Model, root: &Path, survey: Arc<crate::survey::Survey>) -> Result<Context<'a>, String> {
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
            documents: Default::default(),
            mark_lines: BTreeMap::new(),
            hashes: Mutex::new(None),
            known: Arc::new(|_: &str| None),
            survey: None,
            plans: Default::default(),
            content: OnceLock::new(),
            runs: OnceLock::new(),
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
                continue;
            }
            if m.method.is_some() && !model.before {
                return Err(format!("{file}:{}: {}", m.line, coverage::bracketed(&m)));
            }
            if !coverage::resolves(model, &m.reference) {
                continue;
            }
            if crate::sections::is_markdown(file) && !model.before {
                cx.marks.entry(file.into()).or_default().insert(m.reference.clone());
                cx.documents.entry(m.reference).or_default().insert(noted.bound(file));
            } else {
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

    /// Takes `content` as what a complete run passes at: the files are not those on disk.
    pub(crate) fn with_content(self, content: String) -> Self {
        let _ = self.content.set(Ok(content));
        self
    }

    fn add_mark(&mut self, m: &coverage::Mark) {
        let method = match (self.model.before, unit_methods(self.model, &m.reference)) {
            (true, Some(methods)) => match m.method.as_ref().filter(|name| methods.contains(&name.as_str())) {
                Some(method) => Some(method.clone()),
                None => return,
            },
            (true, None) => None,
            (false, _) => unit_runner(self.model, &m.reference).map(str::to_string),
        };
        if let Some(method) = method {
            let locations = self.method_links.entry(m.reference.clone()).or_default().entry(method).or_default();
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

    /// What a complete run of the tests passes at.
    pub(crate) fn content(&self) -> Result<String, String> {
        self.content.get_or_init(|| crate::content::of(&self.root)).clone()
    }

    /// The runs that prove the rules with a test, as the ledger and this clone hold them.
    pub(crate) fn runs(&self) -> Result<&crate::methods::runs::Runs, String> {
        use crate::methods::runs::{Runs, tests_of};
        self.runs.get_or_init(|| Runs::of(self, &tests_of(self, |_| true))).as_ref().map_err(String::clone)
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
    /// adequate or judgment.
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
        return Err("name the nearest wrong behaviour with --nearest-wrong".into());
    }
    if a.on.is_some() && a.kind != "judgment" {
        return Err("--on names the rule a convention is judged on: it goes with --method".into());
    }
    let comp = reference.split_once('/').unwrap().0;
    let mut evidence = vec![];
    let mut inputs = vec![];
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
            inputs = j.inputs.to_vec();
            (Some(j.path), j.fingerprint, j.read)
        }
        "adequate" => {
            let evaluation = match (rule, event) {
                (Some(r), _) if r.methods().is_some() => crate::methods::evaluate(cx, &cx.model.components[comp], r)?,
                (Some(_), _) => return Err(format!("`{reference}` lists no methods: its children prove it, judge one of them")),
                (None, Some((c, m, e))) => crate::methods::evaluate_event(cx, c, m, e)?,
                (None, None) => unreachable!(),
            };
            if rule.is_some_and(crate::conventions::is_convention) {
                return Err(format!("`{reference}` is a convention: its checks run on the rules that follow it, so judge the adequacy of their tests"));
            }
            let review = evaluation.review.ok_or("every test must pass before an adequate review")?;
            (None, review.0, review.1)
        }
        k => return Err(format!("`{k}` is not a kind of judgement: adequate, or judgment with --method")),
    };
    let judged = Judged { reference: reference.into(), kind: a.kind.clone(), verdict: a.verdict.clone(), fingerprint: fingerprint.clone(), read: read.clone(), on: a.on.clone(), recorded: path.as_deref().map(ledger::shown), address: path.clone() };
    let Some(path) = path else { return Ok(judged) };
    let mut entry = ledger::read_judged(&path)?;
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
        "reasoning": a.reasoning, "nearest_wrong": a.nearest_wrong, "read": read,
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
        return mine.into_iter().next().ok_or_else(|| format!("`{reference}` has no `{method}` judgment"));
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
    /// What verifies it: its methods, and for a parent its children.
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
        return r.methods().map(|_| crate::methods::evaluate(cx, c, r)).transpose();
    }
    find_event(cx.model, reference).map(|(c, m, e)| crate::methods::evaluate_event(cx, c, m, e)).transpose()
}

/// `evaluation`, whatever its runs gave: every test they can run waits.
pub(crate) fn evaluation_waiting(cx: &Context, c: &Component, reference: &str) -> Result<Option<crate::methods::Evaluation>, String> {
    if let Some(r) = find_rule(cx.model, reference) {
        return r.methods().map(|_| crate::methods::evaluate_waiting(cx, c, r)).transpose();
    }
    find_event(cx.model, reference).map(|(c, m, e)| crate::methods::evaluate_event_waiting(cx, c, m, e)).transpose()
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
    add_children(cx, &mut out);
    if nested {out.retain(|row| keep(&row.reference));}
    Ok(out)
}

/// Gives each parent rule the worst state of its own checks and its children.
fn add_children(cx: &Context, rows: &mut [RuleStatus]) {
    let index: BTreeMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, x)| (x.reference.clone(), i))
        .collect();
    for c in cx.model.components.values() {
        for r in c.rules.iter().rev().filter(|x| x.has_children) {
            let id = format!("{}/{}", c.id, r.id);
            let Some(&i) = index.get(&id) else { continue };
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
    /// run, untested, unrun, test, manual or judgment.
    pub kind: &'static str,
    /// A unit: `component/rule` or `component/Machine/event`. For a run, `complete` or its runner.
    pub subject: String,
    /// missing, stale, unmet or advice.
    pub state: &'static str,
    /// The spec and the files to read. For a run, the tests that failed.
    pub read: Vec<String>,
    /// For a stale item, what changed since it was recorded: `added|removed|changed <role> <id>`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// For a check of a convention, the rule it is checked on: one that rests on the decision the
    /// convention applies to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
}

/// Every item that is not valid. Never runs anything.
///
/// - `run`: the complete run of the tests, or the run of a runner that declares `inputs`, not green at the
///   present content: `probata validate`. The rules that only wait for it are not listed.
/// - `test`: a test that failed in it, or that cannot run.
/// - `untested`: a method of a unit that no test cites. Its author writes the test.
/// - `unrun`: a cited method with no runner installed.
/// - `manual`: a reminder for a person; it never blocks.
/// - `judgment`: a judgement to make: `probata judge`.
pub fn validate(cx: &Context) -> Result<Vec<Item>, String> {
    Ok(cx.runs()?.listed(waiting_where(cx, |_| true)?))
}

/// The items of the components `keep` accepts, by id, whatever the runs gave: every test they can run waits.
pub(crate) fn waiting_where(cx: &Context, keep: impl Fn(&str) -> bool) -> Result<Vec<Item>, String> {
    let units: Vec<_> = units(cx.model).into_iter().filter(|(c, _)| keep(&c.id)).collect();
    let listed = crate::parallel::map(&units, |(c, reference)| -> Result<Vec<Item>, String> {
        Ok(evaluation_waiting(cx, c, reference)?.map(|e| e.items).unwrap_or_default())
    });
    Ok(listed.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
}

fn no_inputs(inputs: &Arc<Vec<ledger::Input>>) -> bool {
    inputs.is_empty()
}

fn listed_inputs<S: serde::Serializer>(inputs: &Arc<Vec<ledger::Input>>, serializer: S) -> Result<S::Ok, S::Error> {
    inputs.as_slice().serialize(serializer)
}

/// One check of the project, valid or not.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    /// A unit: `component/rule` or `component/Machine/event`. For a run, `complete` or its runner.
    pub subject: String,
    /// The method that proves the unit; none for the complete run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// A kind of [`Item`].
    pub kind: &'static str,
    /// valid, a state of [`Item`], or waiting: a test that is not proved until its run, which is listed,
    /// is green.
    pub state: &'static str,
    /// What its result is recorded at, for a test the content of the run that proves it; none while nothing
    /// can be recorded: no test, no runner, a missing evidence file or asset, a manual reminder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// What the fingerprint rests on: the files read, the rule and how it is judged. Empty for a test and for
    /// the complete run, which rest on the whole content.
    #[serde(skip_serializing_if = "no_inputs", serialize_with = "listed_inputs")]
    pub inputs: Arc<Vec<ledger::Input>>,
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

/// Every run, test and judgment of the project, in the order `validate` lists those that are not valid. Never
/// runs anything.
pub fn checks(cx: &Context) -> Result<Vec<Check>, String> {
    let remote = cx.ledger()?.remote()?;
    let runs = cx.runs()?;
    let of_runs = runs.0.iter().map(|run| {
        let item = run.item();
        Check {
            subject: item.subject,
            method: item.method,
            kind: item.kind,
            state: item.state,
            fingerprint: Some(run.content.clone()),
            inputs: run.inputs.clone(),
            shared: remote.as_ref().map(|files| ledger::runs::holds(files, run.runner.as_deref(), &run.content)),
            by: None,
            evidence: vec![],
            read: item.read,
            changed: item.changed,
            on: None,
        }
    });
    let units = units(cx.model);
    let listed = crate::parallel::map(&units, |(c, subject)| -> Result<Vec<Check>, String> {
        Ok(evaluation(cx, c, subject)?.map(|e| e.listed(runs, remote.as_ref())).unwrap_or_default())
    });
    Ok(of_runs.chain(listed.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().flatten()).collect())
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
        let ok = crate::process::output(Command::new("git").arg("-C").arg(root).args(args)).unwrap().status.success();
        assert!(ok, "git {args:?}");
    }

    /// The project file of the monorepo: its two methods.
    const CHECKS: &str = "[runner.unit]\n\n";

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
            ("src/pay/cites.rs".into(), concat!("// ", "spec: shop/hold\nfn cites() {}\n").into()),
            ("app/routes.rs".into(), "routes\n".into()),
            ("tests/hold_test.rs".into(), concat!("// ", "spec: shop/hold\n").into()),
            ("tests/refund_test.rs".into(), concat!("# ", "spec: shop/refund\n// ", "spec: pay/charge\n").into()),
            ("tests/tight_test.rs".into(), concat!("//", "spec:pay/charge\n").into()),
            ("tests/order_test.rs".into(), concat!("// ", "spec: shop/Order/pay\n").into()),
            ("tests/unknown_test.rs".into(), concat!("// ", "spec: nobody/rule\n").into()),
            ("data.bin".into(), concat!("// ", "spec: shop/hold\n\0").into()),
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

    // spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/machine-events-are-checks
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
        assert!(judge(&cx, &args("shop/hold", "judged")).unwrap_err().contains("adequate, or judgment"));
        assert!(judge(&cx, &args("shop/Order/pay", "adequate")).unwrap_err().contains("every test must pass"));
        assert!(judge(&cx, &args("shop/hold", "composition")).unwrap_err().contains("is not a kind of judgement"));
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: ledger/every-program-that-links-probata-reads-the-same-ledger
    #[test]
    fn an_incomplete_verdict_in_a_judged_file_is_never_met_and_stops_judge() {
        let spec = "Feature: X\n\n  @agent\n  Scenario: Wording\n    Criteria: it is clear\n    When a\n    Then b\n";
        let code = concat!("// ", "implements: x/wording\n");
        let root = repo("incomplete-judged", &[("specs/probata.toml", ""), ("specs/x.feature", spec), ("src/x.rs", code)]);
        crate::ledger::store::open(&root).unwrap().write("x/methods/wording/agent.json", r#"{"format":1,"entries":[{"fingerprint":"f","verdict":"incomplete","evidence":[]}]}"#).unwrap();
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let args = JudgeArgs { reference: "x/wording".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("agent".into()), by: Some("agent".into()), on: None, model: None };
        assert!(judge(&cx, &args).unwrap_err().ends_with("`incomplete` is a verdict of a method check only"));
        assert!(validate(&cx).unwrap().iter().any(|i| i.subject == "x/wording"), "it is never taken for a pass");
        let _ = std::fs::remove_dir_all(&root);
    }

    const ON_DEMAND_PROJECT: &str = "[runner.unit]\npath = \"run.sh\"\n";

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

    // spec: verification/adequacy-is-judged-on-demand
    #[test]
    fn an_adequate_review_is_printed_never_recorded_and_never_waited_for() {
        let old = r#"{"format":1,"entries":[{"fingerprint":"f","verdict":"met","evidence":[]}]}"#;
        let root = repo("adequate-on-demand", &[
            ("specs/probata.toml", ON_DEMAND_PROJECT),
            ("specs/x.feature", ON_DEMAND),
            ("run.sh", "#!/bin/sh\n"),
            ("tests/pay.rs", concat!("// ", "spec: x/pay\n")),
            (".probata/ledger/x/adequate/pay.json", old),
        ]);
        let ws = crate::load(&[root.join("specs")], &root);
        let args = JudgeArgs { reference: "x/pay".into(), kind: "adequate".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: Some("w".into()), method: None, by: None, on: None, model: None };
        let cx = context(&ws.model, &root).unwrap();
        assert!(judge(&cx, &args).unwrap_err().contains("every test must pass"), "refused before the check passes");
        let pay = find_rule(&ws.model, "x/pay").unwrap();
        crate::methods::runs::pass_all(&cx);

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
        assert!(store_keys(&root).iter().any(|k| ledger::runs::is_key(k)), "the run is still recorded");
        assert!(ledger::retire_adequate(&root).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn store_keys(root: &Path) -> std::collections::BTreeSet<String> {
        ledger::store::open(root).unwrap().keys().unwrap().into_iter().collect()
    }

    fn args_clone(a: &JudgeArgs) -> JudgeArgs {
        JudgeArgs { reference: a.reference.clone(), kind: a.kind.clone(), verdict: a.verdict.clone(), reasoning: a.reasoning.clone(), nearest_wrong: a.nearest_wrong.clone(), method: a.method.clone(), by: a.by.clone(), on: a.on.clone(), model: a.model.clone() }
    }
}
