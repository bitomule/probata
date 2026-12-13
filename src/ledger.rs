//! The ledger: what verified each test file and judged rule, as fingerprints only (no dates, no names,
//! no free text), in small files committed with the code:
//!
//!   .probata/ledger/<component>/tests/<file>.json     {"format":1,"passes":["<fp>", …]}
//!   .probata/ledger/<component>/passes/<rule>.json    {"format":1,"passes":["<fp>", …]}  (typed rules)
//!   .probata/ledger/<component>/adequate/<rule>.json  {"format":1,"entries":[{fingerprint, verdict, evidence}]}
//!   .probata/ledger/<component>/judged/<rule>.json    {"format":1,"entries":[{fingerprint, verdict, evidence}]}
//!
//! Each file keeps the last `KEEP` fingerprints, newest first, so branches that verify in parallel
//! add to each other instead of overwriting. `probata merge-ledger` joins two versions for git:
//! newest of each side in turn, duplicates once, and on the same fingerprint `unmet` wins.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

pub const KEEP: usize = 8;
pub const FORMAT: u32 = 1;
pub const ATTRIBUTE: &str = ".probata/ledger/** merge=probata-ledger";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SuiteEntry {
    pub format: u32,
    pub passes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Judgement {
    pub fingerprint: String,
    /// met or unmet.
    pub verdict: String,
    /// `blake3:<hash>` of each file the judgement rests on.
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct JudgedEntry {
    pub format: u32,
    pub entries: Vec<Judgement>,
}

/// The passes of one test file for one component: `tests/<path with / as __>.json`.
pub fn test_path(root: &Path, component: &str, file: &str) -> PathBuf {
    root.join(".probata/ledger").join(component).join("tests").join(format!("{}.json", file.replace('/', "__")))
}

/// The passes of a typed rule's evidence, run by its extension: `passes/<rule>.json`.
pub fn typed_path(root: &Path, component: &str, rule: &str) -> PathBuf {
    root.join(".probata/ledger").join(component).join("passes").join(format!("{rule}.json"))
}

pub fn adequate_path(root: &Path, component: &str, rule: &str) -> PathBuf {
    root.join(".probata/ledger").join(component).join("adequate").join(format!("{rule}.json"))
}

pub fn judged_path(root: &Path, component: &str, rule: &str) -> PathBuf {
    root.join(".probata/ledger").join(component).join("judged").join(format!("{rule}.json"))
}

pub fn read<T: for<'a> Deserialize<'a> + Default>(path: &Path) -> Result<T, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(s) => serde_json::from_str(&s).map_err(|e| format!("{}: not a ledger entry Probata can read: {e}", path.display())),
    }
}

pub fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(value).unwrap() + "\n";
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// Newest of each side in turn (ours first), each key once, at most KEEP.
fn alternate<T: Clone>(ours: &[T], theirs: &[T], key: impl Fn(&T) -> String) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    let mut seen = std::collections::HashSet::new();
    for i in 0..ours.len().max(theirs.len()) {
        for side in [ours, theirs] {
            if let Some(x) = side.get(i) {
                if seen.insert(key(x)) {
                    out.push(x.clone());
                }
            }
        }
    }
    out.truncate(KEEP);
    out
}

pub fn join_suites(ours: &SuiteEntry, theirs: &SuiteEntry) -> SuiteEntry {
    SuiteEntry { format: FORMAT, passes: alternate(&ours.passes, &theirs.passes, |p| p.clone()) }
}

pub fn join_judged(ours: &JudgedEntry, theirs: &JudgedEntry) -> JudgedEntry {
    let mut entries = alternate(&ours.entries, &theirs.entries, |j| j.fingerprint.clone());
    // The same fingerprint judged both ways: unmet wins, and the evidence of both is kept.
    for e in &mut entries {
        for other in ours.entries.iter().chain(&theirs.entries).filter(|o| o.fingerprint == e.fingerprint) {
            if other.verdict == "unmet" || (other.verdict == "incomplete" && e.verdict == "met") {
                e.verdict.clone_from(&other.verdict);
            }
            for ev in &other.evidence {
                if !e.evidence.contains(ev) {
                    e.evidence.push(ev.clone());
                }
            }
        }
    }
    JudgedEntry { format: FORMAT, entries }
}

/// Adds a newest fingerprint at the front.
pub fn add_pass(entry: &mut SuiteEntry, fp: &str) {
    entry.format = FORMAT;
    entry.passes.retain(|p| p != fp);
    entry.passes.insert(0, fp.to_string());
    entry.passes.truncate(KEEP);
}

pub fn add_judgement(entry: &mut JudgedEntry, j: Judgement) {
    entry.format = FORMAT;
    entry.entries.retain(|e| e.fingerprint != j.fingerprint);
    entry.entries.insert(0, j);
    entry.entries.truncate(KEEP);
}

