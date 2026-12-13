//! `probata coverage`: which artifacts cite which rules, and the deletion test —
//! how much versioned code no spec answers for.
//!
//! Deterministic by construction: only files git tracks under the root count,
//! paths are relative to that root, and ownership comes only from `owns`/`owns not`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::model::{Component, ExtFact, Model, Rule};

/// `spec:` must follow one of these comment openers on its line. `//!` and `/*!` are Rust's
/// inner doc comments (`///` and `/**` already end in an opener); `#!` is a shebang, not one.
const COMMENT_OPENERS: &[&str] = &["//", "//!", "#", "--", "/*", "/*!", "*", "<!--", ";"];

// ---------- globs ----------

/// An evidence path with its `{Dimension}` places left open: `shots/total-{Lang}.png` → `shots/total-*.png`.
pub fn open_slots(pattern: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        out.push_str(&rest[..i]);
        out.push('*');
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out
}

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
        (Some(pp), Some(ss)) => wildcard(pp.as_bytes(), ss.as_bytes()) && segments(&p[1..], &s[1..]),
        _ => false,
    }
}

fn wildcard(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(b'*'), _) => wildcard(&p[1..], s) || (!s.is_empty() && wildcard(p, &s[1..])),
        (Some(b'?'), Some(_)) => wildcard(&p[1..], &s[1..]),
        (Some(a), Some(b)) if a == b => wildcard(&p[1..], &s[1..]),
        _ => false,
    }
}

/// `**/__Snapshots__/{test}/*.png` with `test: "CardTests"` → `**/__Snapshots__/CardTests/*.png`.
/// A field the use leaves out matches anything in its place.
fn fill(pattern: &str, args: &[crate::model::Arg]) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else { break };
        let name = &rest[open + 1..open + close];
        let value = args.iter().find(|a| a.name == name).map(|a| match a.tokens.as_slice() {
            [t] => match &t.tok {
                crate::lexer::Tok::Str(s) | crate::lexer::Tok::Word(s) => s.clone(),
                _ => a.value.clone(),
            },
            _ => a.value.clone(),
        });
        out.push_str(&value.unwrap_or_else(|| "*".to_string()));
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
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

/// The marks of a file, and the marks that hold characters no reference has (line, message).
pub fn scan_marks(file: &str, text: &str) -> (Vec<Mark>, Vec<(u32, String)>) {
    let (mut out, mut bad) = (vec![], vec![]);
    for (i, line) in text.lines().enumerate() {
        let mut from = 0;
        while let Some(off) = line[from..].find("spec:") {
            let at = from + off;
            from = at + 5;
            let before = line[..at].trim_end();
            if !COMMENT_OPENERS.iter().any(|o| before.ends_with(o)) {
                continue;
            }
            let rest = line[at + 5..].trim_start();
            // The mark is the next word, without a comment closer or sentence punctuation after it.
            let word = rest.split_whitespace().next().unwrap_or_default();
            let word = word.strip_suffix("*/").or_else(|| word.strip_suffix("-->")).unwrap_or(word);
            let word = word.trim_end_matches(['.', ',', ';', ':', ')']).trim_end_matches('/');
            if word.is_empty() {
                continue;
            }
            if let Some(c) = word.chars().find(|c| !is_ref_char(*c)) {
                bad.push((
                    i as u32 + 1,
                    format!("`spec: {word}` has `{c}`, which no reference has: a reference is kebab-case ids (and a PascalCase machine) joined by `/`"),
                ));
                continue;
            }
            let method = rest.split_whitespace().nth(1)
                .and_then(|s| s.trim_end_matches("*/").trim_end_matches("-->").strip_prefix('['))
                .and_then(|s| s.strip_suffix(']'))
                .filter(|s| crate::model::is_kebab(s))
                .map(str::to_owned);
            out.push(Mark { method, file: file.to_string(), line: i as u32 + 1, reference: word.to_string() });
        }
    }
    (out, bad)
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
    /// Artifacts that cite the rule or one of its cases/examples.
    pub cited_by: Vec<Mark>,
    /// Cases and examples, each with the artifacts that cite it.
    pub parts: Vec<(String, usize)>,
    pub judged_by: Option<String>,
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
    /// Rules (or cases) the file cites.
    pub cites: Vec<String>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub implements: Vec<String>,
    /// Left out of the deletion test, with the reason given.
    pub exempt: Option<String>,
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
    pub versioned_files: usize,
    pub rules: Vec<RuleCoverage>,
    pub machines: Vec<MachineCoverage>,
    pub files: Vec<FileCoverage>,
    pub problems: Vec<Problem>,
    /// Every mark that names something declared, and every evidence file an extension found
    /// (line 0). Verification reads only the files it needs (`verify::scoped_context`); a test
    /// checks that it finds these.
    #[serde(skip)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub marks: Vec<Mark>,
}

