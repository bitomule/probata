// implements: library
//! How a component that is too large (W119) could be split: its spec files, joined while they fit in
//! one component by how often what they hold changed in the same commits, each with the code that
//! changed with it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::changes;
use crate::limits::{MAX_FILES, MAX_RULES, rules_of};
use crate::model::Component;
use crate::sections;
use crate::snapshot::below;

/// How many commits back are read.
const COMMITS: usize = 1000;
/// A part with fewer rules joins the one it changes most with, however seldom.
const SMALL: usize = 10;
/// The share of the commits of two larger parts that must be of both to join them.
const TOGETHER: f64 = 1.0 / 3.0;
/// The files of a part that are named.
const NAMED: usize = 3;

/// A set of commits, a bit for each.
type Commits = Vec<u64>;

fn both(a: &Commits, b: &Commits) -> f64 {
    let count = |f: fn(u64, u64) -> u64| a.iter().zip(b).map(|(a, b)| f(*a, *b).count_ones()).sum::<u32>();
    match count(|a, b| a | b) {
        0 => 0.0,
        all => f64::from(count(|a, b| a & b)) / f64::from(all),
    }
}

/// Which of the last commits changed each file under a root; empty without history.
#[derive(Default)]
pub struct History {
    files: BTreeMap<String, Commits>,
    commits: usize,
}

impl History {
    pub fn read(root: &Path) -> History {
        let last = format!("--max-count={COMMITS}");
        let args = ["log", &last, "--no-merges", "--no-renames", "--relative", "--name-only", "-z", "--format=%x01"];
        let said = changes::git(root, &args, None).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let mut history = History::default();
        for commit in said.split('\u{1}').skip(1) {
            let (word, bit) = (history.commits / 64, history.commits % 64);
            for file in commit.split('\0').map(|f| f.trim_start_matches('\n')).filter(|f| !f.is_empty()) {
                history.files.entry(file.into()).or_insert_with(History::none)[word] |= 1 << bit;
            }
            history.commits += 1;
        }
        history
    }

    fn none() -> Commits {
        vec![0; COMMITS.div_ceil(64)]
    }

    fn of<'a>(&self, files: impl Iterator<Item = &'a String>) -> Commits {
        let mut out = History::none();
        for changed in files.filter_map(|f| self.files.get(f)) {
            out.iter_mut().zip(changed).for_each(|(o, c)| *o |= c);
        }
        out
    }
}

struct Part {
    specs: Vec<String>,
    rules: usize,
    files: BTreeSet<String>,
    commits: Commits,
}

impl Part {
    fn joins(&self, other: &Part) -> Option<f64> {
        let fits = self.rules + other.rules <= MAX_RULES && self.files.union(&other.files).count() <= MAX_FILES;
        let near = both(&self.commits, &other.commits);
        let small = !self.specs.is_empty() && self.rules.min(other.rules) < SMALL;
        (fits && near > 0.0 && (small || near >= TOGETHER)).then_some(near)
    }

    fn join(&mut self, other: Part) {
        self.specs.extend(other.specs);
        self.rules += other.rules;
        self.files.extend(other.files);
        self.commits.iter_mut().zip(other.commits).for_each(|(a, b)| *a |= b);
    }

    fn text(&self) -> String {
        let specs: Vec<String> = self.specs.iter().map(|s| format!("`{s}`")).collect();
        let alone = if self.rules > MAX_RULES { ", too many for one component: split the file too" } else { "" };
        let files = if self.files.is_empty() { String::new() } else { format!("; {}", named(&self.files)) };
        format!("{} ({}{alone}{files})", specs.join(" + "), counted(self.rules, "rule"))
    }
}

fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn named(files: &BTreeSet<String>) -> String {
    let shown: Vec<&str> = files.iter().take(NAMED).map(String::as_str).collect();
    match files.len().saturating_sub(NAMED) {
        0 => shown.join(", "),
        more => format!("{} and {}", shown.join(", "), counted(more, "more file")),
    }
}

