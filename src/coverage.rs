//! `probata coverage`: which artifacts cite which rules, and the deletion test —
//! how much code no spec answers for.
//!
//! Deterministic by construction: only the files that count under the root (`folder::files`) are read,
//! paths are relative to that root, and ownership comes only from `owns`/`owns not`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use crate::model::Model;

/// `spec:` must follow one of these comment openers on its line. `//!` and `/*!` are Rust's
/// inner doc comments (`///` and `/**` already end in an opener); `#!` is a shebang, not one.
pub const COMMENT_OPENERS: &[&str] = &["//", "//!", "#", "--", "/*", "/*!", "*", "<!--", ";"];

/// What may close the comment of a mark, right after its reference.
pub const MARK_CLOSERS: &[&str] = &["*/", "-->"];

/// What a sentence may put after the reference of a mark, besides a closing `/`.
pub const MARK_PUNCTUATION: &[char] = &['.', ',', ';', ':', ')'];

// ---------- globs ----------

/// A file, a folder ending in `/` (everything under it), or a glob where `*` stays
/// inside one folder and `**` crosses folders.
pub fn path_matches(pattern: &str, path: &str) -> bool {
    if let Some(dir) = pattern.strip_suffix('/') {
        return path.len() > dir.len() && path.as_bytes()[dir.len()] == b'/' && path.starts_with(dir);
    }
    let Some(wild) = pattern.find(['*', '?']) else { return pattern == path };
    // What comes before the first wildcard is matched as written: most paths differ there.
    if !path.starts_with(&pattern[..wild]) {
        return false;
    }
    let p: Vec<&str> = pattern.split('/').collect();
    let s: Vec<&str> = path.split('/').collect();
    segments(&p, &s)
}

fn segments(p: &[&str], s: &[&str]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(&"**"), _) => (0..=s.len()).any(|k| segments(&p[1..], &s[k..])),
        (Some(pp), Some(ss)) => wildcard(&pp.chars().collect::<Vec<_>>(), &ss.chars().collect::<Vec<_>>()) && segments(&p[1..], &s[1..]),
        _ => false,
    }
}

fn wildcard(p: &[char], s: &[char]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some('*'), _) => wildcard(&p[1..], s) || (!s.is_empty() && wildcard(p, &s[1..])),
        (Some('?'), Some(_)) => wildcard(&p[1..], &s[1..]),
        (Some(a), Some(b)) if a == b => wildcard(&p[1..], &s[1..]),
        _ => false,
    }
}

// ---------- marks ----------

#[derive(Debug, Clone, Serialize)]
pub struct Mark {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    pub file: String,
    pub line: u32,
    #[serde(rename = "ref")]
    pub reference: String,
}

/// A comment opener followed by a spec mark for a rule or one of its parts.
#[cfg(test)]
pub fn marks_in(file: &str, text: &str) -> Vec<Mark> {
    scan_marks(file, text).0
}

/// Characters a reference is made of. Machine names are PascalCase: `checkout/Order/pay`.
fn is_ref_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '/'
}

/// Each `spec:` mark of a line: where its reference starts, the reference, and what follows it.
fn spec_words(line: &str) -> Vec<(usize, &str, &str)> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(off) = line[from..].find("spec:") {
        let at = from + off;
        from = at + 5;
        let before = line[..at].trim_end();
        if !COMMENT_OPENERS.iter().any(|o| before.ends_with(o)) {
            continue;
        }
        let rest = line[at + 5..].trim_start();
        let start = line.len() - rest.len();
        // The mark is the next word, without a comment closer or sentence punctuation after it.
        let word = rest.split_whitespace().next().unwrap_or_default();
        let word = MARK_CLOSERS.iter().find_map(|closer| word.strip_suffix(closer)).unwrap_or(word);
        let word = word.trim_end_matches(MARK_PUNCTUATION).trim_end_matches('/');
        if !word.is_empty() {
            out.push((start, word, rest));
        }
    }
    out
}

/// The byte ranges of the references the `spec:` marks of a line name.
pub fn mark_spans(line: &str) -> Vec<(usize, usize)> {
    spec_words(line).into_iter().filter(|(_, w, _)| w.chars().all(is_ref_char)).map(|(s, w, _)| (s, s + w.len())).collect()
}

