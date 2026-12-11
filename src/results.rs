//! Results: what verified each rule, kept in the repository (`.probata/results/<component>/<rule>.json`)
//! and always checked against the present.
//!
//! A verdict stores the fingerprint of the rule's meaning and of every artifact it rests on. When
//! the rule or any artifact changes, the verdict is stale: nothing stays green by inertia.
//! Lessons from musts: one file per rule, committed, no database; an agent must say what it read;
//! a verdict can only be about the rule it names.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::coverage::{self, path_matches};
use crate::model::{Model, Rule};

pub const OUTCOMES: &[&str] = &["pass", "fail", "review"];
pub const BY: &[&str] = &["test", "capture", "video", "agent", "person"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verdict {
    /// test, capture, video, agent or person.
    pub by: String,
    /// pass, fail, or review (a human has to look).
    pub outcome: String,
    pub rule_hash: String,
    /// Every artifact the verdict rests on, with its fingerprint.
    pub artifacts: BTreeMap<String, String>,
    /// What an agent or a person says they read (also fingerprinted in `artifacts`).
    #[serde(default)]
    pub read: Vec<String>,
    #[serde(default)]
    pub who: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// Seconds since the epoch.
    pub at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    pub rule: String,
    /// The latest verdict of each kind of judge.
    pub verdicts: Vec<Verdict>,
}

fn hash_bytes(b: &[u8]) -> String {
    blake3::hash(b).to_hex()[..16].to_string()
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
    hash_bytes(v.to_string().as_bytes())
}

fn ledger_path(root: &Path, reference: &str) -> PathBuf {
    let (c, r) = reference.split_once('/').unwrap_or((reference, ""));
    root.join(".probata").join("results").join(c).join(format!("{r}.json"))
}

pub fn read_ledger(root: &Path, reference: &str) -> Ledger {
    std::fs::read_to_string(ledger_path(root, reference))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| Ledger { rule: reference.to_string(), verdicts: vec![] })
}

fn file_hash(root: &Path, f: &str) -> Option<String> {
    std::fs::read(root.join(f)).ok().map(|b| hash_bytes(&b))
}

/// The artifacts a rule rests on now: files citing it (marks and extension evidence) and the
/// files its `evidence` globs match when it is judged.
fn artifacts(rule: &Rule, cited: &[String], files: &[String]) -> Vec<String> {
    let mut out: Vec<String> = cited.to_vec();
    if let Some(j) = &rule.judged {
        for g in &j.evidence {
            out.extend(files.iter().filter(|f| path_matches(g, f)).cloned());
        }
    }
    out.sort();
    out.dedup();
    out
}

pub struct Context {
    pub root: PathBuf,
    pub files: Vec<String>,
    /// Rule reference → files that cite it.
    pub cited: BTreeMap<String, Vec<String>>,
}

pub fn context(model: &Model, root: &Path) -> Result<Context, String> {
    let rep = coverage::report(model, root)?;
    let files = coverage::git_files(root)?;
    let cited = rep
        .rules
        .iter()
        .map(|r| {
            let mut fs: Vec<String> = r.cited_by.iter().map(|m| m.file.clone()).collect();
            fs.sort();
            fs.dedup();
            (r.reference.clone(), fs)
        })
        .collect();
    Ok(Context { root: root.to_path_buf(), files, cited })
}

fn find_rule<'a>(model: &'a Model, reference: &str) -> Option<&'a Rule> {
    let (c, r) = reference.split_once('/')?;
    model.components.get(c)?.rules.iter().find(|x| x.id == r)
}

pub struct RecordArgs {
    pub reference: String,
    pub outcome: String,
    pub by: Option<String>,
    pub read: Vec<String>,
    pub who: Option<String>,
    pub note: Option<String>,
}

/// Writes a verdict for one rule, after checking it is honest about what it rests on.
pub fn record(model: &Model, cx: &Context, a: RecordArgs) -> Result<PathBuf, String> {
    let rule = find_rule(model, &a.reference)
        .ok_or_else(|| format!("`{}` is not a rule: record verdicts as `component/rule`", a.reference))?;
    if !OUTCOMES.contains(&a.outcome.as_str()) {
        return Err(format!("`{}` is not an outcome: pass, fail or review", a.outcome));
    }
    let by = a.by.clone().unwrap_or_else(|| rule.judged.as_ref().map(|j| j.by.clone()).unwrap_or_else(|| "test".into()));
    if !BY.contains(&by.as_str()) {
        return Err(format!("`{by}` is not a judge: {}", BY.join(", ")));
    }
    if by == "agent" && a.read.is_empty() {
        return Err("an agent's verdict must say what it read: --read <file> for each file".into());
    }
    if by == "person" && a.who.is_none() {
        return Err("a person's verdict is signed: --who <name>".into());
    }
    if a.outcome != "pass" && a.note.is_none() {
        return Err(format!("a `{}` verdict says why: --note \"…\"", a.outcome));
    }
    for f in &a.read {
        if !cx.files.contains(f) {
            return Err(format!("`{f}` is not a versioned file under {}: a verdict can only rest on what is in the repository", cx.root.display()));
        }
    }
    let mut arts = artifacts(rule, cx.cited.get(&a.reference).map(Vec::as_slice).unwrap_or(&[]), &cx.files);
    arts.extend(a.read.iter().cloned());
    arts.sort();
    arts.dedup();
    if arts.is_empty() && by != "person" {
        return Err(format!("nothing rests on `{}`: no artifact cites it and it names no evidence; a {by} verdict needs one", a.reference));
    }
    let artifacts = arts.iter().filter_map(|f| file_hash(&cx.root, f).map(|h| (f.clone(), h))).collect();
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let v = Verdict { by: by.clone(), outcome: a.outcome, rule_hash: rule_hash(rule), artifacts, read: a.read, who: a.who, note: a.note, at };
    let mut ledger = read_ledger(&cx.root, &a.reference);
    ledger.rule = a.reference.clone();
    ledger.verdicts.retain(|x| x.by != by);
    ledger.verdicts.push(v);
    ledger.verdicts.sort_by(|x, y| x.by.cmp(&y.by));
    let path = ledger_path(&cx.root, &a.reference);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&path, serde_json::to_string_pretty(&ledger).unwrap() + "\n").map_err(|e| e.to_string())?;
    Ok(path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Failed,
    Stale,
    NeedsReview,
    NotVerified,
    Passed,
}

