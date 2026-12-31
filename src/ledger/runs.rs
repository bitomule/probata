// implements: ledger
//! The runs that passed: one line for each, by the content it passed at, and nothing about a test, a rule or
//! a component. Every line is kept.
//!
//!   _runs/<xx>.txt   <content>            a complete run
//!                    <runner> <content>   the run apart of a runner that declares `inputs`
//!
//! `content` is what the run rests on (`crate::content`, `crate::methods::runs`) and `xx` its first two
//! digits, so runs of different contents rarely share a file. Lines are in order, one per run.

use std::collections::BTreeSet;

use super::store::{Remote, Store};

/// The folder of the lines. No component has this id: an id holds no underscore.
const FOLDER: &str = "_runs";
/// Where versions before 0.14 kept what each component and each target passed at.
const RETIRED: [&str; 3] = ["_components", "_components-2", "_targets"];

type Lines = BTreeSet<String>;

pub(crate) fn key(content: &str) -> String {
    format!("{FOLDER}/{}.txt", content.get(..2).unwrap_or("00"))
}

fn line(runner: Option<&str>, content: &str) -> String {
    runner.map_or_else(|| content.to_string(), |runner| format!("{runner} {content}"))
}

/// Whether `path`, below a root or below the top of the work tree, is a file of lines.
pub(crate) fn is_key(path: &str) -> bool {
    path.ends_with(".txt") && path.rsplit('/').nth(1) == Some(FOLDER)
}

/// Whether `path` is a file that versions before 0.14 wrote for a component or a target.
pub(crate) fn is_retired(path: &str) -> bool {
    path.ends_with(".txt") && path.split('/').any(|part| RETIRED.contains(&part))
}

fn is_content(text: &str) -> bool {
    text.len() >= 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn parse(text: &str) -> Result<Lines, String> {
    text.lines().map(|line| {
        let content = line.split_once(' ').map_or(line, |(runner, content)| if runner.is_empty() { "" } else { content });
        is_content(content).then(|| line.to_string()).ok_or_else(|| format!("`{line}` is not `[<runner>] <content>`"))
    }).collect()
}

fn text(lines: &Lines) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

/// The join of two versions of a file against their common base: every line of both, without those either side
/// took out.
pub fn join(base: &str, ours: &str, theirs: &str) -> Result<String, String> {
    let (base, ours, theirs) = (parse(base)?, parse(ours)?, parse(theirs)?);
    Ok(text(&ours.union(&theirs).filter(|l| !base.contains(*l) || (ours.contains(*l) && theirs.contains(*l))).cloned().collect()))
}

fn read(store: &Store, key: &str) -> Result<Lines, String> {
    let text = store.read(key)?.unwrap_or_default();
    parse(&text).map_err(|e| format!("invalid ledger: {}: {e}", store.shown(key)))
}

/// Whether a run passed at `content`: the complete one, or that of `runner`.
pub fn passed(store: &Store, runner: Option<&str>, content: &str) -> Result<bool, String> {
    Ok(read(store, &key(content))?.contains(&line(runner, content)))
}

pub fn add(store: &Store, runner: Option<&str>, content: &str) -> Result<(), String> {
    let key = key(content);
    let mut lines = read(store, &key)?;
    lines.insert(line(runner, content));
    store.write(&key, &text(&lines))
}

pub fn remove(store: &Store, runner: Option<&str>, content: &str) -> Result<(), String> {
    let key = key(content);
    let mut lines = read(store, &key)?;
    if !lines.remove(&line(runner, content)) {
        return Ok(());
    }
    if lines.is_empty() { store.remove(&key) } else { store.write(&key, &text(&lines)) }
}

/// Whether the run of `runner` passed at any content.
pub fn known(store: &Store, runner: &str) -> Result<bool, String> {
    let start = format!("{runner} ");
    for key in store.keys()?.iter().filter(|k| is_key(k)) {
        if read(store, key)?.iter().any(|line| line.starts_with(&start)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `files`, a ledger by key, says that the run passed at `content`.
pub(crate) fn holds(files: &Remote, runner: Option<&str>, content: &str) -> bool {
    files.get(&key(content)).and_then(|text| parse(&text).ok()).is_some_and(|lines| lines.contains(&line(runner, content)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(contents: &[&str]) -> String {
        text(&contents.iter().map(|c| c.rsplit_once(' ').map_or(c.repeat(40), |(runner, c)| format!("{runner} {}", c.repeat(40)))).collect())
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches
    #[test]
    fn the_join_keeps_every_run_of_both_sides_and_none_that_one_took_out() {
        assert_eq!(join(&lines(&["1"]), &lines(&["1", "2"]), &lines(&["1", "look 3"])).unwrap(), lines(&["1", "2", "look 3"]));
        assert_eq!(join(&lines(&["1"]), "", &lines(&["1", "2"])).unwrap(), lines(&["2"]), "a run that failed later on one side is gone");
        assert_eq!(join("", &lines(&["1"]), &lines(&["1"])).unwrap(), lines(&["1"]));
        let many: Vec<String> = (0..200).map(|n| format!("{n:040x}")).collect();
        let (ours, theirs) = many.split_at(100);
        let side = |all: &[String]| all.iter().map(|c| format!("{c}\n")).collect::<String>();
        assert_eq!(join("", &side(ours), &side(theirs)).unwrap().lines().count(), 200);
    }

    // spec: ledger/a-complete-run-keeps-one-line
    #[test]
    fn a_file_with_anything_else_is_refused() {
        for bad in ["shop", "shop abc", "\n", &format!(" {}", "1".repeat(40)), &format!("a b {}", "1".repeat(40))] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(text(&parse(&lines(&["1", "look 2"])).unwrap()), lines(&["1", "look 2"]));
    }
}