/// Leaves out of every part the commits that changed most of them: they say nothing of which go together.
fn without_sweeping_commits(parts: &mut [Part]) {
    for at in 0..COMMITS {
        let (word, bit) = (at / 64, 1u64 << (at % 64));
        if parts.iter().filter(|p| p.commits[word] & bit != 0).count() * 2 > parts.len() {
            parts.iter_mut().for_each(|p| p.commits[word] &= !bit);
        }
    }
}

/// Joins the two parts that change most together until no two that fit do.
fn joined(mut parts: Vec<Part>) -> Vec<Part> {
    loop {
        let mut best: Option<(f64, usize, usize)> = None;
        for (i, a) in parts.iter().enumerate() {
            for (j, b) in parts.iter().enumerate().skip(i + 1) {
                if let Some(near) = a.joins(b).filter(|near| best.is_none_or(|(most, ..)| *near > most)) {
                    best = Some((near, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else { return parts };
        let other = parts.remove(j);
        parts[i].join(other);
    }
}

/// A sentence that says how to split `c`. `marked` is each reference to it, or to one of its rules, with
/// the files that implement it.
pub fn suggestion(root: &Path, c: &Component, marked: &[(&String, &BTreeSet<String>)], history: &History) -> String {
    let plain = |f: &String| sections::split(f).0.to_string();
    let path_of = |f: &str| below(root, Path::new(f)).unwrap_or_else(|| f.to_string());
    let mut by_spec: BTreeMap<String, Part> = BTreeMap::new();
    for (reference, file) in rules_of(c) {
        let spec = path_of(file);
        let part = by_spec.entry(spec.clone()).or_insert_with(|| Part { specs: vec![spec], rules: 0, files: BTreeSet::new(), commits: vec![] });
        part.rules += 1;
        part.files.extend(marked.iter().filter(|(r, _)| **r == reference).flat_map(|(_, files)| files.iter().map(plain)));
    }
    let all: BTreeSet<String> = marked.iter().flat_map(|(_, files)| files.iter().map(plain)).collect();
    let basis = if history.commits == 0 { String::new() } else { format!(" and by what changed together in the last {} commits", history.commits) };
    if by_spec.len() < 2 {
        return of_one_spec_file(&all, history);
    }

    let mut parts: Vec<Part> = by_spec.into_values().collect();
    for part in &mut parts {
        part.commits = history.of(part.specs.iter().chain(&part.files));
    }
    without_sweeping_commits(&mut parts);
    let mut parts = joined(parts);

    let placed: BTreeSet<String> = parts.iter().flat_map(|p| p.files.iter().cloned()).collect();
    let mut loose = BTreeSet::new();
    for file in all.difference(&placed) {
        let changed = history.of(std::iter::once(file));
        let mut nearest: Option<(f64, usize)> = None;
        for (i, part) in parts.iter().enumerate().filter(|(_, p)| p.files.len() < MAX_FILES) {
            let near = both(&changed, &part.commits);
            if near > nearest.map_or(0.0, |(most, _)| most) {
                nearest = Some((near, i));
            }
        }
        match nearest {
            Some((_, i)) => {
                parts[i].files.insert(file.clone());
            }
            None => {
                loose.insert(file.clone());
            }
        }
    }
    let mut out = format!("split it by spec file{basis}: {}", parts.iter().map(Part::text).collect::<Vec<_>>().join("; "));
    if !loose.is_empty() {
        out.push_str(&format!("; still to place: {}", named(&loose)));
    }
    out
}

/// A component written in one spec file has no parts to name, only the code that goes together.
fn of_one_spec_file(files: &BTreeSet<String>, history: &History) -> String {
    let mut parts: Vec<Part> = files.iter().map(|f| Part { specs: vec![], rules: 0, files: BTreeSet::from([f.clone()]), commits: history.of(std::iter::once(f)) }).collect();
    without_sweeping_commits(&mut parts);
    let together: Vec<String> = joined(parts).into_iter().filter(|p| p.files.len() > 1).map(|p| named(&p.files)).collect();
    let first = "its rules are all in one spec file: split that file, and give each part the code it is about";
    if together.is_empty() {
        return first.into();
    }
    format!("{first}. Files that changed together in the last {} commits: {}", history.commits, together.join("; "))
}
