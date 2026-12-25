// implements: ledger
//! What this clone knows and never shares: the result of each test of a component at a state,
//! until the component passes whole and its line says so, and what the last results rested on,
//! which `validate --why` compares with what they rest on now.
//!
//!   progress/<component>/<state>.jsonl   {check, verdict, evidence}, one per result, the last counts
//!   inputs/<component>.json              {fingerprint, inputs} of the component's last result
//!   inputs/<key>                         {fingerprint, inputs} of the last result of a ledger file
//!   changes                              an id of the file, then the component of each write of the
//!                                        others, in order: what a snapshot of a validation reads to
//!                                        know which components to look at again
//!
//! It lives in the git folder every worktree of a clone shares, or in `.probata/runs/` outside git.
//! Losing it loses no pass: at most what a component had passed so far runs again.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Input;

/// How many states of a component keep their results.
const KEEP_LOGS: usize = 16;
/// The verdict of the record that says the ledger holds the state: from there on the results
/// before it only tell their evidence, and whether the state holds is the ledger's to say.
const SHARED: &str = "shared";
/// The size from which the file of changes starts again, with another id.
const LONGEST: u64 = 4 << 20;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Record {
    pub check: String,
    pub verdict: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    #[serde(skip)]
    pub shared: bool,
}

/// What a result rested on.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Rested {
    pub fingerprint: String,
    pub inputs: Vec<Input>,
}

/// A place in the file of changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Position {
    id: String,
    at: usize,
}

pub(crate) struct Local {
    pub dir: PathBuf,
}

impl Local {
    /// Says that something of `key`, a component or a ledger file of one, was written. A snapshot
    /// that cannot learn of a write must not be believed, so failing to say it is an error.
    fn changed(&self, key: &str) -> Result<(), String> {
        let path = self.dir.join("changes");
        let component = key.split('/').next().unwrap_or_default();
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > LONGEST) {
            let _ = std::fs::remove_file(&path);
        }
        self.name_changes()
            .and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(&path))
            .and_then(|mut f| f.write_all(format!("{component}\n").as_bytes()))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn changes(&self) -> std::io::Result<String> {
        std::fs::read_to_string(self.dir.join("changes"))
    }

    /// Makes the file of changes when there is none.
    fn name_changes(&self) -> std::io::Result<()> {
        if self.dir.join("changes").exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir)?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        // Written whole before it has its name, and never over the one another process made.
        let made = self.dir.join(format!("changes.{}.{now}.{:?}.tmp", std::process::id(), std::thread::current().id()));
        std::fs::write(&made, format!("{now}-{}\n", std::process::id()))?;
        let named = std::fs::hard_link(&made, self.dir.join("changes"));
        let _ = std::fs::remove_file(&made);
        named.or_else(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { Ok(()) } else { Err(e) })
    }

    /// The end of the file of changes.
    pub fn position(&self) -> std::io::Result<Position> {
        self.name_changes()?;
        let text = self.changes()?;
        Ok(Position { id: text.lines().next().unwrap_or_default().into(), at: text.len() })
    }

    /// The components written since `position`; none when the file is another one.
    pub fn since(&self, position: &Position) -> Option<BTreeSet<String>> {
        let text = self.changes().ok()?;
        if text.lines().next() != Some(position.id.as_str()) {
            return None;
        }
        Some(text.get(position.at..)?.lines().map(str::to_string).collect())
    }

    fn log_file(&self, component: &str, state: &str) -> PathBuf {
        self.dir.join("progress").join(component).join(format!("{state}.jsonl"))
    }

    /// The last result of each check of `component` at `state`.
    pub fn log(&self, component: &str, state: &str) -> Result<BTreeMap<String, Record>, String> {
        let path = self.log_file(component, state);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut log: BTreeMap<String, Record> = BTreeMap::new();
        // A line cut short by a crash says nothing: its check runs again.
        for record in text.lines().filter_map(|l| serde_json::from_str::<Record>(l).ok()) {
            if record.verdict == SHARED {
                log.values_mut().for_each(|r| r.shared = true);
            } else {
                log.insert(record.check.clone(), record);
            }
        }
        Ok(log)
    }

    /// Adds results in one write, so what several processes add at once is kept whole.
    pub fn append(&self, component: &str, state: &str, records: &[Record]) -> Result<(), String> {
        let path = self.log_file(component, state);
        let failed = |e: std::io::Error| format!("{}: {e}", path.display());
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).map_err(failed)?;
        if !path.exists() {
            prune(dir, KEEP_LOGS);
        }
        let text: String = records.iter().map(|r| serde_json::to_string(r).unwrap() + "\n").collect();
        std::fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(failed)?;
        self.changed(component)
    }

    /// Says that the ledger holds `state`.
    pub fn share(&self, component: &str, state: &str) -> Result<(), String> {
        if self.log(component, state)?.values().all(|r| r.shared) {
            return Ok(());
        }
        self.append(component, state, &[Record { verdict: SHARED.into(), ..Default::default() }])
    }

    fn rested_file(&self, key: &str) -> PathBuf {
        self.dir.join("inputs").join(if key.ends_with(".json") { key.to_string() } else { format!("{key}.json") })
    }

    /// What the last result this clone recorded of `key`, a component or a ledger file, rested on.
    pub fn rested(&self, key: &str) -> Option<Rested> {
        serde_json::from_str(&std::fs::read_to_string(self.rested_file(key)).ok()?).ok()
    }

    pub fn rest(&self, key: &str, fingerprint: &str, inputs: &[Input]) -> Result<(), String> {
        if self.rested(key).is_some_and(|r| r.fingerprint == fingerprint) {
            return Ok(());
        }
        super::write_file(&self.rested_file(key), &Rested { fingerprint: fingerprint.into(), inputs: inputs.to_vec() })?;
        self.changed(key)
    }
}

