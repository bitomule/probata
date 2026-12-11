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

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::coverage::{self, path_matches};
use crate::ledger::{self, JudgedEntry, Judgement, SuiteEntry};
use crate::model::{Binding, Component, Machine, Model, Rule, Runner};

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
    hash(v.to_string().as_bytes())
}

fn file_hash(root: &Path, f: &str) -> String {
    std::fs::read(root.join(f)).map(|b| hash(&b)).unwrap_or_else(|_| "missing".into())
}

fn owned(c: &Component, f: &str) -> bool {
    c.owns.iter().any(|p| path_matches(&p.path, f)) && !c.owns_not.iter().any(|p| path_matches(&p.path, f))
}

fn find_rule<'a>(model: &'a Model, reference: &str) -> Option<&'a Rule> {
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
    /// Rule → the evidence files its extension facts find.
    pub found_evidence: BTreeMap<String, Vec<String>>,
}

pub fn context<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let rep = coverage::report(model, root)?;
    let mut cites: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut marks: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut found_evidence: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for m in &rep.marks {
        cites.entry(m.file.clone()).or_default().insert(unit_of(&m.reference));
        marks.entry(m.file.clone()).or_default().insert(m.reference.clone());
        if m.line == 0 {
            found_evidence.entry(m.reference.clone()).or_default().push(m.file.clone());
        }
    }
    Ok(Context { model, root: root.to_path_buf(), files: coverage::git_files(root)?, cites, marks, found_evidence })
}