/// The marks of a file, and the marks that hold characters no reference has (line, message).
pub fn scan_marks(file: &str, text: &str) -> (Vec<Mark>, Vec<(u32, String)>) {
    let (mut out, mut bad) = (vec![], vec![]);
    for (i, line) in text.lines().enumerate() {
        for (_, word, rest) in spec_words(line) {
            if let Some(c) = word.chars().find(|c| !is_ref_char(*c)) {
                bad.push((
                    i as u32 + 1,
                    format!("`spec: {word}` has `{c}`, which no reference has: a reference is kebab-case ids (and a PascalCase machine) joined by `/`"),
                ));
                continue;
            }
            let methods = listed_methods(rest);
            let reference = word.to_string();
            let mark = |method: Option<String>| Mark { method, file: file.to_string(), line: i as u32 + 1, reference: reference.clone() };
            if methods.is_empty() {
                out.push(mark(None));
            }
            out.extend(methods.into_iter().map(|m| mark(Some(m))));
        }
    }
    (out, bad)
}

/// The methods a mark names after its reference: `[unit]` or `[unit, cli]`, with a comment closer
/// allowed after the bracket. Nothing when the bracket is missing, unclosed or holds a name that
/// is not a method.
fn listed_methods(rest: &str) -> Vec<String> {
    let after_reference = rest.find(char::is_whitespace).map_or("", |at| &rest[at..]);
    let Some(inside) = after_reference.trim_start().strip_prefix('[').and_then(|s| s.split_once(']')).map(|x| x.0) else { return vec![] };
    let names: Vec<&str> = inside.split(',').map(str::trim).collect();
    if names.iter().all(|n| crate::model::is_kebab(n)) {
        let mut seen = BTreeSet::new();
        names.into_iter().filter(|n| seen.insert(*n)).map(str::to_owned).collect()
    } else {
        vec![]
    }
}

/// Keeps the first occurrence of each item, in order.
fn dedupe(v: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    v.retain(|x| seen.insert(x.clone()));
}

// ---------- report ----------

#[derive(Debug, Serialize)]
pub struct RuleCoverage {
    #[serde(rename = "ref")]
    pub reference: String,
    /// Artifacts that cite the rule.
    pub cited_by: Vec<Mark>,
}

/// A machine's events, each with how many marks cite it.
#[derive(Debug, Serialize)]
pub struct MachineCoverage {
    #[serde(rename = "ref")]
    pub reference: String,
    pub events: Vec<(String, usize)>,
}

#[derive(Debug, Serialize)]
pub struct FileCoverage {
    pub file: String,
    pub lines: usize,
    /// The component that owns it, if any.
    pub component: Option<String>,
    /// Rules and events the file cites.
    pub cites: Vec<String>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub implements: Vec<String>,
    /// Left out of the deletion test.
    pub exempt: bool,
}

#[derive(Debug, Serialize)]
pub struct Problem {
    pub file: String,
    pub line: u32,
    pub code: &'static str,
    pub message: String,
    /// `error` or `warning`; only errors make `coverage` fail.
    pub severity: &'static str,
}

