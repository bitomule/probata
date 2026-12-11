//! Verification: suites run by `probata verify`, judgements by `probata judge`, and the status of
//! every rule computed from the ledger against the present. Nobody types "pass": a suite's pass is
//! written only when its command exits 0 within its limit, at the fingerprint of everything it ran on.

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
use crate::model::{Component, Model, Rule, Suite};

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

/// Everything the commands need, computed once from the model and the files git tracks.
pub struct Context<'a> {
    pub model: &'a Model,
    pub root: PathBuf,
    pub files: Vec<String>,
    /// File → the rules (`component/rule`) it cites.
    pub cites: BTreeMap<String, BTreeSet<String>>,
}

pub fn context<'a>(model: &'a Model, root: &Path) -> Result<Context<'a>, String> {
    let rep = coverage::report(model, root)?;
    let mut cites: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for r in &rep.rules {
        for m in &r.cited_by {
            cites.entry(m.file.clone()).or_default().insert(r.reference.clone());
        }
    }
    Ok(Context { model, root: root.to_path_buf(), files: coverage::git_files(root)?, cites })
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

impl Context<'_> {
    fn tests_of(&self, s: &Suite) -> Vec<&String> {
        self.files.iter().filter(|f| s.tests.iter().any(|p| path_matches(p, f))).collect()
    }

    /// The fingerprint of a suite: its declaration, every file it runs on (its tests, its inputs,
    /// the component's code) and the meaning of every rule its tests cite. Change any: stale.
    pub fn suite_fingerprint(&self, c: &Component, s: &Suite) -> String {
        let mut text = format!("suite/1\n{}\n{}\n{}\n", s.run.join("\0"), s.tests.join("\0"), s.inputs.join("\0"));
        let mut rules = BTreeSet::new();
        for f in &self.files {
            let is_test = s.tests.iter().any(|p| path_matches(p, f));
            if is_test || s.inputs.iter().any(|p| path_matches(p, f)) || owned(c, f) {
                text.push_str(&format!("{f}\0{}\n", file_hash(&self.root, f)));
            }
            if is_test {
                rules.extend(self.cites.get(f).into_iter().flatten().cloned());
            }
        }
        for r in rules {
            if let Some(rule) = find_rule(self.model, &r) {
                text.push_str(&format!("{r}\0{}\n", rule_hash(rule)));
            }
        }
        hash(text.as_bytes())
    }

    /// The files a judgement rests on: the versioned files its `evidence` globs match.
    fn evidence_of(&self, r: &Rule) -> Vec<&String> {
        let globs = r.judged.as_ref().map(|j| j.evidence.clone()).unwrap_or_default();
        self.files.iter().filter(|f| globs.iter().any(|g| path_matches(g, f))).collect()
    }

    pub fn judged_fingerprint(&self, r: &Rule) -> (String, Vec<String>) {
        let mut text = format!("judged/1\n{}\n", rule_hash(r));
        let mut evidence = vec![];
        for f in self.evidence_of(r) {
            let h = file_hash(&self.root, f);
            text.push_str(&format!("{f}\0{h}\n"));
            evidence.push(format!("blake3:{h}"));
        }
        (hash(text.as_bytes()), evidence)
    }
}

// ---------- verify ----------

pub struct VerifyOptions {
    pub suite: Option<String>,
    pub all: bool,
}

pub struct SuiteRun {
    pub reference: String,
    pub passed: bool,
    pub skipped: bool,
    pub detail: String,
}

/// Runs a command in its own process group, killing the group at the time limit.
fn run_command(root: &Path, s: &Suite, log: &Path) -> (bool, String) {
    let Ok(out) = std::fs::File::create(log) else { return (false, format!("cannot write {}", log.display())) };
    let err = out.try_clone().unwrap();
    let started = Instant::now();
    let child = Command::new(&s.run[0])
        .args(&s.run[1..])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return (false, format!("cannot start `{}`: {e}", s.run[0])),
    };
    let limit = Duration::from_secs(s.timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let secs = started.elapsed().as_secs();
                return if status.success() {
                    (true, format!("passed in {secs}s"))
                } else {
                    (false, format!("failed ({status}) after {secs}s"))
                };
            }
            Ok(None) if started.elapsed() > limit => {
                let _ = Command::new("kill").args(["-TERM", &format!("-{}", child.id())]).status();
                std::thread::sleep(Duration::from_secs(2));
                let _ = Command::new("kill").args(["-KILL", &format!("-{}", child.id())]).status();
                let _ = child.wait();
                return (false, format!("killed at its {}s limit", s.timeout_secs));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return (false, e.to_string()),
        }
    }
}

