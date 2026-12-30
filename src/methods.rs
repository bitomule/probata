// implements: verification
//! Project methods. Evaluation is local. Only verify invokes the method executables.
//! A check is one (rule, method) pair. A task may cover several checks. Adequacy, whether a
//! rule's linked tests really check it, is judged on demand over their union and never recorded.
use crate::coverage::path_matches;
use crate::process;
use crate::ledger::{self, Inputs, JudgedEntry, Judgement, targets::Target};
use crate::model::{Component, Machine, Model, Rule, RunnerDecl};
use crate::verify::{self, Context, FileRun, Item, MISSING, RuleStatus, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) mod carry;
pub(crate) mod component;
pub mod report;
pub mod package;

const PROTOCOL: &str = "probata.methods/1";
pub fn digest(v: Value) -> String {
    digest_of(&crate::canonical::json(&v))
}

/// The digest of a text already canonical.
pub(crate) fn digest_of(canonical: &str) -> String {
    blake3::hash(canonical.as_bytes()).to_hex()[..32].to_string()
}

fn relative(p: &str) -> bool {
    p.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Whether `p` is a path or a glob below the root of the project.
pub(crate) fn is_project_path(p: &str) -> bool {
    relative(p.trim_end_matches('/')) && !p.starts_with('/')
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

/// How long the tests of a runner that does not say may take.
pub(crate) const DEFAULT_TIMEOUT: Duration = process::RUN;

/// The settings of a runner that mean something to Probata; any other is part of its config as written.
/// The capability of the package that runs tests through Bazel.
const BAZEL_TEST: &str = "bazel/test";

pub const RUNNER_SETTINGS: &[&str] = &["inputs", "selectors", "timeout", "hang"];

fn limits(d: &RunnerDecl) -> Result<Limits, String> {
    let config = crate::rules::props_json(&d.settings);
    Ok(Limits {
        timeout: duration(config.get("timeout").cloned(), "timeout", DEFAULT_TIMEOUT)?,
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
        .any(|p| !is_project_path(p))
    {
        return Err("inputs must be relative to the project root".into());
    }
    obj.remove("hang");
    let timeout = duration(obj.remove("timeout"), "timeout", process::RUN)?;
    Ok((config, inputs, timeout))
}

pub fn check_runner(model: &Model, d: &RunnerDecl) -> Result<(), String> {
    if model.before && (!model.methods.contains_key(&d.name) || d.name == "manual") {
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
    /// A check of a convention: the convention and the decision it applies to.
    #[serde(skip_serializing_if = "Option::is_none")]
    convention: Option<ConventionWire>,
    /// A check of a convention: the rule it is checked on, its tests (each mark that cites it, with
    /// its line) and its code (the files that say `implements:` it, a parent or its component).
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<SubjectWire>,
    /// The state of its component, or, for a check of a convention, its own fingerprint.
    #[serde(skip)]
    fp: String,
    /// The ledger file of a check of a convention; for any other, the one earlier versions recorded
    /// it in.
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    inputs: Arc<BTreeSet<String>>,
    /// What its fingerprint rests on.
    #[serde(skip)]
    fingerprint_inputs: Arc<Vec<ledger::Input>>,
    /// The fingerprint an earlier version recorded its result at, while that result still counts.
    #[serde(skip)]
    carried: Option<String>,
    /// For a check of a convention, the rule it is checked on.
    #[serde(skip)]
    on: Option<String>,
}

#[derive(Serialize, Clone)]
struct ConventionWire {
    rule: String,
    applies_to: String,
}

#[derive(Serialize, Clone)]
struct SubjectWire {
    rule: String,
    tests: Vec<Link>,
    code: Vec<String>,
}

fn read_entry(cx: &Context, path: &Path) -> Result<JudgedEntry, String> {
    let Some(text) = ledger::read_text_in(cx.ledger()?, path)? else {
        return Ok(JudgedEntry::default());
    };
    let entry: JudgedEntry = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", ledger::shown(path)))?;
    if ledger::check(&entry).is_err() {
        return Err(format!("invalid method ledger: {}", ledger::shown(path)));
    }
    Ok(entry)
}

fn state(entry: &JudgedEntry, fp: &str) -> &'static str {
    match entry.entries.iter().find(|j| j.fingerprint == fp).map(|j| j.verdict.as_str()) {
        Some("met") => "valid",
        Some("unmet") => "unmet",
        Some(_) => "incomplete",
        None if entry.entries.is_empty() => "missing",
        None => "stale",
    }
}

/// What a stale check says changed when this clone never recorded it.
const UNKNOWN: &str = "recorded without what it rested on: another clone, or an earlier version, recorded it";

/// The state of a check at a fingerprint, and what changed since the last recorded result when it
/// is stale.
fn state_of(cx: &Context, path: &Path, fp: &str, now: &Inputs) -> Result<(&'static str, Vec<String>), String> {
    let entry = read_entry(cx, path)?;
    let s = state(&entry, fp);
    if s != "stale" {
        return Ok((s, vec![]));
    }
    let stored = ledger::rested_on(cx.ledger()?, path, &entry)?;
    Ok((s, if stored.is_empty() { vec![UNKNOWN.into()] } else { ledger::changes(&stored, &now.list()) }))
}

/// The boundaries of the components a component depends on: a change there reopens its checks
/// through the boundary and its contract file, not through the other component's code.
fn contracts<'a>(cx: &Context<'a>, c: &Component) -> Vec<(&'a str, &'a crate::model::Boundary)> {
    c.depends.iter().filter_map(|d| cx.model.components.get_key_value(&d.component))
        .flat_map(|(id, dep)| dep.boundaries.iter().map(move |b| (id.as_str(), b))).collect()
}

pub struct Evaluation {
    pub items: Vec<Item>,
    pub status: RuleStatus,
    /// The fingerprint of an on-demand adequacy review and what it reads, once every automated
    /// method passes. Never recorded in the ledger.
    pub review: Option<(String, Vec<String>)>,
    /// What the adequacy review's fingerprint rests on.
    pub review_inputs: Vec<ledger::Input>,
    pub judgments: Vec<Judgment>,
    checks: Vec<(String, Check, bool)>,
    /// For a convention, each check of an automated method, in order: the method and the rule it is
    /// on (none when no rule rests on the convention's decision).
    conventions: Vec<(String, Option<String>)>,
}

impl Evaluation {
    /// State of a single declared method.
    pub fn method_state(&self, method: &str) -> &'static str {
        self.items.iter().find(|i| i.method.as_deref() == Some(method)).map_or("valid", |i| i.state)
    }

    /// Every check of the unit, one per method in the order the unit lists them, as `remote`, the
    /// remote's ledger, holds them.
    pub fn listed(&self, remote: Option<&ledger::store::Remote>) -> Vec<verify::Check> {
        let mut rows: Vec<(&String, Option<&String>)> = vec![];
        for method in &self.status.by {
            let on: Vec<_> = self.conventions.iter().filter(|(m, _)| m == method).collect();
            if on.is_empty() {
                rows.push((method, None));
            }
            rows.extend(on.into_iter().map(|(m, o)| (m, o.as_ref())));
        }
        rows.into_iter().map(|(method, on)| {
            let item = self.items.iter().find(|i| i.method.as_ref() == Some(method) && i.on.as_ref() == on);
            let judgment = self.judgments.iter().find(|j| j.method == *method && j.on.as_ref() == on);
            let check = self.checks.iter().find(|(m, c, _)| m == method && c.on.as_ref() == on).map(|(_, check, _)| check);
            let recorded = match judgment {
                Some(j) => j.missing.is_none().then_some((&j.path, &j.fingerprint, &j.inputs)),
                None => check.map(|c| (&c.path, &c.fp, &c.fingerprint_inputs)),
            };
            let links = || check.iter().flat_map(|c| &c.links).map(|l| format!("{}:{}", l.file, l.line)).collect();
            verify::Check {
                subject: self.status.reference.clone(),
                method: Some(method.clone()),
                kind: item.map_or(if judgment.is_some() { "judgment" } else { "test" }, |i| i.kind),
                state: item.map_or("valid", |i| i.state),
                fingerprint: recorded.map(|(_, fingerprint, _)| fingerprint.clone()),
                inputs: recorded.map(|(_, _, inputs)| inputs.clone()).unwrap_or_default(),
                shared: recorded.zip(remote).map(|((path, fingerprint, _), files)| match check.filter(|c| c.on.is_none()) {
                    Some(c) => component::shared(files, c),
                    None => ledger::holds(files, path, fingerprint),
                }),
                by: judgment.map(|j| j.by.clone()),
                evidence: judgment.iter().flat_map(|j| j.evidence.keys().cloned()).collect(),
                read: item.map(|i| i.read.clone()).or_else(|| judgment.map(|j| j.read.clone())).unwrap_or_else(links),
                changed: item.map(|i| i.changed.clone()).unwrap_or_default(),
                on: on.cloned(),
            }
        }).collect()
    }

    /// For a convention, the state of each check of an automated method, by the rule it is on.
    pub fn convention_states(&self) -> Vec<verify::ConventionState> {
        self.conventions.iter().map(|(method, on)| {
            let item = self.items.iter().find(|i| i.method.as_ref() == Some(method) && i.on == *on);
            verify::ConventionState { method: method.clone(), on: on.clone(), state: item.map_or(State::Passed, |i| item_state(i.state)) }
        }).collect()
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

    /// Records a pass of each check.
    #[cfg(test)]
    pub fn pass(&self, cx: &Context) {
        for (_, check, _) in &self.checks {
            record(cx, check, "met", vec![]).unwrap();
        }
    }

    /// Records a failure of each check.
    #[cfg(test)]
    pub fn fail(&self, cx: &Context) {
        for (_, check, _) in &self.checks {
            record(cx, check, "unmet", vec![]).unwrap();
        }
    }

    /// The exact hashed inputs of each runnable method. Keep the execution protocol private.
    pub fn runs(&self) -> impl Iterator<Item = (&str, &str, &BTreeSet<String>, &BTreeSet<String>)> {
        self.checks.iter().map(|(method, check, _)| (method.as_str(), check.id.as_str(), &check.review_files, &*check.inputs))
    }
}

/// A runner, an input it shares or a global file can reopen checks outside the selected files' owners.
pub fn affected_runners(model: &Model, given: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    let mut affected = BTreeSet::new();
    for (name, runner) in &model.runners {
        let (_, patterns, _) = settings(runner)?;
        if given.contains(&runner.path) || patterns.iter().chain(&model.global).any(|p| given.iter().any(|f| path_matches(p, f))) {
            affected.insert(name.clone());
        }
    }
    Ok(affected)
}

/// The code an agent or a person judge reads: the files that say they implement the unit.
fn code_read(cx: &Context, c: &Component, reference: &str) -> BTreeSet<String> {
    cx.implementations.get(reference).or_else(|| cx.direct.get(&c.id)).cloned().unwrap_or_default()
}

/// How a method runs, the same for every unit it proves.
pub(crate) struct Plan {
    /// The settings without those that mean something to Probata.
    config: Value,
    selectors: Vec<String>,
    /// `method_digest`.
    digest: String,
    /// `runner_roles`.
    roles: Vec<(&'static str, String)>,
    /// The files of `roles` that say which tests run, which an adequacy review reads.
    selecting: Vec<String>,
}

impl Plan {
    /// Whether `file` says which tests run, by the runner's selectors or its package's.
    fn selects(&self, package: Option<&package::Package>, file: &str) -> bool {
        // No host knowledge of an adapter's build files.
        package.iter().flat_map(|pkg| &pkg.selectors).chain(&self.selectors).any(|pattern| path_matches(pattern, file))
    }
}

/// The plan of `method`, made once per context: a project has many units and few methods.
fn plan_of(cx: &Context, method: &str, d: &RunnerDecl) -> Result<Arc<Plan>, String> {
    if let Some(plan) = cx.plans.lock().unwrap().get(method) {
        return Ok(plan.clone());
    }
    let mut plan = Plan { config: settings(d)?.0, selectors: selectors(d)?, digest: method_digest(cx, method, d)?, roles: runner_roles(cx, method, d)?, selecting: vec![] };
    plan.selecting = plan.roles.iter().map(|(_, f)| f).filter(|f| plan.selects(cx.model.packages.get(method), f)).cloned().collect();
    let plan = Arc::new(plan);
    cx.plans.lock().unwrap().insert(method.into(), plan.clone());
    Ok(plan)
}

/// The files a run of `method` by runner `d` rests on beside the tests and code it checks: the
/// global files of the project, the runner's `inputs` and `selectors`, a package's selected files and
/// its own, and the runner.
fn runner_roles(cx: &Context, method: &str, d: &RunnerDecl) -> Result<Vec<(&'static str, String)>, String> {
    let mut roles: Vec<(&'static str, String)> = vec![];
    let (_, inputs, _) = settings(d)?;
    let global = cx.model.global.iter().map(|pattern| ("global", "global file", pattern));
    for (role, what, pattern) in global.chain(inputs.iter().map(|pattern| ("runner-input", "input", pattern))) {
        let matched: Vec<_> = crate::coverage::matching(pattern, &cx.files).cloned().collect();
        if matched.is_empty() {
            return Err(format!("runner {method}: {what} `{pattern}` matches no file"));
        }
        roles.extend(matched.into_iter().map(|f| (role, f)));
    }
    // A rule checked with Bazel rests on what is its own: Bazel decides which targets a change
    // reaches, so the build files and the extension are not inputs of every rule.
    if let Some(pkg) = cx.model.packages.get(method).filter(|pkg| pkg.uses != BAZEL_TEST) {
        roles.extend(cx.files.iter().filter(|f| {
            !f.starts_with(".probata/") && !crate::is_spec_name(f) && pkg.selectors.iter().any(|p| path_matches(p, f))
        }).map(|f| ("selector", f.clone())));
        roles.extend(pkg.files().into_iter().map(|f| ("package", f.clone())));
    }
    roles.push(("runner", d.path.clone()));
    Ok(roles)
}

/// The digest of what every component that runs or judges with a method of the project rests on: the
/// settings of each and the files it names.
pub(crate) fn shared_state(cx: &Context) -> Result<String, String> {
    let mut all = vec![];
    for (name, d) in &cx.model.runners {
        let plan = plan_of(cx, name, d)?;
        let files: Vec<_> = plan.roles.iter().map(|(role, f)| json!([role, f, cx.file_hash(f)])).collect();
        all.push(json!([name, plan.digest, files]));
    }
    for (name, j) in &cx.model.judged {
        all.extend(j.instructions.as_ref().map(|f| json!([name, f, cx.file_hash(f)])));
    }
    Ok(digest(json!(all)))
}

/// The files, as paths or patterns, that a component rests on without marking them: its assets and
/// evidence, and the contracts of the components it depends on.
pub(crate) fn named_files(model: &Model, c: &Component) -> BTreeSet<String> {
    let of_rules = c.rules.iter().flat_map(|r| ["assets", "evidence"].into_iter().flat_map(move |p| crate::rules::texts(r, p)));
    let contracts = c.depends.iter().filter_map(|d| model.components.get(&d.component)).flat_map(|dep| &dep.boundaries).filter_map(crate::boundaries::contract);
    of_rules.chain(contracts).collect()
}

/// The digest of how `method` runs: the protocol, the runner and its settings, or the package's.
fn method_digest(cx: &Context, method: &str, d: &RunnerDecl) -> Result<String, String> {
    let config = match cx.model.packages.get(method) {
        Some(p) => json!({"uses": p.uses, "config": settings(d)?.0}),
        None => crate::rules::props_json(&d.settings),
    };
    Ok(digest(json!([PROTOCOL, d.path, config])))
}

/// The meaning a check of a rule rests on: the rule, the `given` of its parents and the decisions
/// it rests on.
fn rule_meaning(model: &Model, c: &Component, r: &Rule) -> String {
    let mut meaning = verify::rule_hash(r);
    let mut background = crate::rules::background(c, r);
    background.iter_mut().for_each(crate::links::blank_references_in);
    if !background.is_empty() {
        meaning = digest(json!([meaning, background]));
    }
    if !r.rests_on.is_empty() {
        let decisions: Vec<_> = r.rests_on.iter().map(|l| {
            crate::links::find_decision(model, &l.path).map(verify::decision_hash)
        }).collect();
        meaning = digest(json!([meaning, decisions]));
    }
    meaning
}

fn applied_hash(model: &Model, decision: &str) -> String {
    digest(json!(crate::links::find_decision(model, decision).map(verify::decision_hash)))
}

/// A judgment the specs ask for: the rule, the method and, for a convention judged on each rule
/// that follows it, that rule.
pub(crate) type Asked = (String, String, Option<String>);

/// Each judgment the specs ask for, with who judges it and a digest of what it rests on among the
/// specs: a change of that digest leaves the judgment pending.
pub(crate) fn asked_judgments(model: &Model) -> BTreeMap<Asked, (String, String)> {
    let mut out = BTreeMap::new();
    for c in model.components.values() {
        for r in &c.rules {
            for method in r.methods().into_iter().flatten() {
                let Some(j) = model.judged.get(method) else { continue };
                let reference = format!("{}/{}", c.id, r.id);
                let judging = json!([rule_meaning(model, c, r), j.kind, j.by]);
                match &r.applies_to {
                    Some(applied) if !j.looks_at_files() => {
                        for (sc, s) in crate::conventions::subjects(model, c, r) {
                            let rests = json!([judging, applied_hash(model, &applied.path), rule_meaning(model, sc, s)]);
                            out.insert((reference.clone(), method.to_string(), Some(format!("{}/{}", sc.id, s.id))), (j.by.clone(), digest(rests)));
                        }
                    }
                    _ => {
                        out.insert((reference, method.to_string(), None), (j.by.clone(), digest(json!([judging, j.instructions]))));
                    }
                }
            }
        }
    }
    out
}

/// A convention as its checks read it: the decision it applies to and the rules it is checked on.
struct Convention {
    decision: String,
    decision_hash: String,
    subjects: Vec<ConventionSubject>,
}

/// A rule a convention is checked on: its meaning, the marks of its tests and its code.
struct ConventionSubject {
    reference: String,
    spec: String,
    meaning: String,
    tests: Vec<Link>,
    code: Vec<String>,
}

/// Convention `r` of `c` and its subjects, from the spec and the marks of the files that count.
fn convention(cx: &Context, c: &Component, r: &Rule) -> Option<Convention> {
    let decision = r.applies_to.as_ref()?;
    let decision_hash = applied_hash(cx.model, &decision.path);
    let subjects = crate::conventions::subjects(cx.model, c, r).into_iter().map(|(sc, s)| {
        let reference = format!("{}/{}", sc.id, s.id);
        let below = format!("{reference}/");
        let tests: BTreeSet<&(String, u32)> = cx.mark_lines.iter()
            .filter(|(cited, _)| **cited == reference || cited.starts_with(&below))
            .flat_map(|(_, lines)| lines).collect();
        ConventionSubject {
            spec: format!("{}:{}", s.loc.file, s.loc.line),
            meaning: rule_meaning(cx.model, sc, s),
            tests: tests.into_iter().map(|(file, line)| Link { file: file.clone(), line: *line }).collect(),
            code: code_read(cx, sc, &reference).into_iter().collect(),
            reference,
        }
    }).collect();
    Some(Convention { decision: decision.path.clone(), decision_hash, subjects })
}

/// The rules convention `r` of `c` is checked on, each with the tests that cite it (file and line of
/// each mark) and its code: what its checks read.
pub fn convention_files(cx: &Context, c: &Component, r: &Rule) -> Vec<(String, Vec<(String, u32)>, Vec<String>)> {
    convention(cx, c, r).map(|conv| conv.subjects.into_iter().map(|s| {
        (s.reference, s.tests.into_iter().map(|l| (l.file, l.line)).collect(), s.code)
    }).collect()).unwrap_or_default()
}

/// What the checks of a unit gather while they are evaluated.
#[derive(Default)]
struct Gathered {
    items: Vec<Item>,
    checks: Vec<(String, Check, bool)>,
    conventions: Vec<(String, Option<String>)>,
}

/// The checks of an automated method of a convention: one per rule it is checked on, each run on
/// that rule's tests and code; with none, one item that cannot pass.
#[allow(clippy::too_many_arguments)]
fn convention_checks(cx: &Context, c: &Component, reference: &str, ledger_id: &str, spec: &str, method: &str, conv: &Convention, meaning: &str, gone: &Option<String>, out: &mut Gathered) -> Result<(), String> {
    let item = |on: Option<&str>| Item {
        method: Some(method.into()),
        kind: "untested",
        subject: reference.into(),
        state: "missing",
        read: vec![spec.into()],
        changed: vec![],
        on: on.map(str::to_string),
    };
    if conv.subjects.is_empty() {
        let mut it = item(None);
        it.read.push(format!("[{method}] no rule rests on {}: the convention has nothing to check and cannot pass", conv.decision));
        out.conventions.push((method.into(), None));
        out.items.push(it);
        return Ok(());
    }
    for s in &conv.subjects {
        out.conventions.push((method.into(), Some(s.reference.clone())));
        let mut it = item(Some(&s.reference));
        it.read.push(format!("[{method}] on {} {}", s.reference, s.spec));
        it.read.extend(s.tests.iter().map(|l| format!("[{method}] test {}:{}", l.file, l.line)));
        it.read.extend(s.code.iter().map(|f| format!("[{method}] code {f}")));
        if s.tests.is_empty() && s.code.is_empty() {
            it.read.push(format!("[{method}] {} has no test that cites it and no code that says `implements:` it", s.reference));
            out.items.push(it);
            continue;
        }
        let Some(d) = cx.model.runners.get(method) else {
            it.kind = "unrun";
            out.items.push(it);
            continue;
        };
        it.kind = "test";
        if let Some(why) = gone {
            it.read.push(format!("[{method}] {why}"));
            out.items.push(it);
            continue;
        }
        let files: BTreeSet<String> = s.tests.iter().map(|l| l.file.clone()).collect();
        let mut roles: Vec<(&str, String)> = files.iter().map(|f| ("test", f.clone())).collect();
        roles.extend(s.code.iter().map(|f| ("implementation", f.clone())));
        let plan = plan_of(cx, method, d)?;
        roles.extend(plan.roles.iter().cloned());
        let mut fpi = Inputs::default();
        for (role, f) in &roles {
            let h = cx.file_hash(f);
            if h == MISSING {
                return Err(format!("runner {method}: missing or unreadable input {f}"));
            }
            fpi.add(role, f.clone(), h);
        }
        let inputs: BTreeSet<String> = roles.into_iter().map(|(_, f)| f).collect();
        fpi.add("meaning", "rule", meaning);
        fpi.add("method", method, plan.digest.clone());
        fpi.add("decision", conv.decision.clone(), conv.decision_hash.clone());
        fpi.add("subject", s.reference.clone(), s.meaning.clone());
        let fp = fpi.fingerprint();
        let path = ledger::address(&cx.root, &crate::conventions::ledger_key(&c.id, ledger_id, method, &s.reference));
        let (current, changed) = state_of(cx, &path, &fp, &fpi)?;
        if current != "valid" {
            it.state = current;
            it.changed = changed;
            out.items.push(it);
        }
        out.checks.push((method.into(), Check {
            id: format!("{reference}[{method}]@{}", s.reference),
            rule: reference.into(),
            files,
            review_files: BTreeSet::new(),
            links: s.tests.clone(),
            convention: Some(ConventionWire { rule: reference.into(), applies_to: conv.decision.clone() }),
            subject: Some(SubjectWire { rule: s.reference.clone(), tests: s.tests.clone(), code: s.code.clone() }),
            fp,
            path,
            inputs: Arc::new(inputs),
            fingerprint_inputs: Arc::new(fpi.list()),
            carried: None,
            on: Some(s.reference.clone()),
        }, current == "valid"));
    }
    Ok(())
}

/// What a judgment of a unit also rests on: each document that cites it, or its section.
fn add_documents(cx: &Context, reference: &str, method: &str, inputs: &mut Inputs, read: &mut Vec<String>) {
    for bound in cx.documents.get(reference).into_iter().flatten() {
        inputs.add("document", bound.clone(), cx.file_hash(bound));
        read.push(format!("[{method}] document {bound}"));
    }
}

/// A method of a convention as its checks and judgments on each subject read it.
struct ConventionMethod<'a> {
    reference: &'a str,
    ledger_id: &'a str,
    spec: &'a str,
    method: &'a str,
    meaning: &'a str,
    gone: &'a Option<String>,
}

/// The judgments of a method of an agent or a person of a convention: one per rule it is checked
/// on, each reading that rule's tests and code, recorded beside the checks of its automated
/// methods; with none, one item that cannot pass.
#[allow(clippy::too_many_arguments)]
fn convention_judgments(cx: &Context, c: &Component, m: &ConventionMethod, j: &crate::model::Judging, conv: &Convention, criteria: &[String], out: &mut Gathered, judgments: &mut Vec<Judgment>) -> Result<(), String> {
    let method = m.method;
    if conv.subjects.is_empty() {
        out.conventions.push((method.into(), None));
        out.items.push(Item {
            method: Some(method.into()),
            kind: "judgment",
            subject: m.reference.into(),
            state: "missing",
            read: vec![m.spec.into(), format!("[{method}] no rule rests on {}: the convention has nothing to judge and cannot pass", conv.decision)],
            changed: vec![],
            on: None,
        });
        return Ok(());
    }
    for s in &conv.subjects {
        out.conventions.push((method.into(), Some(s.reference.clone())));
        let mut read = vec![m.spec.to_string(), format!("[{method}] on {} {}", s.reference, s.spec)];
        read.extend(criteria.iter().map(|t| format!("[{method}] criterion: {t}")));
        read.extend(s.tests.iter().map(|l| format!("[{method}] test {}:{}", l.file, l.line)));
        read.extend(s.code.iter().map(|f| format!("[{method}] code {f}")));
        let mut ji = Inputs::default();
        ji.add("meaning", "rule", m.meaning);
        ji.add("method", method, digest(json!(["judgment/1", j.kind, j.by])));
        ji.add("criteria", "rule", digest(json!(criteria)));
        ji.add("decision", conv.decision.clone(), conv.decision_hash.clone());
        ji.add("subject", s.reference.clone(), s.meaning.clone());
        let mut missing = (s.tests.is_empty() && s.code.is_empty())
            .then(|| format!("{} has no test that cites it and no code that says `implements:` it", s.reference));
        let tests: BTreeSet<&String> = s.tests.iter().map(|l| &l.file).collect();
        for (role, f) in tests.into_iter().map(|f| ("test", f)).chain(s.code.iter().map(|f| ("code", f))) {
            let h = cx.file_hash(f);
            if h == MISSING && missing.is_none() {
                missing = Some(format!("{role} `{f}` is missing or unreadable"));
            }
            ji.add(role, f.clone(), h);
        }
        if missing.is_none() {
            missing.clone_from(m.gone);
        }
        add_documents(cx, m.reference, method, &mut ji, &mut read);
        let fp = ji.fingerprint();
        let path = ledger::address(&cx.root, &crate::conventions::ledger_key(&c.id, m.ledger_id, method, &s.reference));
        let (state, changed) = match &missing {
            Some(why) => {
                read.push(format!("[{method}] {why}"));
                ("missing", vec![])
            }
            None => state_of(cx, &path, &fp, &ji)?,
        };
        judgments.push(Judgment { method: method.into(), by: j.by.clone(), path, fingerprint: fp, evidence: BTreeMap::new(), missing, read: read.clone(), inputs: Arc::new(ji.list()), on: Some(s.reference.clone()) });
        if state != "valid" {
            out.items.push(Item { method: Some(method.into()), kind: "judgment", subject: m.reference.into(), state, read, changed, on: Some(s.reference.clone()) });
        }
    }
    Ok(())
}

/// A state of an item as the state of its unit.
fn item_state(s: &str) -> State {
    match s {
        "valid" => State::Passed,
        "unmet" => State::Failed,
        "stale" => State::Stale,
        "advice" => State::Manual,
        _ => State::NotVerified,
    }
}

/// What a check proves: a rule, or an event of a machine.
struct Subject<'a> {
    reference: String,
    /// The path of its ledger files below the component: the rule's id, or `Machine/event`.
    ledger_id: String,
    spec: String,
    names: Vec<&'a str>,
    meaning: String,
    /// What a manual reminder shows.
    reminder: String,
    /// What a judge checks, and the files a capture or a video judge looks at.
    criteria: Vec<String>,
    evidence: Vec<String>,
    /// The approved assets the rule must match.
    assets: Vec<String>,
    /// An asset that counts but cannot be read: every check of the rule waits for it.
    gone: Option<String>,
    /// A convention: its automated methods are checked on each rule that rests on its decision.
    convention: Option<Convention>,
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
    pub inputs: Arc<Vec<ledger::Input>>,
    /// For a judgment of a convention, the rule it is on: one that rests on the decision the
    /// convention applies to.
    pub on: Option<String>,
}

/// The meaning of a rule with the assets it must match.
struct Meaning {
    digest: String,
    assets: Vec<String>,
    /// An asset that counts but cannot be read.
    gone: Option<String>,
}

fn meaning_with_assets(cx: &Context, c: &Component, r: &Rule) -> Result<Meaning, String> {
    let mut meaning = rule_meaning(cx.model, c, r);
    let mut assets = BTreeMap::new();
    let mut gone = None;
    for pattern in crate::rules::texts(r, "assets") {
        let matched: Vec<_> = crate::coverage::matching(&pattern, &cx.files).collect();
        if matched.is_empty() {
            return Err(format!("asset `{pattern}` of {}/{} matches no file", c.id, r.id));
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
    Ok(Meaning { digest: meaning, assets: assets.into_keys().collect(), gone })
}

pub fn evaluate(cx: &Context, c: &Component, r: &Rule) -> Result<Evaluation, String> {
    let Meaning { digest: meaning, assets, gone } = meaning_with_assets(cx, c, r)?;
    evaluate_subject(cx, c, Subject {
        reference: format!("{}/{}", c.id, r.id),
        ledger_id: r.id.clone(),
        spec: format!("{}:{}", r.loc.file, r.loc.line),
        names: r.methods().expect("method rule").collect(),
        meaning,
        reminder: crate::rules::step_text(&crate::rules::props_json(&r.props), "then"),
        criteria: crate::rules::texts(r, "criteria"),
        assets,
        evidence: crate::rules::texts(r, "evidence"),
        gone,
        convention: convention(cx, c, r),
    })
}

pub fn evaluate_event(cx: &Context, c: &Component, m: &Machine, event: &str) -> Result<Evaluation, String> {
    let line = m.transitions.iter().find(|t| t.event == event).map_or(m.loc.line, |t| t.loc.line);
    evaluate_subject(cx, c, Subject {
        reference: format!("{}/{}/{event}", c.id, m.id),
        ledger_id: format!("{}/{event}", m.id),
        spec: format!("{}:{line}", m.loc.file),
        names: m.methods().collect(),
        meaning: verify::event_hash(m, event),
        reminder: format!("event `{event}` of machine `{}`", m.id),
        criteria: vec![],
        evidence: vec![],
        assets: vec![],
        gone: None,
        convention: None,
    })
}

/// The first file of `role` that counts but whose content cannot be read, said as a reason.
fn unreadable(role: &str, hashes: &BTreeMap<String, String>) -> Option<String> {
    hashes.iter().find(|(_, h)| h.as_str() == MISSING).map(|(f, _)| format!("{role} `{f}` is missing or unreadable"))
}

fn evaluate_subject(cx: &Context, c: &Component, subject: Subject) -> Result<Evaluation, String> {
    let Subject { reference, ledger_id, spec, names, meaning, reminder, criteria, evidence, assets, gone, convention } = subject;
    let mut gathered = Gathered::default();
    let mut judgments = vec![];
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
            on: None,
        };
        if let Some(j) = cx.model.judged.get(method) {
            if let Some(conv) = convention.as_ref().filter(|_| !j.looks_at_files()) {
                let on = ConventionMethod { reference: &reference, ledger_id: &ledger_id, spec: &spec, method, meaning: &meaning, gone: &gone };
                convention_judgments(cx, c, &on, j, conv, &criteria, &mut gathered, &mut judgments)?;
                continue;
            }
            item.kind = "judgment";
            let patterns: &[String] = if j.looks_at_files() { &evidence } else { &[] };
            let mut files = BTreeMap::new();
            let mut missing = None;
            for pattern in patterns {
                let matched: Vec<_> = crate::coverage::matching(pattern, &cx.files).collect();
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
            if let Some(path) = &j.instructions {
                let h = cx.file_hash(path);
                if h == MISSING && missing.is_none() {
                    missing = Some(format!("instructions `{path}` of `[judge.{method}]` are missing or unreadable"));
                }
                ji.add("instructions", path.clone(), h);
            }
            for (f, h) in &files {
                ji.add("evidence", f.clone(), h.clone());
            }
            if !j.looks_at_files() {
                let code = code_read(cx, c, &reference);
                if code.is_empty() {
                    missing = Some("no code to read: no file says `implements:` this rule, its parent or its component".into());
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
            add_documents(cx, &reference, method, &mut ji, &mut item.read);
            let fp = ji.fingerprint();
            let path = ledger::address(&cx.root, &format!("{}/methods/{ledger_id}/{method}.json", c.id));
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
                    let (s, changed) = state_of(cx, &path, &fp, &ji)?;
                    item.changed = changed;
                    s
                }
            };
            judgments.push(Judgment { method: method.into(), by: j.by.clone(), path, fingerprint: fp, evidence: files, missing, read: item.read.clone(), inputs: Arc::new(ji.list()), on: None });
            if item.state != "valid" {
                gathered.items.push(item);
            }
            continue;
        }
        if method == "manual" {
            item.kind = "manual";
            item.state = "advice";
            item.read.push(reminder.clone());
            gathered.items.push(item);
            continue;
        }
        if let Some(conv) = &convention {
            convention_checks(cx, c, &reference, &ledger_id, &spec, method, conv, &meaning, &gone, &mut gathered)?;
            continue;
        }
        let Some(locations) = cx.method_links.get(&reference).and_then(|m| m.get(method)) else {
            gathered.items.push(item);
            continue;
        };
        item.read = locations.clone();
        let Some(d) = cx.model.runners.get(method) else {
            item.kind = "unrun";
            gathered.items.push(item);
            continue;
        };
        if let Some(why) = &gone {
            item.kind = "test";
            item.read.push(format!("[{method}] {why}"));
            gathered.items.push(item);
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
        let state = cx.component_state(c);
        if let Some(why) = &state.problem {
            return Err(why.clone());
        }
        let plan = plan_of(cx, method, d)?;
        let package = cx.model.packages.get(method);
        let mut review_files = files.clone();
        review_files.extend(files.iter().chain(code_read(cx, c, &reference).iter()).filter(|f| plan.selects(package, f)).chain(&plan.selecting).cloned());
        let id = format!("{reference}[{method}]");
        selection.insert(method, json!([d.path, plan.config, cx.file_hash(&d.path)]));
        read.push(format!("[{method}] runner {}:{}", d.loc.file, d.loc.line));
        let component::Standing { state: current, changed, carried } = component::standing(cx, c, &id)?;
        if current != "valid" {
            item.kind = "test";
            item.state = current;
            item.changed = changed;
            gathered.items.push(item);
        }
        if let Some(pkg)=package {
            review_files.extend(pkg.files().into_iter().cloned());
            selection.insert(method,json!([pkg.uses,pkg.run,plan.config]));
        }
        for f in &review_files {
            review_inputs.add(if files.contains(f) { "test" } else { "selection-file" }, f.clone(), cx.file_hash(f));
        }
        read.extend(locations.iter().map(|l| format!("[{method}] {l}")));
        gathered.checks.push((
            method.to_owned(),
            Check {
                id,
                rule: reference.clone(),
                files,
                review_files,
                links,
                convention: None,
                subject: None,
                fp: state.fp.clone(),
                path: component::path(cx, c, &ledger_id, method),
                inputs: state.files.clone(),
                fingerprint_inputs: state.inputs.clone(),
                carried,
                on: None,
            },
            current == "valid",
        ));
    }
    let Gathered { items, checks, conventions } = gathered;
    let mut review = None;
    // Whether a convention's checks hold is judged of the rules they run on, never of the convention.
    if convention.is_none() && !checks.is_empty() && items.iter().all(|i| i.kind == "manual" || i.kind == "judgment") {
        review_inputs.add("meaning", "rule", meaning.clone());
        for (m, s) in &selection {
            review_inputs.add("selection", m.to_string(), digest(s.clone()));
        }
        review = Some((review_inputs.fingerprint(), read));
    }
    let (state, why) = items
        .iter()
        .map(|i| {
            let method = i.method.as_deref().unwrap_or("");
            let why = match (&i.on, &convention) {
                (Some(on), _) => format!("{method} {} {} on {on}", i.kind, i.state),
                (None, Some(conv)) if conventions.iter().any(|(m, on)| m == method && on.is_none()) => format!("{method}: no rule rests on {}", conv.decision),
                _ => format!("{method} {} {}", i.kind, i.state),
            };
            (item_state(i.state), Some(why.trim().to_owned()))
        })
        .min_by_key(|p| p.0)
        .unwrap_or((State::Passed, None));
    let by: Vec<_> = names.iter().map(|s| s.to_string()).collect();
    let mut evaluation = Evaluation {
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
            checks: vec![],
        },
        conventions,
    };
    evaluation.status.checks = evaluation.convention_states();
    Ok(evaluation)
}

fn evaluations(cx: &Context, only: Option<&str>) -> Result<Vec<Evaluation>, String> {
    let units: Vec<_> = verify::units(cx.model).into_iter().filter(|(c, _)| only.is_none_or(|id| c.id == id)).collect();
    let evaluated = crate::parallel::map(&units, |(c, reference)| verify::evaluation(cx, c, reference));
    evaluated.into_iter().filter_map(Result::transpose).collect()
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

/// The name the ledger keeps the targets of `d` under: the extension it runs, so that every runner that runs
/// the same one shares what passed, or its own name.
fn owner(d: &RunnerDecl) -> &str {
    d.path.strip_prefix("extensions/").and_then(|rest| rest.split_once('/')).map_or(d.name.as_str(), |(extension, _)| extension)
}

/// The targets a runner names in its answer; none when it names none.
fn targets_of(response: &mut Value) -> Result<Vec<Target>, String> {
    let targets: Option<Vec<Target>> = serde_json::from_value(response["targets"].take()).map_err(|e| format!("invalid targets: {e}"))?;
    let targets = targets.unwrap_or_default();
    ledger::targets::check(&targets)?;
    Ok(targets)
}

/// The targets of the runner `d` that `select` chooses, in its own terms, whose present fingerprint has
/// no pass in the ledger. Runs no test and writes nothing.
pub fn unpassed(cx: &Context, d: &RunnerDecl, select: &str) -> Result<Vec<Target>, String> {
    let (config, _, timeout) = settings(d)?;
    let mut req = json!({"protocol":PROTOCOL,"request":"targets","config":config,"method":d.name,"checks":[],"select":select});
    if let Some(pkg) = cx.model.packages.get(&d.name) {
        req["uses"] = json!(pkg.uses);
    }
    let mut response = process::call(&process::exe(d, &cx.root), &cx.root, &req, timeout)?;
    if !response["targets"].is_array() {
        return Err(format!("`{}` cannot list its targets", d.name));
    }
    let mut targets = targets_of(&mut response)?;
    let passed = ledger::targets::passed(cx.ledger()?, owner(d))?;
    targets.retain(|t| !passed.get(&t.id).is_some_and(|held| held.contains(&t.fingerprint)));
    Ok(targets)
}

/// The rows a runner answers, and the targets it ran or found passed.
fn call<T: serde::de::DeserializeOwned>(
    cx: &Context,
    d: &RunnerDecl,
    checks: &[Check],
    task: Option<&Task>,
) -> Result<(Vec<T>, Vec<Target>), String> {
    let (config, _, timeout) = settings(d)?;
    let mut req = json!({"protocol":PROTOCOL,"request":if task.is_some(){"run"}else{"resolve"},"config":config,"method":d.name,"checks":checks});
    let package=cx.model.packages.get(&d.name);
    let wait = wait_limit(package, &limits(d)?);
    if let Some(t) = task {
        req["task"] = json!(t);
        req["limits"] = json!({ "execution": timeout.as_secs() });
        let passed = ledger::targets::passed(cx.ledger()?, owner(d))?;
        if !passed.is_empty() {
            req["passed"] = json!(passed);
        }
        if let Some(dir) = cx.pass.lock().unwrap().as_ref() {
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
    let targets = targets_of(&mut response)?;
    if let (Some(pkg),Some(_))=(package,task) {
        req["request"]=json!("evidence");
        req["evidence"]=response.get_mut("evidence").ok_or("missing execution evidence")?.take();
        let executable=cx.root.join(&pkg.evidence).canonicalize().map_err(|e|e.to_string())?;
        response=process::call(&executable,&cx.root,&req,timeout)?;
    }
    let key = if task.is_some() { "results" } else { "tasks" };
    let rows = serde_json::from_value(response[key].take()).map_err(|e| format!("invalid {key}: {e}"))?;
    Ok((rows, targets))
}

/// How long the host waits for a run: the whole `timeout`, unless the extension measures the
/// execution itself, when only `hang` bounds the call, queue included.
pub fn wait_limit(package: Option<&package::Package>, l: &Limits) -> Duration {
    if package.is_some_and(|p| p.measures_execution) { l.hang } else { l.timeout }
}

fn plan(cx: &Context, d: &RunnerDecl, checks: &[Check]) -> Result<Vec<Task>, String> {
    let (tasks, _): (Vec<Task>, _) = call(cx, d, checks, None)?;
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

fn record(cx: &Context, c: &Check, verdict: &str, evidence: Vec<String>) -> Result<(), String> {
    if c.on.is_none() {
        return component::record(cx, c, verdict, evidence);
    }
    let mut entry = read_entry(cx, &c.path)?;
    ledger::add_judgement(
        &mut entry,
        Judgement {
            fingerprint: c.fp.clone(),
            verdict: verdict.into(),
            evidence,
            inputs: vec![],
            model: None,
        },
    );
    ledger::remember(cx.ledger()?, &c.path, &c.fp, &c.fingerprint_inputs)?;
    ledger::write_entry_in(cx.ledger()?, &c.path, &entry)
}

/// The recorded result of a check at its fingerprint.
fn recorded(cx: &Context, c: &Check) -> Result<Option<Judgement>, String> {
    if c.on.is_none() {
        return component::recorded(cx, c);
    }
    Ok(read_entry(cx, &c.path)?.entries.into_iter().find(|j| j.fingerprint == c.fp))
}

/// Writes in the ledger what the results of this clone add up to: the state of each component whose
/// tests all pass, and what earlier versions recorded, in the form it has now. `only` one component,
/// or every one. A state that would push out one that could be the default branch's stays in this clone.
pub fn settle(cx: &Context, only: Option<&str>) -> Result<(), String> {
    let mut passed: BTreeMap<String, bool> = BTreeMap::new();
    for e in evaluations(cx, only)? {
        let component = e.status.reference.split('/').next().unwrap_or_default().to_string();
        let pending = e.items.iter().any(|i| i.kind == "test" && i.on.is_none());
        if pending || e.checks.iter().any(|(_, c, _)| c.on.is_none()) {
            *passed.entry(component).or_insert(true) &= !pending;
        }
    }
    let mut earlier: Option<Vec<String>> = None;
    let states: BTreeMap<String, String> = passed.into_iter().filter(|(_, whole)| *whole)
        .map(|(id, _)| (id.clone(), cx.component_state(&cx.model.components[&id]).fp.clone())).collect();
    let mut full = ledger::lines::full(cx.ledger()?, &states)?;
    let mut main = BTreeMap::new();
    if !full.is_empty() {
        match cx.ledger()?.on_main(&full) {
            Ok(known) => {
                main = known;
                full.clear();
            }
            Err(why) => eprintln!(
                "ledger: the lines of {} have no room, and which of their states is the default branch's cannot be told ({why}): what passed is kept in this clone, recorded by the next write that can tell",
                full.iter().map(String::as_str).collect::<Vec<_>>().join(", "),
            ),
        }
    }
    for id in states.into_keys().filter(|id| !full.contains(id)) {
        if component::settle(cx, &cx.model.components[&id], main.get(&id).map(String::as_str))? < ledger::lines::KEEP_STATES {
            continue;
        }
        if earlier.is_none() {
            earlier = Some(cx.ledger()?.keys()?);
        }
        let below = format!("{id}/methods/");
        for key in earlier.iter().flatten().filter(|k| k.starts_with(&below)) {
            let method = key.rsplit('/').next().and_then(|file| file.strip_suffix(".json")).unwrap_or_default();
            // Any other file is of a judgment, perhaps of a branch still in the form before 0.11.
            if cx.model.runners.contains_key(method) {
                cx.ledger()?.remove(key)?;
            }
        }
    }
    for c in cx.model.components.values().filter(|c| only.is_none_or(|id| c.id == id)) {
        for r in c.rules.iter().filter(|r| r.has_children) {
            crate::reviews::convert(cx, c, r)?;
        }
    }
    Ok(())
}

fn run(cx: &Context, d: &RunnerDecl, checks: &[Check], task: &Task, ws: &crate::Workspace) -> Result<Vec<FileRun>, String> {
    ws.ensure_current()?;
    // Progress goes to stderr: stdout stays the command's answer, JSON included.
    eprintln!("▶ {} / {} ({} checks)", d.name, task.id, checks.len());
    let (reports, targets): (Vec<Report>, _) = call(cx, d, checks, Some(task))?;
    let mut seen = BTreeSet::new();
    let mut results = vec![];
    for report in &reports {
        if !seen.insert(&report.id) || !checks.iter().any(|c| c.id == report.id) {
            return Err(format!("unexpected or repeated result {}", report.id));
        }
    }
    let store = report::prepare(cx, &reports)?;
    // A changed file or newly introduced link must not receive credit for the previous run.
    ws.ensure_current()?;
    let fresh = verify::context(cx.model, &cx.root)?;
    fresh.memoize_hashes();
    let now: BTreeMap<_, _> = evaluations(&fresh, None)?
        .into_iter()
        .flat_map(|e| e.checks)
        .map(|(_, c, _)| (c.id, c.fp))
        .collect();
    for c in checks {
        if now.get(&c.id) != Some(&c.fp) {
            return Err(format!("inputs changed during verification of {}", c.id));
        }
    }
    ledger::targets::record(cx.ledger()?, owner(d), &targets)?;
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

pub fn execute(cx: &Context, all: bool, only: Option<&str>, ws: &crate::Workspace) -> Result<Vec<FileRun>, String> {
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
    *cx.pass.lock().unwrap() = Some(pass.clone());
    let out = execute_pass(cx, all, only, ws);
    *cx.pass.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(&pass);
    out
}

fn execute_pass(cx: &Context, all: bool, only: Option<&str>, ws: &crate::Workspace) -> Result<Vec<FileRun>, String> {
    let mut groups: BTreeMap<String, Vec<Check>> = BTreeMap::new();
    for (name, c, valid) in evaluations(cx, only)?.into_iter().flat_map(|e| e.checks) {
        if all || !valid {
            groups.entry(name).or_default().push(c);
        }
    }
    let mut out = vec![];
    for (name, group) in groups {
        ws.ensure_current()?;
        let d = &cx.model.runners[&name];
        cx.ledger()?.refresh()?;
        let mut checks = vec![];
        for c in group {
            let verdict = recorded(cx, &c)?.map(|j| j.verdict);
            // Another run passed it since this one chose what to run.
            if verdict.as_deref() == Some("met") && !all {
                continue;
            }
            // An interrupted recheck must not leave the previous green result active.
            if matches!(verdict.as_deref(), Some("met" | "unmet")) {
                record(cx, &c, "incomplete", vec![])?;
            }
            checks.push(c);
        }
        if checks.is_empty() {
            continue;
        }
        // Saved before and after each task: an interrupted run leaves what it recorded.
        save(cx)?;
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
            save(cx)?;
        }
    }
    Ok(out)
}

/// Makes what was recorded durable in this clone (a commit of the ledger's ref); sharing it waits
/// for the end of the command.
fn save(cx: &Context) -> Result<(), String> {
    for note in cx.ledger()?.save()? {
        eprintln!("ledger: {note}");
    }
    Ok(())
}