impl Report {
    /// (rule-linked, owned only, no spec) as (files, lines).
    pub fn tiers(&self) -> [(usize, usize); 3] {
        let mut t = [(0, 0); 3];
        for f in self.files.iter().filter(|f| f.exempt.is_none()) {
            let i = if !f.cites.is_empty() || !f.implements.is_empty() { 0 } else if f.component.is_some() { 1 } else { 2 };
            t[i].0 += 1;
            t[i].1 += f.lines;
        }
        t
    }
}

pub fn git_files(root: &Path) -> Result<Vec<String>, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "--full-name"])
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!("{} is not inside a git repository", root.display()));
    }
    // --full-name gives paths from the repository root; keep those under `root`.
    let prefix = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--show-prefix"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    Ok(String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.strip_prefix(&prefix).map(str::to_string))
        .collect())
}

fn owner_matches(c: &Component, path: &str) -> bool {
    c.owns.iter().any(|o| path_matches(&o.path, path)) && !c.owns_not.iter().any(|o| path_matches(&o.path, path))
}

/// C001: every `owns` and `owns not` must match a versioned file; reported where it is declared.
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
                    format!("`{kw} {}` of `{}` matches no versioned file", o.path, c.id),
                ));
            }
        }
    }
    out
}

/// Which artifacts or rules a reference names: `comp/rule`, or `comp/rule/part` (case or example).
fn resolve<'a>(model: &'a Model, r: &str) -> Result<(String, Option<String>), String> {
    let parts: Vec<&str> = r.split('/').collect();
    let (comp, rule) = match parts.as_slice() {
        [c, rl] | [c, rl, _] => (*c, *rl),
        _ => return Err(format!("`{r}` is not a reference: use `component/rule` or `component/rule/case`")),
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
        return Ok((format!("{comp}/{rule}"), Some(event.to_string())));
    }
    let Some(rl) = c.rules.iter().find(|x| x.id == rule) else {
        return Err(format!("`{r}`: component `{comp}` has no rule `{rule}`"));
    };
    let base = format!("{comp}/{rule}");
    if let [_, _, part] = parts.as_slice() {
        let known = rl.cases.iter().map(|x| &x.id).chain(rl.examples.iter().map(|x| &x.id)).any(|x| x == part);
        if !known {
            return Err(format!("`{r}`: rule `{base}` has no case or example `{part}`"));
        }
        return Ok((base, Some(part.to_string())));
    }
    Ok((base, None))
}