/// git merge driver: `probata merge-ledger %O %A %B %P`. Writes the join into %A.
/// The base (%O) is not needed: the join of two histories does not depend on it.
pub fn merge_driver(args: &[String]) -> Result<(), String> {
    let [_base, ours, theirs, ..] = args else {
        return Err("usage: probata merge-ledger <base> <ours> <theirs> [path]".into());
    };
    let (ours, theirs) = (Path::new(ours), Path::new(theirs));
    let text_o = std::fs::read_to_string(ours).map_err(|e| e.to_string())?;
    let text_t = std::fs::read_to_string(theirs).map_err(|e| e.to_string())?;
    let joined = if let (Ok(a), Ok(b)) = (serde_json::from_str::<SuiteEntry>(&text_o), serde_json::from_str::<SuiteEntry>(&text_t)) {
        serde_json::to_string_pretty(&join_suites(&a, &b)).unwrap()
    } else if let (Ok(a), Ok(b)) = (serde_json::from_str::<JudgedEntry>(&text_o), serde_json::from_str::<JudgedEntry>(&text_t)) {
        serde_json::to_string_pretty(&join_judged(&a, &b)).unwrap()
    } else {
        // Leave ours untouched: git reports the conflict.
        return Err("invalid_ledger: one side is not a ledger entry Probata can read".into());
    };
    std::fs::write(ours, joined + "\n").map_err(|e| e.to_string())
}

/// Registers the merge driver in this repository's git config and makes sure .gitattributes
/// routes the ledger to it. Refuses a program that does not answer as Probata.
pub fn register(root: &Path, program: &str) -> Result<String, String> {
    let ok = Command::new(program).arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).starts_with("probata ")).unwrap_or(false);
    if !ok {
        return Err(format!("`{program}` does not answer as probata: give the path of the probata binary"));
    }
    let set = |key: &str, value: &str| {
        Command::new("git").arg("-C").arg(root).args(["config", key, value]).status().map(|s| s.success()).unwrap_or(false)
    };
    if !set("merge.probata-ledger.name", "Probata ledger join") || !set("merge.probata-ledger.driver", &format!("{program} merge-ledger %O %A %B %P")) {
        return Err(format!("{} is not a git repository", root.display()));
    }
    let attrs = root.join(".gitattributes");
    let current = std::fs::read_to_string(&attrs).unwrap_or_default();
    if !current.lines().any(|l| l.trim() == ATTRIBUTE) {
        let sep = if current.is_empty() || current.ends_with('\n') { "" } else { "\n" };
        std::fs::write(&attrs, format!("{current}{sep}{ATTRIBUTE}\n")).map_err(|e| e.to_string())?;
        return Ok(format!("registered `{program}` and added `{ATTRIBUTE}` to .gitattributes (commit it)"));
    }
    Ok(format!("registered `{program}`; .gitattributes already routes the ledger"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(p: &[&str]) -> SuiteEntry {
        SuiteEntry { format: 1, passes: p.iter().map(|x| x.to_string()).collect() }
    }

    // spec: ledger/keep-recent-passes-from-both-branches [unit]
    #[test]
    fn suites_join_alternating_newest_first_and_keep_eight() {
        assert_eq!(join_suites(&s(&["a2", "a1", "base"]), &s(&["b1", "base"])).passes, ["a2", "b1", "a1", "base"]);
        let many: Vec<String> = (0..10).map(|i| format!("x{i}")).collect();
        let m: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(join_suites(&s(&m), &s(&[])).passes.len(), KEEP);
    }

    // spec: ledger/keep-recent-passes-from-both-branches [unit]
    #[test]
    fn joining_with_itself_changes_nothing() {
        let a = s(&["a", "b"]);
        assert_eq!(join_suites(&a, &a), a);
    }

    // spec: ledger/a-rejection-survives-a-conflicting-approval [unit]
    #[test]
    fn on_the_same_fingerprint_unmet_wins() {
        let j = |v: &str, e: &str| JudgedEntry { format: 1, entries: vec![Judgement { fingerprint: "f".into(), verdict: v.into(), evidence: vec![e.into()] }] };
        let joined = join_judged(&j("met", "blake3:1"), &j("unmet", "blake3:2"));
        assert_eq!(joined.entries.len(), 1);
        assert_eq!(joined.entries[0].verdict, "unmet");
        assert_eq!(joined.entries[0].evidence, ["blake3:1", "blake3:2"]);
        for (weak, strong) in [("met", "incomplete"), ("incomplete", "unmet")] {
            let (a, b) = (j(weak, "a"), j(strong, "b"));
            assert_eq!(join_judged(&a, &b).entries[0].verdict, strong);
            assert_eq!(join_judged(&b, &a).entries[0].verdict, strong);
        }
    }

    // spec: ledger/refuse-unknown-ledger-fields [unit]
    #[test]
    fn unknown_fields_are_not_a_ledger_entry() {
        assert!(serde_json::from_str::<SuiteEntry>(r#"{"format":1,"passes":[],"note":"x"}"#).is_err());
    }
}