impl Problem {
    fn error(file: String, line: u32, code: &'static str, message: String) -> Self {
        Self { file, line, code, message, severity: "error" }
    }
    fn warning(file: String, line: u32, code: &'static str, message: String) -> Self {
        Self { file, line, code, message, severity: "warning" }
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub root: String,
    pub counted_files: usize,
    pub rules: Vec<RuleCoverage>,
    pub machines: Vec<MachineCoverage>,
    pub files: Vec<FileCoverage>,
    pub problems: Vec<Problem>,
    /// Every mark that names something declared. Verification reads only the files it needs
    /// (`verify::context`); a test checks that it finds these.
    #[serde(skip)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub marks: Vec<Mark>,
}

impl Report {
    /// (rule-linked, owned only, no spec) as (files, lines).
    pub fn tiers(&self) -> [(usize, usize); 3] {
        let mut t = [(0, 0); 3];
        for f in self.files.iter().filter(|f| !f.exempt) {
            let i = if !f.cites.is_empty() || !f.implements.is_empty() { 0 } else if f.component.is_some() { 1 } else { 2 };
            t[i].0 += 1;
            t[i].1 += f.lines;
        }
        t
    }
}

/// C001: every `owns` and `owns not` must match a counted file; reported where it is declared.
fn unmatched_owns(model: &Model, files: &[String]) -> Vec<Problem> {
    let mut out = vec![];
    for c in model.components.values() {
        let all = c.owns.iter().map(|o| (o, "owns")).chain(c.owns_not.iter().map(|o| (o, "owns not")));
        for (o, kw) in all {
            if !files.iter().any(|f| path_matches(&o.path, f)) {
                out.push(Problem::error(
                    o.loc.file.clone(),
                    o.loc.line,
                    "C001",
                    format!("`{kw} {}` of `{}` matches no file that counts", o.path, c.id),
                ));
            }
        }
    }
    out
}

/// C012: a scope that matches no file that counts; C013: a `regenerates` that matches none or a file
/// its component does not own; C014: a boundary contract that is not a file that counts.
fn unmatched_paths(model: &Model, files: &[String]) -> Vec<Problem> {
    let mut out = vec![];
    for c in model.components.values() {
        let at = c.loc.as_ref().map_or((String::new(), 0), |l| (l.file.clone(), l.line));
        let scopes = c.scopes.iter().map(|s| (s, at.clone()))
            .chain(c.rules.iter().flat_map(|r| r.scopes.iter().map(|s| (s, (r.loc.file.clone(), r.loc.line)))));
        for (s, (file, line)) in scopes {
            if !files.iter().any(|f| path_matches(s, f)) {
                out.push(Problem::error(file, line, "C012", format!("`scope {s}` of `{}` matches no file that counts", c.id)));
            }
        }
        for g in &c.regenerates {
            let matched: Vec<&String> = files.iter().filter(|f| path_matches(&g.path, f)).collect();
            let foreign = matched.iter().find(|f| !crate::boundaries::owns(model, c, f));
            let msg = match (matched.is_empty(), foreign) {
                (true, _) => format!("`regenerates {}` of `{}` matches no file that counts", g.path, c.id),
                (false, Some(f)) => format!("`regenerates {}` of `{}` matches `{f}`, which `{}` does not own", g.path, c.id, c.id),
                _ => continue,
            };
            out.push(Problem::error(g.loc.file.clone(), g.loc.line, "C013", msg));
        }
        for b in &c.boundaries {
            if let Some(contract) = crate::boundaries::contract(b).filter(|p| !files.contains(p)) {
                out.push(Problem::error(b.loc.file.clone(), b.loc.line, "C014", format!("contract `{contract}` of boundary `{}` is not a file that counts", b.id)));
            }
        }
    }
    out
}

/// The unit a reference names: `comp/rule` (`comp/parent/child` for a child), or
/// `comp/Machine/event` for a transition.
fn resolve(model: &Model, r: &str) -> Result<(), String> {
    let parts: Vec<&str> = r.split('/').collect();
    let (comp, rule) = match parts.as_slice() {
        [c, rl, ..] => (*c, *rl),
        _ => return Err(format!("`{r}` is not a reference: use `component/rule` or `component/Machine/event`")),
    };
    let Some(c) = model.components.get(comp) else {
        return Err(format!("`{r}`: there is no component `{comp}`"));
    };
    // `comp/Machine/event`: a transition, cited by its event.
    if rule.starts_with(|ch: char| ch.is_ascii_uppercase()) {
        let Some(m) = c.machines.iter().find(|m| m.id == rule) else {
            return Err(format!("`{r}`: component `{comp}` has no machine `{rule}`"));
        };
        let [_, _, event] = parts.as_slice() else {
            return Err(format!("`{r}`: cite a transition as `{comp}/{rule}/<event>`"));
        };
        let ts: Vec<_> = m.transitions.iter().filter(|t| t.event == *event).collect();
        if ts.is_empty() {
            let events: BTreeSet<&str> = m.transitions.iter().map(|t| t.event.as_str()).collect();
            return Err(format!("`{r}`: machine `{comp}/{rule}` has no event `{event}` (events: {})", events.into_iter().collect::<Vec<_>>().join(", ")));
        }
        let guards: BTreeSet<_> = ts.iter().map(|t| &t.guard).collect();
        if guards.len() > 1 {
            return Err(format!(
                "`{r}`: event `{event}` has {} transitions with different guards; give each its own event name so a test cites one",
                ts.len()
            ));
        }
        return Ok(());
    }
    let rule = parts[1..].join("/");
    if !c.rules.iter().any(|x| x.id == rule) {
        return Err(format!("`{r}`: component `{comp}` has no rule `{rule}`"));
    }
    Ok(())
}

/// A counted file's text, where marks are looked for: not a spec, not binary, not over 4 MiB
/// (not code a spec answers for), and readable.
fn markable_text(root: &Path, f: &str) -> Option<String> {
    if f.ends_with(".probata") {
        return None;
    }
    let bytes = crate::folder::read(root, f).ok()?;
    if bytes.len() > 4 << 20 || bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The marks of one counted file, unresolved, as `report` scans them; `None` when it cannot be
/// read.
fn scan_file(root: &Path, f: &str) -> Option<Vec<Mark>> {
    if f.ends_with(".probata") {
        return Some(vec![]);
    }
    let bytes = crate::folder::read(root, f).ok()?;
    if bytes.len() > 4 << 20 || bytes.contains(&0) {
        return Some(vec![]);
    }
    let text=String::from_utf8_lossy(&bytes);
    let mut marks=scan_marks(f,&text).0;
    marks.extend(crate::impact::scan(f,&text));
    Some(marks)
}

/// Whether a reference names something declared: the marks `report` keeps.
pub fn resolves(model: &Model, r: &str) -> bool {
    resolve(model, r).is_ok()
}

/// The files that count under `root` and the marks they hold.
pub fn counted_marks(root: &Path) -> Result<(Vec<String>, Vec<Mark>), String> {
    let files = crate::folder::files(root)?;
    let marks = files.iter().flat_map(|f| scan_file(root, f).unwrap_or_default()).collect();
    Ok((files, marks))
}

pub fn report(model: &Model, root: &Path) -> Result<Report, String> {
    let files = crate::folder::files(root)?;
    let mut problems = vec![];

    // Ownership: every `owns` must match something; a file has at most one owner.
    problems.extend(unmatched_owns(model, &files));
    let mut owner: BTreeMap<&str, &str> = BTreeMap::new();
    for c in model.components.values() {
        for f in files.iter().filter(|f| crate::boundaries::owns(model, c, f)) {
            if let Some(prev) = owner.insert(f, &c.id) {
                problems.push(Problem::error(
                    f.clone(),
                    0,
                    "C002",
                    format!("owned by both `{prev}` and `{}`: a file belongs to one component", c.id),
                ));
            }
        }
    }

    problems.extend(unmatched_paths(model, &files));

    // Exemptions: each must match something, and an owned file cannot be exempt.
    let exempts: Vec<(&crate::model::Exempt, &str)> =
        model.components.values().flat_map(|c| c.exempt.iter().map(move |e| (e, c.id.as_str()))).collect();
    for (e, _) in &exempts {
        if !files.iter().any(|f| path_matches(&e.path, f)) {
            problems.push(Problem::error(e.loc.file.clone(), e.loc.line, "C004", format!("`exempt {}` matches no file that counts", e.path)));
        }
    }
    let is_exempt = |f: &str| exempts.iter().any(|(e, _)| path_matches(&e.path, f));

    // Marks in every text file that counts except the specs themselves.
    let mut marks = vec![];
    let mut file_rows = vec![];
    for f in &files {
        let Some(text) = markable_text(root, f) else { continue };
        // An exempt file answers to no spec, so it cites none either: its `spec:` lines are quoted
        // text (documentation, another workspace's tests, test fixtures), not marks.
        let (found, bad) = if is_exempt(f) { (vec![], vec![]) } else { scan_marks(f, &text) };
        problems.extend(bad.into_iter().map(|(line, msg)| Problem::warning(f.clone(), line, "C008", msg)));
        let mut cites = vec![];
        for m in &found {
            match resolve(model, &m.reference) {
                Ok(_) => cites.push(m.reference.clone()),
                Err(e) => problems.push(Problem::error(f.clone(), m.line, "C003", e)),
            }
        }
        dedupe(&mut cites);
        marks.extend(found);
        let component = owner.get(f.as_str()).map(|s| s.to_string());
        let exempt = is_exempt(f);
        if let (Some(c), true) = (&component, exempt) {
            problems.push(Problem::error(
                f.clone(),
                0,
                "C005",
                format!("owned by `{c}` and exempt at once: use `owns not` or drop the exemption"),
            ));
        }
        let mut implements=vec![];
        if !exempt {
            for m in crate::impact::scan(f,&text){
                match crate::impact::resolve(model,&m){
                    Ok(())=>implements.push(m.reference),
                    Err(msg)=>problems.push(Problem::error(f.clone(),m.line,"C011",msg)),
                }
            }
        }
        dedupe(&mut implements);
        file_rows.push(FileCoverage { implements, file: f.clone(), lines: text.lines().count(), component, cites, exempt });
    }

    let mut rules = vec![];
    for c in model.components.values() {
        for r in &c.rules {
            let base = format!("{}/{}", c.id, r.id);
            let cited_by: Vec<Mark> = marks.iter().filter(|m| m.reference == base).cloned().collect();
            rules.push(RuleCoverage { cited_by, reference: base });
        }
    }
    problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    let mut machines = vec![];
    for c in model.components.values() {
        for m in &c.machines {
            let base = format!("{}/{}", c.id, m.id);
            let mut events: Vec<String> = vec![];
            for t in &m.transitions {
                if !events.contains(&t.event) {
                    events.push(t.event.clone());
                }
            }
            let events = events
                .into_iter()
                .map(|e| {
                    let full = format!("{base}/{e}");
                    let n = marks.iter().filter(|mk| mk.reference == full).count();
                    (e, n)
                })
                .collect();
            machines.push(MachineCoverage { reference: base, events });
        }
    }
    marks.retain(|m| resolve(model, &m.reference).is_ok());
    Ok(Report { root: root.display().to_string(), counted_files: files.len(), rules, machines, files: file_rows, problems, marks })
}

pub fn print(rep: &Report) {
    println!("Coverage of {} ({} counted files)\n", rep.root, rep.counted_files);
    println!("Rules");
    let w = rep.rules.iter().map(|r| r.reference.len()).max().unwrap_or(0);
    for r in &rep.rules {
        let n = r.cited_by.iter().map(|m| &m.file).collect::<std::collections::BTreeSet<_>>().len();
        let status = match n {
            0 => "— no artifact cites it".to_string(),
            n => format!("{n} artifact{}", if n == 1 { "" } else { "s" }),
        };
        println!("  {:w$}  {status}", r.reference);
    }
    if !rep.machines.is_empty() {
        println!("\nMachines (transitions cited by event)");
        for m in &rep.machines {
            let es: Vec<String> = m.events.iter().map(|(e, k)| format!("{e} {}", if *k > 0 { "✓" } else { "·" })).collect();
            println!("  {}   [{}]", m.reference, es.join(", "));
        }
    }
    let t = rep.tiers();
    let total: usize = t.iter().map(|x| x.1).sum();
    println!("\nDeletion test (counted files, without specs)");
    let names = ["cites a rule", "owned, no rule cited", "no spec at all"];
    for (i, name) in names.iter().enumerate() {
        let list: Vec<&str> = rep
            .files
            .iter()
            .filter(|f| !f.exempt)
            .filter(|f| match i {
                0 => !f.cites.is_empty() || !f.implements.is_empty(),
                1 => f.cites.is_empty() && f.implements.is_empty() && f.component.is_some(),
                _ => f.cites.is_empty() && f.implements.is_empty() && f.component.is_none(),
            })
            .map(|f| f.file.as_str())
            .collect();
        let shown = if i == 0 || list.is_empty() { String::new() } else { format!("   {}", list.join(", ")) };
        let files = format!("{} file{}", t[i].0, if t[i].0 == 1 { "" } else { "s" });
        println!("  {name:22} {files:>9} {:>6} lines{shown}", t[i].1);
    }
    if total > 0 {
        println!("  → {}% of the lines have no spec ({} of {})", (t[2].1 * 100 + total / 2) / total, t[2].1, total);
    }
    let exempt: Vec<&FileCoverage> = rep.files.iter().filter(|f| f.exempt).collect();
    if !exempt.is_empty() {
        println!("\nExempt (left out of the test)");
        for f in exempt {
            println!("  {}", f.file);
        }
    }
    if !rep.problems.is_empty() {
        println!();
        for p in &rep.problems {
            let at = if p.line > 0 { format!(":{}", p.line) } else { String::new() };
            println!("{}{at}: {}[{}]: {}", p.file, p.severity, p.code, p.message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_mark_matches_one_character_not_one_byte() {
        assert!(path_matches("src/caf?.rs", "src/café.rs"));
        assert!(path_matches("src/?.rs", "src/é.rs"));
        assert!(!path_matches("src/??.rs", "src/é.rs"));
    }

    #[test]
    fn globs() {
        assert!(path_matches("src/a.rs", "src/a.rs"));
        assert!(!path_matches("src/a.rs", "src/a.rss"));
        assert!(path_matches("src/", "src/x/y.rs"));
        assert!(!path_matches("src/", "srcx/y.rs"));
        assert!(path_matches("src/*.rs", "src/a.rs"));
        assert!(!path_matches("src/*.rs", "src/x/a.rs"));
        assert!(path_matches("src/**/*.rs", "src/a.rs"));
        assert!(path_matches("src/**/*.rs", "src/x/y/a.rs"));
        assert!(path_matches("crates/*/src/disk_*.rs", "crates/system/src/disk_tests.rs"));
    }

    #[test]
    fn transitions_are_cited_by_event_and_ambiguous_events_are_refused() {
        let src = "component x;\nmethod unit;\n\nmachine Phase {\n  verify: [unit];\n  states a*, b, done!, gone!;\n  go: a -> b;\n  drained: b -> done [to complete];\n  drained: b -> gone [to cancel];\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(resolve(&model, "x/Phase/go"), Ok(()));
        assert!(resolve(&model, "x/Phase/drained").unwrap_err().contains("different guards"));
        assert!(resolve(&model, "x/Phase/nope").unwrap_err().contains("events: drained, go"));
    }

    #[test]
    fn rust_doc_comments_hold_marks_and_bad_marks_are_reported() {
        let text = concat!("//! ", "spec: a/b\n/// ", "spec: a/b/c\n#! ", "spec: no/no\n// ", "spec: x/Order/pay.\n// ", "spec: a/b_c\n");
        let (marks, bad) = scan_marks("f", text);
        let refs: Vec<String> = marks.into_iter().map(|m| m.reference).collect();
        assert_eq!(refs, ["a/b", "a/b/c", "x/Order/pay"]);
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0].0, 5);
        assert!(bad[0].1.contains("`_`"), "{bad:?}");
    }

    #[test]
    fn cites_are_deduplicated_even_when_not_adjacent() {
        let mut v: Vec<String> = ["a/b", "a/c", "a/b", "a/c", "a/d"].map(String::from).to_vec();
        dedupe(&mut v);
        assert_eq!(v, ["a/b", "a/c", "a/d"]);
    }

    #[test]
    fn unmatched_owns_is_reported_where_declared_and_as_written() {
        let src = "component x;\n\nowns src/;\nowns not src/gone/;\nowns lib/;\n";
        let (model, _) = crate::analyze(&[("x.probata".into(), src.into())]);
        let files = vec!["src/a.rs".to_string()];
        let got: Vec<(String, u32, String)> = unmatched_owns(&model, &files).into_iter().map(|p| (p.file, p.line, p.message)).collect();
        assert_eq!(
            got,
            [
                ("x.probata".to_string(), 5, "`owns lib/` of `x` matches no file that counts".to_string()),
                ("x.probata".to_string(), 4, "`owns not src/gone/` of `x` matches no file that counts".to_string()),
            ]
        );
    }

    #[test]
    fn marks_only_in_comments() {
        // Build sample marks at runtime so this source file cannot cite its own fixtures.
        let text = concat!("// ", "spec: a/b\nlet spec: Spec = x;\n    # ", "spec: a/b/c-d\n/* ", "spec: x/y */\nprint(\"spec: no/no\")\n");
        let refs: Vec<String> = marks_in("f", text).into_iter().map(|m| m.reference).collect();
        assert_eq!(refs, ["a/b", "a/b/c-d", "x/y"]);
    }

    #[test]
    fn a_mark_names_one_method_or_a_list_of_them() {
        let spec = concat!("spe", "c:");
        let methods = |line: String| marks_in("f", &line).into_iter().map(|m| m.method).collect::<Vec<_>>();
        let some = |names: &[&str]| names.iter().map(|n| Some(n.to_string())).collect::<Vec<_>>();
        assert_eq!(methods(format!("// {spec} a/b [unit]")), some(&["unit"]));
        assert_eq!(methods(format!("# {spec} a/b [unit, cli]")), some(&["unit", "cli"]));
        assert_eq!(methods(format!("# {spec} a/b [unit,cli,unit]")), some(&["unit", "cli"]));
        assert_eq!(methods(format!("/* {spec} a/b [unit , cli] */")), some(&["unit", "cli"]));
        for none in ["a/b", "a/b [unit", "a/b [unit, Cli]", "a/b [unit,]", "a/b []", "a/b unit"] {
            assert_eq!(methods(format!("// {spec} {none}")), [None], "{none}");
        }
    }
}