impl Context<'_> {
    /// The runner that runs a file, from the extensions the citing components use: the first whose
    /// `runs` globs match it. Production code and evidence that cite a rule are not tests.
    pub fn runner_for(&self, file: &str) -> Option<&Runner> {
        let comps: BTreeSet<&str> = self.cites.get(file)?.iter().filter_map(|r| r.split_once('/').map(|x| x.0)).collect();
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
        self.marks.iter().any(|(f, ms)| ms.contains(reference) && self.runner_for(f).is_some())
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
        self.cites.iter().filter(|(f, rs)| rs.contains(reference) && self.runner_for(f).is_some()).map(|(f, _)| f).collect()
    }

    /// A test file's pass for one component holds while the file, the component's code and the
    /// meaning of the component's rules the file cites stay as they were.
    pub fn test_fingerprint(&self, c: &Component, file: &str) -> String {
        let mut text = format!("test/1\n{file}\0{}\n", file_hash(&self.root, file));
        for f in self.files.iter().filter(|f| owned(c, f)) {
            text.push_str(&format!("{f}\0{}\n", file_hash(&self.root, f)));
        }
        for u in self.cites.get(file).into_iter().flatten().filter(|u| u.starts_with(&format!("{}/", c.id))) {
            if let Some(h) = unit_hash(self.model, u) {
                text.push_str(&format!("{u}\0{h}\n"));
            }
        }
        hash(text.as_bytes())
    }

    /// An adequate judgement says the tests really check the unit: it rests on the unit's meaning
    /// and every test file that cites it. Change either and the judgement is open again.
    pub fn adequate_fingerprint(&self, reference: &str) -> String {
        let mut text = format!("adequate/1\n{}\n", unit_hash(self.model, reference).unwrap_or_default());
        for f in self.tests_citing(reference) {
            text.push_str(&format!("{f}\0{}\n", file_hash(&self.root, f)));
        }
        hash(text.as_bytes())
    }

    /// The files a judged rule rests on: what its `evidence` paths match (each `{Dimension}`
    /// place open) and what its extension facts find.
    fn evidence_of(&self, reference: &str, r: &Rule) -> Vec<&String> {
        let globs: Vec<String> = r.judged.iter().flat_map(|j| j.evidence.iter().map(|e| coverage::open_slots(e))).collect();
        let found = self.found_evidence.get(reference);
        self.files.iter().filter(|f| globs.iter().any(|g| path_matches(g, f)) || found.is_some_and(|x| x.contains(f))).collect()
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
                    self.files.iter().any(|f| path_matches(&glob, f))
                })
            })
            .map(|combo| combo.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(" "))
            .collect()
    }

    pub fn judged_fingerprint(&self, reference: &str, r: &Rule) -> (String, Vec<String>) {
        let mut text = format!("judged/1\n{}\n", rule_hash(r));
        let mut evidence = vec![];
        for f in self.evidence_of(reference, r) {
            let h = file_hash(&self.root, f);
            text.push_str(&format!("{f}\0{h}\n"));
            evidence.push(format!("blake3:{h}"));
        }
        (hash(text.as_bytes()), evidence)
    }

    /// The components whose rules a file cites.
    fn components_of(&self, file: &str) -> Vec<&Component> {
        let ids: BTreeSet<&str> = self.cites.get(file).into_iter().flatten().filter_map(|r| r.split_once('/').map(|x| x.0)).collect();
        ids.into_iter().filter_map(|c| self.model.components.get(c)).collect()
    }

    /// Whether a test file has a pass at the current fingerprint for every component it cites.
    fn test_state(&self, file: &str) -> Result<&'static str, String> {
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
    Ok(out)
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
        k => return Err(format!("`{k}` is not a kind of judgement: adequate or judged")),
    };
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
        "reasoning": a.reasoning, "nearest_wrong": a.nearest_wrong, "read": read,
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
    let mut out = vec![];
    for (c, reference) in units(cx.model) {
        let rule = find_rule(cx.model, &reference);
        let unit_id = &reference[c.id.len() + 1..];
        let mut parts: Vec<(State, String, Option<String>)> = vec![];
        let citing: Vec<&String> = cx.cites.iter().filter(|(_, us)| us.contains(&reference)).map(|(f, _)| f).collect();
        let run: Vec<&&String> = citing.iter().filter(|f| cx.runner_for(f).is_some()).collect();
        for f in &run {
            let entry: SuiteEntry = ledger::read(&ledger::test_path(&cx.root, &c.id, f))?;
            let fp = cx.test_fingerprint(c, f);
            let name = f.rsplit('/').next().unwrap_or(f).to_string();
            parts.push(if entry.passes.contains(&fp) {
                (State::Passed, name, None)
            } else if entry.passes.is_empty() {
                (State::NotVerified, name, Some(format!("{f} has not passed yet: probata verify")))
            } else {
                (State::Stale, name, Some(format!("{f} passed before it, the code or the rule changed: probata verify")))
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
                "its tests or its meaning changed since a validator judged them adequate",
            ));
        }
        let judged = rule.and_then(|r| r.judged.as_ref());
        let loose: Vec<&&String> = citing.iter().filter(|f| cx.runner_for(f).is_none()).collect();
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
    Ok(out)
}

pub fn print_status(rows: &[RuleStatus]) {
    let w = rows.iter().map(|r| r.reference.len()).max().unwrap_or(0);
    let mut sorted: Vec<&RuleStatus> = rows.iter().collect();
    sorted.sort_by(|a, b| (a.state, &a.reference).cmp(&(b.state, &b.reference)));
    for r in sorted {
        let (mark, label) = match r.state {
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
                out.push(Item { kind: "test", subject: f.clone(), state, read: vec![format!("runner {}", r.kind)] });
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
        let tests: Vec<String> = cx.tests_citing(&reference).into_iter().cloned().collect();
        let judged = rule.is_some_and(|r| r.judged.is_some());
        if tests.is_empty() && !judged {
            out.push(Item { kind: "untested", subject: reference.clone(), state: "missing", read: vec![spec.clone()] });
            continue;
        }
        let untested = rule.map(|r| cx.untested_parts(&reference, r)).unwrap_or_default();
        for p in &untested {
            out.push(Item { kind: "untested", subject: p.clone(), state: "missing", read: vec![spec.clone()] });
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
            out.push(Item { kind, subject: reference.clone(), state, read });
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