#[derive(Debug, Serialize)]
pub struct RuleStatus {
    #[serde(rename = "ref")]
    pub reference: String,
    pub state: State,
    pub by: Vec<String>,
    pub why: Option<String>,
}

/// Why a verdict no longer holds, if it does not.
fn staleness(v: &Verdict, rule: &Rule, now: &[String], cx: &Context) -> Option<String> {
    if v.rule_hash != rule_hash(rule) {
        return Some("the rule changed since it was verified".into());
    }
    for (f, h) in &v.artifacts {
        match file_hash(&cx.root, f) {
            None => return Some(format!("`{f}` is gone")),
            Some(cur) if &cur != h => return Some(format!("`{f}` changed")),
            _ => {}
        }
    }
    let new: Vec<&String> = now.iter().filter(|f| !v.artifacts.contains_key(*f)).collect();
    if let Some(f) = new.first() {
        return Some(format!("`{f}` now cites the rule and was not part of the verdict"));
    }
    None
}

pub fn status(model: &Model, cx: &Context) -> Vec<RuleStatus> {
    let mut out = vec![];
    for c in model.components.values() {
        for r in &c.rules {
            let reference = format!("{}/{}", c.id, r.id);
            let now = artifacts(r, cx.cited.get(&reference).map(Vec::as_slice).unwrap_or(&[]), &cx.files);
            let ledger = read_ledger(&cx.root, &reference);
            let mut by = vec![];
            // The worst verdict decides; no verdict at all is "not verified".
            let mut worst: Option<(State, Option<String>)> = None;
            for v in &ledger.verdicts {
                by.push(v.by.clone());
                let this = match (staleness(v, r, &now, cx), v.outcome.as_str()) {
                    (Some(w), _) => (State::Stale, Some(format!("{} verdict: {w}", v.by))),
                    (None, "fail") => (State::Failed, v.note.clone()),
                    (None, "review") => (State::NeedsReview, v.note.clone()),
                    (None, _) => (State::Passed, None),
                };
                if worst.as_ref().is_none_or(|(s, _)| this.0 < *s) {
                    worst = Some(this);
                }
            }
            let (mut state, mut why) = worst.unwrap_or((State::NotVerified, None));
            // A rule judged by a person needs that person's fresh verdict, whatever else passed.
            let judged_by = r.judged.as_ref().map(|j| j.by.as_str());
            if state == State::Passed && judged_by == Some("person") && !ledger.verdicts.iter().any(|v| v.by == "person") {
                state = State::NeedsReview;
                why = Some("judged by a person, who has not signed it".into());
            }
            if state == State::NotVerified {
                why = Some(match (judged_by, now.is_empty()) {
                    (Some(j), _) => format!("waiting for a {j} verdict"),
                    (None, true) => "no artifact cites it".to_string(),
                    (None, false) => format!("{} artifact(s) cite it; no verdict recorded", now.len()),
                });
            }
            out.push(RuleStatus { reference, state, by, why });
        }
    }
    out
}

pub fn print(rows: &[RuleStatus]) {
    let w = rows.iter().map(|r| r.reference.len()).max().unwrap_or(0);
    let count = |s: State| rows.iter().filter(|r| r.state == s).count();
    let mut sorted: Vec<&RuleStatus> = rows.iter().collect();
    sorted.sort_by(|a, b| (a.state, &a.reference).cmp(&(b.state, &b.reference)));
    for r in sorted {
        let (mark, label) = match r.state {
            State::Passed => ("✓", "passed"),
            State::Failed => ("✗", "failed"),
            State::Stale => ("⟳", "stale"),
            State::NeedsReview => ("👁", "needs review"),
            State::NotVerified => ("·", "not verified"),
        };
        let by = if r.by.is_empty() { String::new() } else { format!(" ({})", r.by.join(", ")) };
        let why = r.why.as_deref().map(|w| format!(" — {w}")).unwrap_or_default();
        println!("{mark} {:w$}  {label}{by}{why}", r.reference);
    }
    println!(
        "\n{} rules: {} passed, {} failed, {} stale, {} need review, {} not verified",
        rows.len(),
        count(State::Passed),
        count(State::Failed),
        count(State::Stale),
        count(State::NeedsReview),
        count(State::NotVerified)
    );
}