/// Makes room for one more file in a folder that keeps `keep`: the oldest go.
pub(crate) fn prune(dir: &Path, keep: usize) {
    let mut logs: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    logs.sort();
    let excess = (logs.len() + 1).saturating_sub(keep);
    for (_, path) in logs.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(Local);

    impl Scratch {
        fn new(name: &str) -> Self {
            let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
            let dir = base.join(format!("probata-local-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Scratch(Local { dir })
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.dir);
        }
    }

    fn result(check: &str, verdict: &str) -> Record {
        Record { check: check.into(), verdict: verdict.into(), ..Default::default() }
    }

    // spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at [unit]
    #[test]
    fn the_last_result_of_each_check_counts_until_the_ledger_holds_the_state() {
        let scratch = Scratch::new("log");
        let local = &scratch.0;
        local.append("shop", "s1", &[result("a", "unmet"), result("b", "met")]).unwrap();
        local.append("shop", "s1", &[result("a", "met")]).unwrap();
        let read = |state: &str| local.log("shop", state).unwrap().into_values().map(|r| (r.check, r.verdict, r.shared)).collect::<Vec<_>>();
        assert_eq!(read("s1"), [("a".to_string(), "met".to_string(), false), ("b".to_string(), "met".to_string(), false)]);
        assert!(read("s2").is_empty());
        local.share("shop", "s1").unwrap();
        local.append("shop", "s1", &[result("a", "unmet")]).unwrap();
        assert_eq!(read("s1"), [("a".to_string(), "unmet".to_string(), false), ("b".to_string(), "met".to_string(), true)]);
    }

    #[test]
    fn what_was_written_since_a_place_is_known_until_the_file_is_another() {
        let scratch = Scratch::new("changes");
        let local = &scratch.0;
        local.append("shop", "s1", &[result("a", "met")]).unwrap();
        let here = local.position().unwrap();
        assert_eq!(local.since(&here), Some(BTreeSet::new()));
        local.append("pay", "s1", &[result("a", "met")]).unwrap();
        local.rest("bank/methods/transfer/look.json", "f", &[]).unwrap();
        assert_eq!(local.since(&here), Some(BTreeSet::from(["bank".to_string(), "pay".to_string()])));
        std::fs::remove_file(local.dir.join("changes")).unwrap();
        assert_eq!(local.since(&here), None);
        local.append("shop", "s2", &[result("a", "met")]).unwrap();
        assert_eq!(local.since(&here), None);
    }

    #[test]
    fn a_component_keeps_a_bounded_number_of_logs() {
        let scratch = Scratch::new("prune");
        for i in 0..KEEP_LOGS + 5 {
            scratch.0.append("shop", &format!("s{i}"), &[result("a", "met")]).unwrap();
        }
        assert_eq!(std::fs::read_dir(scratch.0.dir.join("progress/shop")).unwrap().count(), KEEP_LOGS);
        assert_eq!(scratch.0.log("shop", &format!("s{}", KEEP_LOGS + 4)).unwrap().len(), 1);
    }
}