/// A versioned file's text, where marks are looked for: not a spec, not binary, not over 4 MiB
/// (not code a spec answers for), and readable.
fn markable_text(root: &Path, f: &str) -> Option<String> {
    if f.ends_with(".probata") {
        return None;
    }
    let bytes = std::fs::read(root.join(f)).ok()?;
    if bytes.len() > 4 << 20 || bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The marks of one versioned file, unresolved, as `report` scans them; `None` when it cannot be
/// read.
fn scan_file(root: &Path, f: &str) -> Option<Vec<Mark>> {
    if f.ends_with(".probata") {
        return Some(vec![]);
    }
    let bytes = std::fs::read(root.join(f)).ok()?;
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

/// Each use of an extension fact, with its evidence pattern filled in and the versioned files that
/// match it: the evidence the extension finds for the rule. File names only; nothing is read.
pub fn fact_evidence<'m, 'f>(model: &'m Model, files: &'f [String]) -> Vec<(&'m Component, &'m Rule, &'m ExtFact, String, Vec<&'f String>)> {
    let mut out = vec![];
    for c in model.components.values() {
        for r in &c.rules {
            for f in &r.facts {
                let ext = c.uses.iter().filter_map(|u| crate::types::find_extension(model, c, &u.component)).find(|(_, e)| e.facts.iter().any(|d| d.name == f.name));
                let Some((_, ext)) = ext else { continue }; // `check` already reported it
                for pattern in &ext.evidence {
                    let filled = fill(pattern, &f.args);
                    let found: Vec<&String> = files.iter().filter(|p| path_matches(&filled, p)).collect();
                    out.push((c, r, f, filled, found));
                }
            }
        }
    }
    out
}

/// The versioned files under `root`, as `git_files` lists them, and every mark in them, unresolved:
/// what `report` finds, without reading every file. Marks depend only on a file's content, so they
/// are kept per git blob id in a cache under the git directory (`probata/marks-3`, shared by every
/// worktree). A file is read only when the cache does not know its blob, when it differs from the
/// index (`git diff-files`), or when it is a link or a conflicted path. When many blobs are new
/// (the first run, a large pull), one `git grep -l spec:` says which of them can hold a mark.
pub fn versioned_marks(root: &Path) -> Result<(Vec<String>, Vec<Mark>), String> {
    // The three questions to git run at once.
    let spawn = |args: &[&str]| {
        Command::new("git").arg("-C").arg(root).args(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("cannot run git: {e}"))
    };
    let answer = |child: std::process::Child| -> Result<String, String> {
        let out = child.wait_with_output().map_err(|e| format!("cannot run git: {e}"))?;
        if !out.status.success() {
            return Err(format!("{} is not inside a git repository", root.display()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let (staged, modified, common) = (spawn(&["ls-files", "-s", "-z"])?, spawn(&["diff-files", "--name-only", "-z", "--relative"])?, spawn(&["rev-parse", "--git-common-dir"])?);
    let (staged, modified, common) = (answer(staged)?, answer(modified)?, answer(common).ok());
    let mut files = vec![];
    // Path → its blob, when the cache may answer for it.
    let mut blob: HashMap<&str, Option<&str>> = HashMap::new();
    for entry in staged.split('\0').filter(|e| !e.is_empty()) {
        let Some((meta, path)) = entry.split_once('\t') else { continue };
        let fields: Vec<&str> = meta.split(' ').collect();
        if fields.get(2)!=Some(&"0"){return Err(format!("unresolved git conflict in {path}"))}
        let cacheable = matches!(fields.as_slice(), [mode, _, "0"] if mode.starts_with("100"));
        files.push(path.to_string());

        blob.entry(path).and_modify(|b| *b = None).or_insert(cacheable.then(|| fields[1]));
    }
    let modified: HashSet<&str> = modified.split('\0').filter(|s| !s.is_empty()).collect();
    let cache_path = common.map(|d| root.join(d.trim()).join("probata/marks-3"));
    let mut cache = cache_path.as_deref().map(read_marks_cache).unwrap_or_default();
    let (mut marks, mut unknown) = (vec![], vec![]);
    let mut seen = HashSet::new();
    for f in files.iter().filter(|f| seen.insert(f.as_str())) {
        if f.ends_with(".probata") { continue; }
        match blob[f.as_str()] {
            Some(sha) if !modified.contains(f.as_str()) => match cache.get(sha) {
                Some(ms) => marks.extend(ms.iter().map(|(line, r, method)| Mark { method: method.clone(), file: f.clone(), line: *line, reference: r.clone() })),
                None => unknown.push((f, sha.to_string())),
            },
            _ => marks.extend(scan_file(root, f).unwrap_or_default()),
        }
    }
    if unknown.is_empty() {
        return Ok((files, marks));
    }
    // Many new blobs: one `git grep` (git reads them in parallel) says which can hold a mark.
    let with_spec: Option<HashSet<String>> = if unknown.len() > 256 {
        let out = Command::new("git").arg("-C").arg(root).args(["grep", "-l", "-z", "-F", "-e", "spec:", "-e", "implements:"]).output().ok();
        // Exit 1: no file holds it. Anything else: read every new blob.
        out.filter(|o| matches!(o.status.code(), Some(0 | 1))).map(|o| String::from_utf8_lossy(&o.stdout).split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect())
    } else {
        None
    };
    for (f, sha) in unknown {
        let found = if with_spec.as_ref().is_some_and(|w| !w.contains(f)) { Some(vec![]) } else { scan_file(root, f) };
        // A file that cannot be read now is not remembered as holding nothing.
        let Some(found) = found else { continue };
        cache.insert(sha, found.iter().map(|m| (m.line, m.reference.clone(), m.method.clone())).collect());
        marks.extend(found);
    }
    if let Some(p) = &cache_path {
        write_marks_cache(p, &cache);
    }
    Ok((files, marks))
}

type MarksCache = HashMap<String, Vec<(u32, String, Option<String>)>>;

/// `<blob>\t<line>:<reference>[:<method>]…` per line; a blob alone holds no mark. Missing or unreadable: empty.
fn read_marks_cache(path: &Path) -> MarksCache {
    let Ok(text) = std::fs::read_to_string(path) else { return HashMap::new() };
    let Some((sum,text))=text.split_once('\n') else{return HashMap::new()};
    if blake3::hash(text.as_bytes()).to_hex().as_str()!=sum{return HashMap::new()}
    text.lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            let sha = it.next().filter(|s| !s.is_empty())?.to_string();
            let ms = it.filter_map(|m| m.split_once(':')).filter_map(|(n, r)| {
                let (reference, method) = match r.split_once(':') {
                    Some((reference, method)) => (reference, Some(method.to_string())),
                    None => (r, None),
                };
                Some((n.parse().ok()?, reference.to_string(), method))
            }).collect();
            Some((sha, ms))
        })
        .collect()
}

/// Written whole, through a temporary file, so a reader never sees half of it. Best effort: a
/// cache that cannot be written is read from the files again next time.
fn write_marks_cache(path: &Path, cache: &MarksCache) {
    let mut text = String::with_capacity(cache.len() * 48);
    for (sha, ms) in cache {
        text.push_str(sha);
        for (line, r, method) in ms {
            text.push_str(&format!("\t{line}:{r}"));
            if let Some(name) = method {
                text.push(':');
                text.push_str(name);
            }
        }
        text.push('\n');
    }
    let text=format!("{}\n{text}",blake3::hash(text.as_bytes()).to_hex());
    let Some(dir) = path.parent() else { return };
    let tmp = dir.join(format!("marks-3.{}.tmp", std::process::id()));
    if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn report(model: &Model, root: &Path) -> Result<Report, String> {
    let files = git_files(root)?;
    let mut problems = vec![];

    // Ownership: every `owns` must match something; a file has at most one owner.
    problems.extend(unmatched_owns(model, &files));
    let mut owner: BTreeMap<&str, &str> = BTreeMap::new();
    for c in model.components.values() {
        for f in files.iter().filter(|f| owner_matches(c, f)) {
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

    // Exemptions: each must match something, and an owned file cannot be exempt.
    let exempts: Vec<(&crate::model::Exempt, &str)> =
        model.components.values().flat_map(|c| c.exempt.iter().map(move |e| (e, c.id.as_str()))).collect();
    for (e, _) in &exempts {
        if !files.iter().any(|f| path_matches(&e.path, f)) {
            problems.push(Problem::error(e.loc.file.clone(), e.loc.line, "C004", format!("`exempt {}` matches no versioned file", e.path)));
        }
    }
    let exempt_reason = |f: &str| exempts.iter().find(|(e, _)| path_matches(&e.path, f)).map(|(e, _)| e.because.clone());

    // Marks in every versioned text file except the specs themselves.
    let mut marks = vec![];
    let mut file_rows = vec![];
    for f in &files {
        let Some(text) = markable_text(root, f) else { continue };
        // An exempt file answers to no spec, so it cites none either: its `spec:` lines are quoted
        // text (documentation, another workspace's tests, test fixtures), not marks.
        let (found, bad) = if exempt_reason(f).is_some() { (vec![], vec![]) } else { scan_marks(f, &text) };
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
        let exempt = exempt_reason(f);
        if let (Some(c), Some(_)) = (&component, &exempt) {
            problems.push(Problem::error(
                f.clone(),
                0,
                "C005",
                format!("owned by `{c}` and exempt at once: use `owns not` or drop the exemption"),
            ));
        }
        let mut implements=vec![];
        if exempt.is_none(){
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

    // Evidence found by extensions: each use of an extension fact fills `{field}` in the
    // extension's patterns; every versioned file that matches is an artifact of the rule.
    for (c, r, f, filled, found) in fact_evidence(model, &files) {
        if found.is_empty() {
            problems.push(Problem::error(
                r.loc.file.clone(),
                f.line,
                "C007",
                format!("`{}` in `{}/{}` expects evidence at `{filled}`, and no versioned file matches", f.name, c.id, r.id),
            ));
        }
        for p in found {
            marks.push(Mark { method: None, file: p.clone(), line: 0, reference: format!("{}/{}", c.id, r.id) });
        }
    }

    // C010: every `watches` must match a versioned file, or the tests that cite the rule would
    // rest on nothing.
    for c in model.components.values() {
        for r in &c.rules {
            for w in r.watches.iter().filter(|w| !files.iter().any(|f| path_matches(&w.path, f))) {
                problems.push(Problem::error(
                    r.loc.file.clone(),
                    w.line,
                    "C010",
                    format!("`watches {}` in `{}/{}` matches no versioned file", w.path, c.id, r.id),
                ));
            }
        }
    }

    // A judged rule's own `evidence` must not repeat what its extension facts already find.
    for c in model.components.values() {
        for r in &c.rules {
            let Some(j) = &r.judged else { continue };
            let base = format!("{}/{}", c.id, r.id);
            let found: BTreeSet<&str> = marks.iter().filter(|m| m.line == 0 && m.reference == base).map(|m| m.file.as_str()).collect();
            for e in &j.evidence {
                let glob = open_slots(e);
                if let Some(f) = files.iter().find(|f| path_matches(&glob, f) && found.contains(f.as_str())) {
                    problems.push(Problem::error(
                        r.loc.file.clone(),
                        r.loc.line,
                        "C009",
                        format!("`evidence {e}` in `{base}` names {f}, which its extension fact already finds: drop the `evidence` line"),
                    ));
                }
            }
        }
    }

    // A file an extension found as evidence cites that rule too.
    for row in &mut file_rows {
        for m in marks.iter().filter(|m| m.file == row.file && m.line == 0) {
            if !row.cites.contains(&m.reference) {
                row.cites.push(m.reference.clone());
            }
        }
    }

    let mut rules = vec![];
    for c in model.components.values() {
        for r in &c.rules {
            let base = format!("{}/{}", c.id, r.id);
            let cited_by: Vec<Mark> = marks
                .iter()
                .filter(|m| m.reference == base || m.reference.starts_with(&format!("{base}/")))
                .cloned()
                .collect();
            let parts = r
                .cases
                .iter()
                .map(|x| &x.id)
                .chain(r.examples.iter().map(|x| &x.id))
                .map(|p| {
                    let full = format!("{base}/{p}");
                    (p.clone(), cited_by.iter().filter(|m| m.reference == full).count())
                })
                .collect();
            rules.push(RuleCoverage {
                cited_by,
                parts,
                judged_by: r.judged.as_ref().map(|j| j.by.clone()),
                reference: base,
            });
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
    marks.retain(|m| m.line == 0 || resolve(model, &m.reference).is_ok());
    Ok(Report { root: root.display().to_string(), versioned_files: files.len(), rules, machines, files: file_rows, problems, marks })
}

pub fn print(rep: &Report) {
    println!("Coverage of {} ({} versioned files)\n", rep.root, rep.versioned_files);
    println!("Rules");
    let w = rep.rules.iter().map(|r| r.reference.len()).max().unwrap_or(0);
    for r in &rep.rules {
        let n = r.cited_by.iter().map(|m| &m.file).collect::<std::collections::BTreeSet<_>>().len();
        let status = match (n, &r.judged_by) {
            (0, Some(by)) => format!("judged by {by}"),
            (0, None) => "— no artifact cites it".to_string(),
            (n, _) => format!("{n} artifact{}", if n == 1 { "" } else { "s" }),
        };
        let parts = if r.parts.is_empty() {
            String::new()
        } else {
            let ps: Vec<String> = r.parts.iter().map(|(p, k)| format!("{p} {}", if *k > 0 { "✓" } else { "·" })).collect();
            format!("   [{}]", ps.join(", "))
        };
        println!("  {:w$}  {status}{parts}", r.reference);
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
    println!("\nDeletion test (versioned files, without specs)");
    let names = ["cites a rule", "owned, no rule cited", "no spec at all"];
    for (i, name) in names.iter().enumerate() {
        let list: Vec<&str> = rep
            .files
            .iter()
            .filter(|f| f.exempt.is_none())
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
    let exempt: Vec<&FileCoverage> = rep.files.iter().filter(|f| f.exempt.is_some()).collect();
    if !exempt.is_empty() {
        println!("\nExempt (left out of the test)");
        for f in exempt {
            println!("  {}  — {}", f.file, f.exempt.as_deref().unwrap_or_default());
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
    fn open_slots_leave_each_dimension_open() {
        assert_eq!(open_slots("shots/total-{Lang}-{Theme}.png"), "shots/total-*-*.png");
        assert_eq!(open_slots("shots/total.png"), "shots/total.png");
        assert_eq!(open_slots("shots/{Lang}/a.png"), "shots/*/a.png");
        assert_eq!(open_slots("shots/{unclosed.png"), "shots/{unclosed.png");
        assert!(path_matches(&open_slots("shots/total-{Lang}.png"), "shots/total-es.png"));
        assert!(!path_matches(&open_slots("shots/total-{Lang}.png"), "shots/es/total.png"));
    }

    #[test]
    fn transitions_are_cited_by_event_and_ambiguous_events_are_refused() {
        let src = "component x;\n\nmachine Phase {\n  states a*, b, done!, gone!;\n  go: a -> b;\n  drained: b -> done [to complete];\n  drained: b -> gone [to cancel];\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(resolve(&model, "x/Phase/go").unwrap(), ("x/Phase".to_string(), Some("go".to_string())));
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
                ("x.probata".to_string(), 5, "`owns lib/` of `x` matches no versioned file".to_string()),
                ("x.probata".to_string(), 4, "`owns not src/gone/` of `x` matches no versioned file".to_string()),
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
}
