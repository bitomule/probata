// implements: ledger
//! What this clone knows and never shares: what the last runs at each content gave, test by test, and what
//! the last results rested on, which `validate --why` compares with what they rest on now.
//!
//!   runs/<runner>/<content>.json         what a run gave (`Outcome`); `_complete` for the complete run
//!   inputs/<key>                         {fingerprint, inputs} of the last result of a ledger file, or of
//!                                        the last pass of the run apart of a runner
//!   changes                              an id of the file, then the component of each write of the
//!                                        judgments, in order: what a snapshot of a validation reads to
//!                                        know which components to look at again
//!
//! It lives in the git folder every worktree of a clone shares, or in `.probata/runs/` outside git.
//! Losing it loses no pass.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Input;

/// How many contents keep what a run gave there.
const KEEP_RUNS: usize = 16;
/// The size from which the file of changes starts again, with another id.
const LONGEST: u64 = 4 << 20;

/// A file a test left, by path and digest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Artifact {
    pub path: String,
    pub digest: String,
}

/// What a check gave in a run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Tested {
    pub passed: bool,
    #[serde(default)]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<Artifact>,
}

/// A test no check cites that failed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Uncited {
    pub runner: String,
    pub id: String,
    #[serde(default)]
    pub detail: String,
}

/// What a run gave.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Outcome {
    /// Whether every test of the run ran, not only those of one component.
    pub whole: bool,
    pub checks: BTreeMap<String, Tested>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<Uncited>,
}

impl Outcome {
    /// Whether a test failed.
    pub fn red(&self) -> bool {
        !self.failed.is_empty() || self.checks.values().any(|c| !c.passed)
    }

    pub fn green(&self) -> bool {
        self.whole && !self.red()
    }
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
    /// Says that something of the ledger file `key` was written. A snapshot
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

    fn outcome_file(&self, runner: Option<&str>, content: &str) -> PathBuf {
        self.dir.join("runs").join(runner.unwrap_or("_complete")).join(format!("{content}.json"))
    }

    /// What the last run at `content` gave in this clone.
    pub fn outcome(&self, runner: Option<&str>, content: &str) -> Option<Outcome> {
        serde_json::from_str(&std::fs::read_to_string(self.outcome_file(runner, content)).ok()?).ok()
    }

    pub fn keep(&self, runner: Option<&str>, content: &str, outcome: &Outcome) -> Result<(), String> {
        let path = self.outcome_file(runner, content);
        if !path.exists() {
            prune(path.parent().unwrap(), KEEP_RUNS);
        }
        super::write_file(&path, outcome)
    }

    pub fn forget(&self, runner: Option<&str>, content: &str) -> Result<(), String> {
        let path = self.outcome_file(runner, content);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
            _ => Ok(()),
        }
    }

    fn rested_file(&self, key: &str) -> PathBuf {
        self.dir.join("inputs").join(if key.ends_with(".json") { key.to_string() } else { format!("{key}.json") })
    }

    /// What the last result this clone recorded of the ledger file `key` rested on.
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

    #[test]
    fn what_was_written_since_a_place_is_known_until_the_file_is_another() {
        let scratch = Scratch::new("changes");
        let local = &scratch.0;
        local.rest("shop/methods/hold/look.json", "f", &[]).unwrap();
        let here = local.position().unwrap();
        assert_eq!(local.since(&here), Some(BTreeSet::new()));
        local.rest("pay/methods/charge/look.json", "f", &[]).unwrap();
        local.rest("bank/methods/transfer/look.json", "f", &[]).unwrap();
        assert_eq!(local.since(&here), Some(BTreeSet::from(["bank".to_string(), "pay".to_string()])));
        std::fs::remove_file(local.dir.join("changes")).unwrap();
        assert_eq!(local.since(&here), None);
        local.rest("shop/methods/hold/look.json", "g", &[]).unwrap();
        assert_eq!(local.since(&here), None);
    }

    // spec: verification/results-say-what-they-rest-on/a-red-test-validates-no-rule
    #[test]
    fn what_a_run_gave_is_kept_by_content_for_the_last_ones() {
        let scratch = Scratch::new("runs");
        let local = &scratch.0;
        let red = Outcome { whole: true, checks: BTreeMap::from([("shop/hold[unit]".into(), Tested { detail: "broke".into(), ..Default::default() })]), failed: vec![] };
        for i in 0..KEEP_RUNS + 5 {
            local.keep(None, &format!("c{i}"), &red).unwrap();
        }
        assert_eq!(std::fs::read_dir(local.dir.join("runs/_complete")).unwrap().count(), KEEP_RUNS);
        let last = format!("c{}", KEEP_RUNS + 4);
        assert_eq!(local.outcome(None, &last).unwrap().checks["shop/hold[unit]"].detail, "broke");
        assert!(local.outcome(Some("look"), &last).is_none(), "the run of a runner is another");
        local.forget(None, &last).unwrap();
        assert!(local.outcome(None, &last).is_none());
    }
}
