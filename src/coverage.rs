// implements: discovery
//! `probata coverage`: which artifacts cite which rules, and the deletion test —
//! how much code no spec answers for.
//!
//! Deterministic by construction: only the files that count under the root (`folder::files`) are read,
//! paths are relative to that root, and a file belongs to the component its `implements:` marks name.

use std::collections::BTreeSet;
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

/// The files of `files`, sorted, that `pattern` matches: only those that start as it does are
/// compared.
pub(crate) fn matching<'a>(pattern: &'a str, files: &'a [String]) -> impl Iterator<Item = &'a String> {
    let fixed = &pattern[..pattern.find(['*', '?']).unwrap_or(pattern.len())];
    let from = files.partition_point(|f| f.as_str() < fixed);
    files[from..].iter().take_while(move |f| f.starts_with(fixed)).filter(move |f| path_matches(pattern, f))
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
    /// What an `implements:` mark is told by and, for a mark of the form before 0.11, each method its
    /// brackets name.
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

/// `line` without the brackets its marks of the form before 0.11 name methods in.
pub(crate) fn without_methods(line: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (start, _, rest) in spec_words(line) {
        if start < at || listed_methods(rest).is_empty() {
            continue;
        }
        let word = start + rest.find(char::is_whitespace).unwrap_or(rest.len());
        let Some(close) = line[word..].find(']') else { continue };
        out.push_str(&line[at..word]);
        at = word + close + 1;
    }
    out + &line[at..]
}

/// Says what to do with a mark of the form before 0.11.
pub(crate) fn bracketed(m: &Mark) -> String {
    format!("`spec: {} [{}]` names a method, the form before 0.11: write `spec: {}`, since the rule says what runs its tests; `probata migrate` rewrites every mark", m.reference, m.method.as_deref().unwrap_or_default(), m.reference)
}

/// The methods a mark of the form before 0.11 names after its reference: `[unit]` or `[unit, cli]`,
/// with a comment closer allowed after the bracket. Nothing when the bracket is missing, unclosed
/// or holds a name no method has.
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
    /// The tests that cite the rule.
    pub cited_by: Vec<Mark>,
    /// The documents that cite it, or their sections (`docs/design.md#States > Closing`): they prove
    /// nothing, and a judgment of the rule reopens when one changes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<String>,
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
    /// The component its `implements:` marks name, if any.
    pub component: Option<String>,
    /// Rules and events the file cites.
    pub cites: Vec<String>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub implements: Vec<String>,
    /// What its `implements:` marks bind when that is not the whole file: the sections of a
    /// Markdown file they sit in, as `docs/design.md#States > Closing`.
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub sections: Vec<String>,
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

/// A convention and its checks, one per automated method and rule it is checked on.
#[derive(Debug, Serialize)]
pub struct ConventionCoverage {
    #[serde(rename = "ref")]
    pub reference: String,
    pub applies_to: String,
    pub checks: Vec<ConventionCheckCoverage>,
}

/// A check of a convention: its method, the rule it is on (none when no rule rests on the
/// decision), what it reads and its state.
#[derive(Debug, Serialize)]
pub struct ConventionCheckCoverage {
    pub method: String,
    pub on: Option<String>,
    /// The marks of the tests that cite the rule, as `file:line`.
    pub tests: Vec<String>,
    /// The files that say `implements:` the rule, a parent or its component.
    pub code: Vec<String>,
    /// passed, failed, stale, not-verified or manual, as `status` gives it.
    pub state: crate::verify::State,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub root: String,
    pub counted_files: usize,
    pub rules: Vec<RuleCoverage>,
    pub machines: Vec<MachineCoverage>,
    /// Every convention with each of its checks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conventions: Vec<ConventionCoverage>,
    pub files: Vec<FileCoverage>,
    pub problems: Vec<Problem>,
    /// Every mark that names something declared. Verification reads only the files it needs
    /// (`verify::context`); a test checks that it finds these.
    #[serde(skip)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub marks: Vec<Mark>,
}

impl Report {
    /// (rule-linked, implements a component only, no spec) as (files, lines).
    pub fn tiers(&self) -> [(usize, usize); 3] {
        let mut t = [(0, 0); 3];
        for f in self.files.iter().filter(|f| !f.exempt) {
            let i = if !f.cites.is_empty() || f.implements.iter().any(|r| r.contains('/')) { 0 } else if !f.implements.is_empty() { 1 } else { 2 };
            t[i].0 += 1;
            t[i].1 += f.lines;
        }
        t
    }
}

/// C014: a boundary contract that is not a file that counts.
fn unmatched_paths(model: &Model, files: &[String]) -> Vec<Problem> {
    let mut out = vec![];
    for c in model.components.values() {
        for b in &c.boundaries {
            if let Some(contract) = crate::boundaries::contract(b).filter(|p| files.binary_search(p).is_err()) {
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

/// A counted file's text, where marks are looked for: not a spec, not binary, not over
/// `survey::MARKABLE`, and readable.
fn markable_text(root: &Path, f: &str) -> Option<String> {
    if crate::is_spec_name(f) {
        return None;
    }
    crate::folder::text_within(root, f, crate::survey::MARKABLE).ok().flatten()
}

/// Whether a reference names something declared: the marks `report` keeps.
pub fn resolves(model: &Model, r: &str) -> bool {
    resolve(model, r).is_ok()
}

/// The files that count under `root` and the marks they hold, unresolved, as `report` scans them.
pub fn counted_marks(root: &Path) -> Result<(Vec<String>, Vec<Mark>), String> {
    let survey = crate::survey::of(root)?;
    let marks = survey.marks().map(|(file, noted)| noted.mark(file)).collect();
    Ok((survey.files, marks))
}

/// C015 and C002, which `check` reports: the marks of the form before 0.11, and the files whose
/// `implements:` marks name more than one component.
pub(crate) fn misplaced(model: &Model, survey: &crate::survey::Survey) -> Vec<crate::diag::Diagnostic> {
    let mut out: Vec<Problem> = vec![];
    let mut owner: Option<(&str, &str)> = None;
    let mut reported = ("", 0);
    let exempt: Vec<_> = model.components.values().flat_map(|c| &c.exempt).collect();
    for (file, noted) in survey.marks() {
        if exempt.iter().any(|e| path_matches(&e.path, file)) {
            continue;
        }
        let m = noted.mark(file);
        if !noted.implements() {
            if m.method.is_some() && reported != (file, m.line) {
                out.push(Problem::error(file.into(), m.line, "C015", bracketed(&m)));
                reported = (file, m.line);
            }
            continue;
        }
        let component = noted.reference.split('/').next().unwrap_or_default();
        match owner.filter(|(of, _)| *of == file) {
            None => owner = Some((file, component)),
            Some((_, first)) if first != component && !out.iter().any(|p| p.code == "C002" && p.file == file) => {
                out.push(Problem::error(file.into(), m.line, "C002", two_owners(first, component)));
            }
            Some(_) => {}
        }
    }
    out.into_iter().map(|p| {
        let mut d = crate::diag::Diagnostic::error(crate::diag::Pos { line: p.line, col: 1 }, p.code, p.message);
        d.file = p.file;
        d
    }).collect()
}

fn two_owners(first: &str, second: &str) -> String {
    format!("implements `{first}` and `{second}`: a file belongs to one component")
}

pub fn report(model: &Model, root: &Path) -> Result<Report, String> {
    let files = crate::folder::files(root)?;
    let mut problems = vec![];

    problems.extend(unmatched_paths(model, &files));

    // Exemptions: each must match something.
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
    let mut documents: std::collections::BTreeMap<String, BTreeSet<String>> = Default::default();
    let mut file_rows = vec![];
    // The TOML and Markdown files of a component are specs too, though their names do not say so.
    let spec_paths: std::collections::BTreeSet<std::path::PathBuf> = model.components.values().flat_map(|c| &c.files).chain(&model.project_files).filter_map(|f| Path::new(f).canonicalize().ok()).collect();
    let is_companion = |f: &str| crate::candidate(Path::new(f)) && !crate::is_spec_name(f) && root.join(f).canonicalize().is_ok_and(|p| spec_paths.contains(&p));
    for f in &files {
        if is_companion(f) {
            continue;
        }
        let Some(text) = markable_text(root, f) else { continue };
        // An exempt file answers to no spec, so it cites none either: its `spec:` lines are quoted
        // text (documentation, another workspace's tests, test fixtures), not marks.
        let (found, bad) = if is_exempt(f) { (vec![], vec![]) } else { scan_marks(f, &text) };
        problems.extend(bad.into_iter().map(|(line, msg)| Problem::warning(f.clone(), line, "C008", msg)));
        let mut cites = vec![];
        let mut last = 0;
        for m in &found {
            if m.method.is_some() && m.line != last {
                last = m.line;
                problems.push(Problem::error(f.clone(), m.line, "C015", bracketed(m)));
            }
            match resolve(model, &m.reference) {
                Ok(_) => cites.push(m.reference.clone()),
                Err(e) => problems.push(Problem::error(f.clone(), m.line, "C003", e)),
            }
        }
        dedupe(&mut cites);
        if crate::sections::is_markdown(f) {
            for m in found {
                documents.entry(m.reference).or_default().insert(crate::impact::bound_in(f, &text, m.line));
            }
        } else {
            marks.extend(found);
        }
        let exempt = is_exempt(f);
        let mut implements=vec![];
        let mut sections=vec![];
        if !exempt {
            for m in crate::impact::scan(f,&text){
                match crate::impact::resolve(model,&m){
                    Ok(())=>{
                        let bound = crate::impact::bound_in(f, &text, m.line);
                        if bound != *f { sections.push(bound); }
                        implements.push(m.reference);
                    }
                    Err(msg)=>problems.push(Problem::error(f.clone(),m.line,"C011",msg)),
                }
            }
        }
        dedupe(&mut implements);
        dedupe(&mut sections);
        let mut components: Vec<&str> = implements.iter().filter_map(|r| r.split('/').next()).collect();
        let mut seen = BTreeSet::new();
        components.retain(|c| seen.insert(*c));
        if components.len() > 1 {
            problems.push(Problem::error(f.clone(), 0, "C002", two_owners(components[0], components[1])));
        }
        let component = components.first().map(|c| c.to_string());
        file_rows.push(FileCoverage { implements, sections, file: f.clone(), lines: text.lines().count(), component, cites, exempt });
    }

    let mut rules = vec![];
    for c in model.components.values() {
        for r in &c.rules {
            let base = format!("{}/{}", c.id, r.id);
            let cited_by: Vec<Mark> = marks.iter().filter(|m| m.reference == base).cloned().collect();
            let documents = documents.remove(&base).into_iter().flatten().collect();
            rules.push(RuleCoverage { cited_by, documents, reference: base });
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
    let conventions = conventions(model, root)?;
    Ok(Report { root: root.display().to_string(), counted_files: files.len(), rules, machines, conventions, files: file_rows, problems, marks })
}

/// Every convention with the state of each of its checks, read from the ledger.
fn conventions(model: &Model, root: &Path) -> Result<Vec<ConventionCoverage>, String> {
    let all = crate::conventions::all(model);
    if all.is_empty() {
        return Ok(vec![]);
    }
    let cx = crate::verify::context(model, root)?;
    cx.memoize_hashes();
    let mut out = vec![];
    for (c, r) in all {
        let files = crate::methods::convention_files(&cx, c, r);
        let checks = match r.methods() {
            Some(_) => crate::methods::evaluate(&cx, c, r)?.convention_states(),
            None => vec![],
        };
        let checks = checks.into_iter().map(|s| {
            let (tests, code) = files.iter().find(|(on, ..)| Some(on) == s.on.as_ref())
                .map(|(_, tests, code)| (tests.iter().map(|(f, l)| format!("{f}:{l}")).collect(), code.clone()))
                .unwrap_or_default();
            ConventionCheckCoverage { method: s.method, on: s.on, tests, code, state: s.state }
        }).collect();
        let applies_to = r.applies_to.as_ref().map(|l| l.path.clone()).unwrap_or_default();
        out.push(ConventionCoverage { reference: format!("{}/{}", c.id, r.id), applies_to, checks });
    }
    Ok(out)
}

/// The files a text report names in one tier: a large project lists the rest only in `--json`.
pub const LISTED_FILES: usize = 10;

fn sample(files: &[&str]) -> String {
    if files.len() <= LISTED_FILES {
        return files.join(", ");
    }
    format!("{}, and {} more (--json lists every file)", files[..LISTED_FILES].join(", "), files.len() - LISTED_FILES)
}

pub fn print(rep: &Report) {
    println!("Coverage of {} ({} counted files)\n", rep.root, rep.counted_files);
    println!("Rules");
    let w = rep.rules.iter().map(|r| r.reference.len()).max().unwrap_or(0);
    for r in &rep.rules {
        let n = r.cited_by.iter().map(|m| &m.file).collect::<std::collections::BTreeSet<_>>().len();
        let status = match n {
            0 => "— no test cites it".to_string(),
            n => format!("{n} test file{}", if n == 1 { "" } else { "s" }),
        };
        let status = match r.documents.as_slice() {
            [] => status,
            cited => format!("{status}; cited in {}", cited.join(", ")),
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
    if !rep.conventions.is_empty() {
        println!("\nConventions (checked on each rule that rests on their decision)");
        for c in &rep.conventions {
            println!("  {}  applies to {}", c.reference, c.applies_to);
            let count = |n: usize, one: &str| match n {
                0 => format!("no {one}"),
                1 => format!("1 {one}"),
                n => format!("{n} {one}s"),
            };
            for k in &c.checks {
                let state = crate::verify::state_label(k.state);
                match &k.on {
                    Some(on) => println!("    {} on {on}: {}, {}: {state}", k.method, count(k.tests.len(), "test"), count(k.code.len(), "code file")),
                    None => println!("    {}: no rule rests on {}: {state}", k.method, c.applies_to),
                }
            }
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
        let shown = if i == 0 || list.is_empty() { String::new() } else { format!("   {}", sample(&list)) };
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
    fn a_tier_names_at_most_ten_files() {
        let files: Vec<String> = (0..25).map(|n| format!("f{n}")).collect();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        assert_eq!(sample(&refs[..3]), "f0, f1, f2");
        assert_eq!(sample(&refs), format!("{}, and 15 more (--json lists every file)", refs[..10].join(", ")));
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
        let toml = "[machine.Phase]\nverify = [\"unit\"]\nstates = [\"a*\", \"b\", \"done!\", \"gone!\"]\ntransitions = [\n  { event = \"go\", from = \"a\", to = \"b\" },\n  { event = \"drained\", from = \"b\", to = \"done\", guard = \"to complete\" },\n  { event = \"drained\", from = \"b\", to = \"gone\", guard = \"to cancel\" },\n]\n";
        let (model, diags) = crate::analyze(&[("probata.toml".into(), "[runner.unit]\n".into()), ("x.feature".into(), "Feature: X\n".into()), ("x.toml".into(), toml.into())]);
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

    // spec: language/the-files-of-a-component-are-specs-and-not-code-a-spec-must-answer-for
    #[test]
    fn the_files_of_a_component_are_specs_and_not_code_a_spec_must_answer_for() {
        use crate::{Source, read};
        let root = crate::verify::tests::repo("spec-files-coverage", &[
            ("specs/probata.toml", "[runner.unit]\n"),
            ("specs/shop.feature", "@unit\nFeature: Shop\n\n  Scenario: Pay\n    When a buyer pays\n    Then the order is paid\n"),
            ("specs/shop.toml", "exempt = [\"docs/\"]\n"),
            ("specs/adr/hold.md", "---\ntitle: Hold\n---\nHold it.\n"),
            ("docs/notes.md", "notes\n"),
            ("src/pay.rs", "// implements: shop\nfn pay() {}\n"),
            ("tests/pay_test.rs", concat!("// ", "spec: shop/pay\n")),
        ]);
        let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();
        assert!(ws.diags.iter().all(|d| d.code.starts_with('W')), "{:?}", ws.diags);
        let report = report(&ws.model, &root).unwrap();
        let counted: Vec<&str> = report.files.iter().map(|f| f.file.as_str()).collect();
        assert_eq!(counted, ["docs/notes.md", "src/pay.rs", "tests/pay_test.rs"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