fn tail(path: &Path, n: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Runs every suite whose current fingerprint has no pass (all of them with `all`), and writes a
/// pass for each that exits 0 in time. Returns what happened to each.
pub fn verify(cx: &Context, opts: &VerifyOptions) -> Result<Vec<SuiteRun>, String> {
    let runs_dir = cx.root.join(".probata/runs");
    std::fs::create_dir_all(&runs_dir).map_err(|e| e.to_string())?;
    let ignore = cx.root.join(".probata/.gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(&ignore, "runs/\n");
    }
    let mut out = vec![];
    for c in cx.model.components.values() {
        for s in &c.suites {
            let reference = format!("{}/{}", c.id, s.id);
            if opts.suite.as_ref().is_some_and(|w| w != &reference && w != &s.id && w != &c.id) {
                continue;
            }
            let fp = cx.suite_fingerprint(c, s);
            let path = ledger::suite_path(&cx.root, &c.id, &s.id);
            let mut entry: SuiteEntry = ledger::read(&path)?;
            if !opts.all && entry.passes.first() == Some(&fp) {
                out.push(SuiteRun { reference, passed: true, skipped: true, detail: "already passed at this fingerprint".into() });
                continue;
            }
            if cx.tests_of(s).is_empty() {
                out.push(SuiteRun { reference, passed: false, skipped: false, detail: format!("its tests ({}) match no versioned file", s.tests.join(", ")) });
                continue;
            }
            println!("▶ {reference}: {}", s.run.join(" "));
            let _ = std::io::stdout().flush();
            let log = runs_dir.join(format!("{}-{}.log", c.id, s.id));
            let (passed, mut detail) = run_command(&cx.root, s, &log);
            if passed {
                // Files changing while the suite ran would make the pass claim code it never saw.
                if cx.suite_fingerprint(c, s) != fp {
                    detail = "its files changed while it ran; run it again".into();
                    out.push(SuiteRun { reference, passed: false, skipped: false, detail });
                    continue;
                }
                ledger::add_pass(&mut entry, &fp);
                ledger::write(&path, &entry)?;
            } else {
                detail = format!("{detail}; log {}\n{}", log.display(), tail(&log, 15));
            }
            out.push(SuiteRun { reference, passed, skipped: false, detail });
        }
    }
    Ok(out)
}

// ---------- judge ----------

/// Records a judgement for a judged rule, resting on the evidence its `evidence` globs match now.
pub fn judge(cx: &Context, reference: &str, verdict: &str) -> Result<PathBuf, String> {
    let rule = find_rule(cx.model, reference).ok_or_else(|| format!("`{reference}` is not a rule: judge `component/rule`"))?;
    let j = rule.judged.as_ref().ok_or_else(|| format!("`{reference}` is not judged: its tests verify it (probata verify)"))?;
    if verdict != "met" && verdict != "unmet" {
        return Err(format!("`{verdict}` is not a verdict: met or unmet"));
    }
    let files = cx.evidence_of(rule);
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
    let (fingerprint, evidence) = cx.judged_fingerprint(rule);
    let (comp, rule_id) = reference.split_once('/').unwrap();
    let path = ledger::judged_path(&cx.root, comp, rule_id);
    let mut entry: JudgedEntry = ledger::read(&path)?;
    ledger::add_judgement(&mut entry, Judgement { fingerprint, verdict: verdict.into(), evidence });
    ledger::write(&path, &entry)?;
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
    /// What verifies it: suites and/or a judge.
    pub by: Vec<String>,
    pub why: Option<String>,
}

pub fn status(cx: &Context) -> Result<Vec<RuleStatus>, String> {
    let mut out = vec![];
    for c in cx.model.components.values() {
        for r in &c.rules {
            let reference = format!("{}/{}", c.id, r.id);
            let mut parts: Vec<(State, String, Option<String>)> = vec![];
            // Tested: every suite holding a test that cites the rule.
            let citing: Vec<&String> = cx.cites.iter().filter(|(_, rs)| rs.contains(&reference)).map(|(f, _)| f).collect();
            let mut covered: BTreeSet<&String> = BTreeSet::new();
            for comp in cx.model.components.values() {
                for s in &comp.suites {
                    let holds: Vec<&&String> = citing.iter().filter(|f| s.tests.iter().any(|p| path_matches(p, f))).collect();
                    if holds.is_empty() {
                        continue;
                    }
                    covered.extend(holds.into_iter().copied());
                    let name = format!("{}/{}", comp.id, s.id);
                    let entry: SuiteEntry = ledger::read(&ledger::suite_path(&cx.root, &comp.id, &s.id))?;
                    let fp = cx.suite_fingerprint(comp, s);
                    parts.push(if entry.passes.contains(&fp) {
                        (State::Passed, name, None)
                    } else if entry.passes.is_empty() {
                        (State::NotVerified, name.clone(), Some(format!("suite {name} has not passed yet: probata verify")))
                    } else {
                        (State::Stale, name.clone(), Some(format!("suite {name} passed before its tests, code or rules changed: probata verify")))
                    });
                }
            }
            let loose: Vec<&String> = citing.iter().filter(|f| !covered.contains(*f)).copied().collect();
            // A judged rule's evidence is judged, not run: no suite is missing for it.
            if let (true, false, Some(f)) = (parts.is_empty(), r.judged.is_some(), loose.first()) {
                parts.push((State::NotVerified, "no suite".into(), Some(format!("{f} cites it, but no suite runs it"))));
            }
            // Judged.
            if let Some(j) = &r.judged {
                let entry: JudgedEntry = ledger::read(&ledger::judged_path(&cx.root, &c.id, &r.id))?;
                let (fp, _) = cx.judged_fingerprint(r);
                let name = format!("judged by {}", j.by);
                parts.push(match entry.entries.iter().find(|e| e.fingerprint == fp) {
                    Some(e) if e.verdict == "met" => (State::Passed, name, None),
                    Some(_) => (State::Failed, name, Some("judged unmet".into())),
                    None if entry.entries.is_empty() => (State::NotVerified, name, Some(format!("waiting for a {} judgement: probata judge {reference} met|unmet", j.by))),
                    None => (State::Stale, name, Some("judged before the rule or its evidence changed: judge it again".into())),
                });
            }
            let (state, why) = match parts.iter().min_by_key(|p| p.0) {
                Some((s, _, w)) => (*s, w.clone()),
                None => (State::NotVerified, Some("no test cites it and it is not judged".into())),
            };
            out.push(RuleStatus { reference, state, by: parts.into_iter().map(|p| p.1).collect(), why });
        }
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
        "\n{} rules: {} passed, {} failed, {} stale, {} not verified",
        rows.len(),
        n(State::Passed),
        n(State::Failed),
        n(State::Stale),
        n(State::NotVerified)
    );
}
