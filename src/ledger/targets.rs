// implements: ledger
//! What each target of a runner passed at: one line per target with the last fingerprints its runner
//! gave it when it passed, newest first, at most `lines::KEEP_STATES`. The oldest goes when there is no
//! room: a target that comes back to it runs again.
//!
//!   _targets/<runner>/<xx>.txt   <target> <fingerprint> [<fingerprint>…]
//!
//! `<runner>` is the extension that runs them, whatever the runners that use it are called, or the name of a runner of
//! the project's own.
//! `xx` are the first two hexadecimal digits of the BLAKE3 of the target.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::lines::{self, Lines};
use super::store::Store;

/// The folder of the lines. No component has this id: an id holds no underscore.
pub const FOLDER: &str = "_targets";

/// A target as its runner names it, at the fingerprint it has now or ran at.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub fingerprint: String,
    /// Whether it passed; what only says the present fingerprint leaves it out.
    #[serde(default)]
    pub passed: bool,
}

/// The file that holds the line of `target`.
pub fn key(runner: &str, target: &str) -> String {
    format!("{FOLDER}/{runner}/{}.txt", &blake3::hash(target.as_bytes()).to_hex()[..2])
}

/// Whether `key` is a file of targets.
pub(crate) fn is_key(key: &str) -> bool {
    key.ends_with(".txt") && key.rsplit('/').nth(2) == Some(FOLDER)
}

/// The join of two versions of a file against their common base, as `lines::join`, with the
/// fingerprints each line keeps.
pub(crate) fn join(base: &str, ours: &str, theirs: &str) -> Result<String, String> {
    lines::trimmed(&lines::join(base, ours, theirs)?, &BTreeMap::new())
}

/// Refuses targets no line can hold, and one that comes twice.
pub(crate) fn check(targets: &[Target]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for t in targets {
        if t.id.is_empty() || t.id.contains(char::is_whitespace) || !lines::is_state(&t.fingerprint) {
            return Err(format!("target `{}` needs a name without spaces and a fingerprint of {} lowercase hexadecimal digits", t.id, lines::STATE));
        }
        if !seen.insert(&t.id) {
            return Err(format!("target `{}` is reported twice", t.id));
        }
    }
    Ok(())
}

/// The fingerprints each target of `runner` passed at.
pub fn passed(store: &Store, runner: &str) -> Result<Lines, String> {
    let folder = format!("{FOLDER}/{runner}/");
    let mut all = Lines::new();
    for key in store.keys()?.into_iter().filter(|k| k.starts_with(&folder) && is_key(k)) {
        all.extend(store.lines(&key)?.iter().map(|(target, held)| (target.clone(), held.clone())));
    }
    Ok(all)
}

/// Records what a run of `runner` gave: a pass adds its fingerprint to the line of the target, and a
/// failure takes it out.
pub(crate) fn record(store: &Store, runner: &str, targets: &[Target]) -> Result<(), String> {
    let mut files: BTreeMap<String, Vec<&Target>> = BTreeMap::new();
    for t in targets {
        files.entry(key(runner, &t.id)).or_default().push(t);
    }
    for (key, targets) in files {
        let mut held = (*store.lines(&key)?).clone();
        for t in targets {
            let line = held.entry(t.id.clone()).or_default();
            if !t.passed {
                line.retain(|f| *f != t.fingerprint);
            } else if !line.contains(&t.fingerprint) {
                line.insert(0, t.fingerprint.clone());
                line.truncate(lines::KEEP_STATES);
            }
        }
        match lines::text(&held) {
            text if text.is_empty() => store.remove(&key)?,
            text => store.write(&key, &text)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::store;

    fn hex(n: usize) -> String {
        format!("{n:024x}")
    }

    fn target(n: usize, passed: bool) -> Target {
        Target { id: "//a:test".into(), fingerprint: hex(n), passed }
    }

    // spec: ledger/a-target-keeps-the-last-fingerprints-it-passed-at
    #[test]
    fn a_line_keeps_the_last_passes_and_loses_the_one_that_fails() {
        let root = crate::verify::tests::repo("target-lines", &[]);
        let store = store::open(&root).unwrap();
        let line = || passed(&store, "bazel").unwrap().remove("//a:test").unwrap_or_default();
        record(&store, "bazel", &[target(0, false)]).unwrap();
        assert!(store.keys().unwrap().is_empty(), "a failure alone writes nothing");
        for n in 1..=lines::KEEP_STATES + 1 {
            record(&store, "bazel", &[target(n, true)]).unwrap();
        }
        assert_eq!(line(), (2..=lines::KEEP_STATES + 1).rev().map(hex).collect::<Vec<_>>());
        record(&store, "bazel", &[target(9, false)]).unwrap();
        assert!(line().len() == lines::KEEP_STATES - 1 && !line().contains(&hex(9)));
        assert!(passed(&store, "other").unwrap().is_empty(), "a runner reads its own targets");
        std::fs::remove_dir_all(&root).unwrap();
    }

    // spec: ledger/a-target-keeps-the-last-fingerprints-it-passed-at
    #[test]
    fn a_join_keeps_both_sides_and_what_one_took_out_stays_out() {
        let of = |states: Vec<usize>| format!("//a:test {}\n", states.into_iter().map(hex).collect::<Vec<_>>().join(" "));
        let key = key("bazel", "//a:test");
        let join = |base: Vec<usize>, ours: Vec<usize>, theirs: Vec<usize>| super::super::join_from(&key, &of(base), &of(ours), &of(theirs)).unwrap();
        assert_eq!(join(vec![1, 2], vec![3, 1, 2], vec![4, 1]), of(vec![3, 4, 1]));
        let full = join(vec![1], (10..25).chain([1]).collect(), (30..45).chain([1]).collect());
        assert_eq!(lines::parse(&full).unwrap()["//a:test"].len(), lines::KEEP_STATES);
    }

    // spec: ledger/a-target-keeps-the-last-fingerprints-it-passed-at
    #[test]
    fn a_target_no_line_can_hold_is_refused() {
        let of = |id: &str, fingerprint: String| Target { id: id.into(), fingerprint, passed: true };
        for wrong in [of("a b", hex(1)), of("", hex(1)), of("a", "xyz".into()), of("a", hex(1).to_uppercase() + "A")] {
            assert!(check(&[wrong]).is_err());
        }
        assert!(check(&[of("a", hex(1)), of("a", hex(2))]).unwrap_err().contains("twice"));
        assert_eq!(check(&[of("a", hex(1)), of("b", hex(1))]), Ok(()));
    }
}
