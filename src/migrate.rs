// implements: migration
//! Writing a project of the form before 0.11 in the form of this version: its specs, its
//! `probata.toml` and the marks of its files, all at once or not at all, and what passed with them.
//! Nothing else reads the old form.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::diag::{Diagnostic, Severity};
use crate::methods::{carry, package};
use crate::model::{MANUAL, Model, TESTS};
use crate::rename::Writes;
use crate::{Kind, Source, coverage, ledger, verify};

/// What a migration changed, or would change.
pub struct Migration {
    pub files: Vec<Change>,
    /// The results that held before.
    pub passed: usize,
    /// How many of them were recorded again; none without writing.
    pub kept: Option<usize>,
}

/// A file as it was and as it is written.
pub struct Change {
    pub file: String,
    pub before: String,
    pub after: String,
}

impl Change {
    /// The lines taken out and put in, as `-line` and `+line`.
    pub fn lines(&self) -> Vec<String> {
        let (old, new): (Vec<&str>, Vec<&str>) = (self.before.lines().collect(), self.after.lines().collect());
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
        let (old, new) = (&old[start..old.len() - end], &new[start..new.len() - end]);
        let mut common = vec![vec![0u32; new.len() + 1]; old.len() + 1];
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                common[i][j] = if old[i] == new[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
            }
        }
        let (mut i, mut j, mut out) = (0, 0, vec![]);
        while i < old.len() || j < new.len() {
            if i < old.len() && j < new.len() && old[i] == new[j] {
                (i, j) = (i + 1, j + 1);
            } else if j == new.len() || (i < old.len() && common[i + 1][j] >= common[i][j + 1]) {
                out.push(format!("-{}", old[i]));
                i += 1;
            } else {
                out.push(format!("+{}", new[j]));
                j += 1;
            }
        }
        out
    }
}

/// What a method of the old form becomes.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Way {
    /// Tests, run by the extension or the runner of this name.
    Runs(String),
    Judged(String),
    Manual,
}

impl Way {
    fn tag(&self) -> &str {
        match self {
            Way::Runs(name) | Way::Judged(name) => name,
            Way::Manual => MANUAL,
        }
    }
}

type Ways = BTreeMap<String, Way>;

/// Writes the project at `root` in the form of this version, or with `dry_run` only says how. When
/// something cannot be converted no file changes, and each reason is returned.
pub fn migrate(root: &Path, specs: &[PathBuf], dry_run: bool) -> Result<Migration, Vec<String>> {
    let one = |why: String| vec![why];
    let (sources, unread) = crate::sources(&Source::Folder, specs).map_err(one)?;
    refuse(&unread)?;
    let mut writes = Writes::default();
    let old = sources.iter().any(|(name, text)| Kind::of(name) == Kind::Project && has_methods(text));
    let before = old.then(|| crate::load_before(specs, root));
    if let Some(ws) = &before {
        refuse(&ws.diags)?;
        let converted = convert(&ws.model, root, &sources)?;
        for ((name, _), text) in sources.iter().zip(&converted) {
            writes.put(Path::new(name), name.clone(), text.clone());
        }
        let after: Vec<(String, String)> = sources.iter().map(|(name, _)| name.clone()).zip(converted).collect();
        let (model, diags) = crate::analyze_at(&after, root);
        refuse(&diags)?;
        same_proofs(&ws.model, &model, &ways(&ws.model)?)?;
    }
    let exempt: Vec<String> = match &before {
        Some(ws) => ws.model.components.values().flat_map(|c| &c.exempt).map(|e| e.path.clone()).collect(),
        None => crate::analyze_at(&sources, root).0.components.values().flat_map(|c| &c.exempt).map(|e| e.path.clone()).collect(),
    };
    strip_marks(root, &exempt, &mut writes)?;

    let mut kept = carry::Kept::default();
    if let Some(ws) = &before {
        let store = ledger::store::open(root).map_err(one)?;
        if !dry_run {
            store.read_specs(specs);
            crate::api::tell(store.fetch().map_err(one)?);
        }
        let cx = verify::context(&ws.model, root).map_err(one)?;
        cx.memoize_hashes();
        kept = carry::collect(&cx).map_err(one)?;
    }
    let mut files = vec![];
    for (path, shown, after) in writes.iter() {
        let before = std::fs::read_to_string(path).map_err(|e| one(format!("{shown}: {e}")))?;
        if before != *after {
            files.push(Change { file: shown.clone(), before, after: after.clone() });
        }
    }
    let passed = kept.len();
    if dry_run || files.is_empty() {
        return Ok(Migration { files, passed, kept: None });
    }
    writes.apply().map_err(one)?;
    let kept = match before {
        Some(_) => record(root, specs, kept).map_err(|why| one(format!("the files are written, and what passed could not be recorded again: {why}")))?,
        None => 0,
    };
    Ok(Migration { files, passed, kept: Some(kept) })
}

fn record(root: &Path, specs: &[PathBuf], kept: carry::Kept) -> Result<usize, String> {
    let ws = crate::load(specs, root);
    let cx = verify::context(&ws.model, root)?;
    cx.memoize_hashes();
    let count = carry::restore(&cx, kept)?;
    crate::api::tell(ledger::finish(root)?);
    Ok(count)
}

fn refuse(diags: &[Diagnostic]) -> Result<(), Vec<String>> {
    let errors: Vec<String> = diags.iter().filter(|d| d.severity == Severity::Error).map(|d| d.to_string()).collect();
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

fn has_methods(text: &str) -> bool {
    text.parse::<toml::Table>().is_ok_and(|t| t.contains_key("method"))
}

/// What each method becomes. Two that become one must run or judge the same way.
fn ways(model: &Model) -> Result<Ways, Vec<String>> {
    let mut out = Ways::new();
    let mut wrong = vec![];
    for name in model.methods.keys() {
        let way = match (model.judged.get(name), model.bindings.get(name)) {
            (Some(j), _) => Way::Judged(j.kind.clone()),
            (None, Some(uses)) => Way::Runs(uses.split('/').next().unwrap_or(uses).to_string()),
            (None, None) if name == MANUAL => Way::Manual,
            (None, None) => Way::Runs(name.clone()),
        };
        for (other, _) in out.iter().filter(|(_, w)| **w == way) {
            if let Some(why) = difference(model, other, name) {
                wrong.push(format!("the methods `{other}` and `{name}` both become `{}`, and {why}: give them the same settings, or a runner of their own with its `path`", way.tag()));
            }
        }
        out.insert(name.clone(), way);
    }
    if wrong.is_empty() { Ok(out) } else { Err(wrong) }
}

/// What keeps two methods from being one. Two limits of time do not: the longer one stays.
fn difference(model: &Model, a: &str, b: &str) -> Option<String> {
    if let (Some(x), Some(y)) = (model.judged.get(a), model.judged.get(b)) {
        return (x != y).then(|| format!("`{}` judges with {:?} and `{}` with {:?}", x.by, x.instructions, y.by, y.instructions));
    }
    if model.bindings.contains_key(a) != model.bindings.contains_key(b) {
        return Some("one is an extension and the other a runner of the project".into());
    }
    let settings = |name: &str| {
        let mut all = model.runners.get(name).map(|r| crate::rules::props_json(&r.settings)).unwrap_or_else(|| serde_json::json!({}));
        all.as_object_mut().expect("settings are an object").remove("timeout");
        all
    };
    let (x, y) = (settings(a), settings(b));
    (x != y).then(|| format!("their settings differ, {x} and {y}"))
}

/// Each spec file in the form of this version, in the order given.
fn convert(model: &Model, root: &Path, sources: &[(String, String)]) -> Result<Vec<String>, Vec<String>> {
    let ways = ways(model)?;
    let used: BTreeSet<&str> = model.components.values()
        .flat_map(|c| c.rules.iter().flat_map(|r| r.methods().into_iter().flatten()).chain(c.machines.iter().flat_map(|m| m.methods())))
        .collect();
    let mut known: BTreeSet<String> = package::folders(root).into_iter().collect();
    // What runs nothing yet keeps its name, so the rules that ask for it still say so.
    let named: BTreeSet<&str> = ways.iter()
        .filter(|(old, way)| matches!(way, Way::Runs(new) if !known.contains(new)) && (used.contains(old.as_str()) || model.runners.contains_key(*old)))
        .map(|(old, _)| old.as_str()).collect();
    known.extend(named.iter().map(|old| ways[*old].tag().to_string()));
    Ok(sources.iter().map(|(name, text)| match Kind::of(name) {
        Kind::Project => project_text(text, model, &ways, &named),
        Kind::Feature => feature_text(text, &ways, tags_of(model, name, &ways, &known)),
        Kind::Sidecar => machines_text(text, name, model, &ways, &known),
        _ => text.clone(),
    }).collect())
}

/// A table of a TOML file: the comments above it, its header and the lines below it.
struct Block {
    above: Vec<String>,
    header: Option<String>,
    body: Vec<String>,
}

fn header_of(line: &str) -> Option<&str> {
    let name = line.split('#').next()?.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "._- ".contains(c))).then_some(name)
}

fn blocks(text: &str) -> Vec<Block> {
    let mut out = vec![Block { above: vec![], header: None, body: vec![] }];
    for line in text.lines() {
        let last = out.last_mut().expect("the lines before the first table");
        match header_of(line) {
            Some(name) => {
                let comments = last.body.iter().rev().take_while(|l| l.trim_start().starts_with('#')).count();
                let above = last.body.split_off(last.body.len() - comments);
                out.push(Block { above, header: Some(name.into()), body: vec![] });
            }
            None => last.body.push(line.into()),
        }
    }
    out
}

fn key_of(line: &str) -> Option<&str> {
    line.split_once('=').map(|(key, _)| key.trim())
}

/// The seconds a runner gives its tests, and how it says so.
fn timeout(model: &Model, method: &str) -> (u64, Option<String>) {
    let said = model.runners.get(method).and_then(|r| r.settings.iter().find(|p| p.name == "timeout")).map(|p| p.value.to_json());
    let said = said.and_then(|v| v.as_str().map(str::to_string));
    let secs = said.as_deref().and_then(crate::model::duration_secs).unwrap_or(crate::methods::DEFAULT_TIMEOUT.as_secs());
    (secs, said)
}

fn project_text(text: &str, model: &Model, ways: &Ways, named: &BTreeSet<&str>) -> String {
    let mut out: Vec<String> = vec![];
    let mut written: BTreeSet<String> = BTreeSet::new();
    let all = blocks(text);
    let has_runner = |name: &str| all.iter().any(|b| b.header.as_deref() == Some(&format!("runner.{name}")));
    for block in &all {
        let old = block.header.as_deref().and_then(|h| h.split_once('.')).map(|(table, name)| (table.trim(), name.trim()));
        let way = old.and_then(|(_, name)| ways.get(name));
        let (header, body): (Option<String>, Vec<String>) = match (old, way) {
            (Some(("method", _)), Some(Way::Judged(kind))) => {
                let body: Vec<String> = block.body.iter().filter(|l| key_of(l) != Some("judged")).cloned().collect();
                (body.iter().any(|l| key_of(l).is_some()).then(|| format!("judge.{kind}")), body)
            }
            (Some(("method", name)), Some(Way::Runs(new))) => ((named.contains(name) && !has_runner(name)).then(|| format!("runner.{new}")), vec![]),
            (Some(("method", _)), _) => (None, vec![]),
            (Some(("runner", name)), Some(Way::Runs(new))) => {
                let packaged = model.packages.contains_key(name);
                let longest = ways.iter().filter(|(_, w)| **w == Way::Runs(new.clone())).map(|(m, _)| timeout(model, m)).max().and_then(|(_, said)| said);
                let mut body: Vec<String> = block.body.iter().filter(|l| !(key_of(l) == Some("timeout") || packaged && key_of(l) == Some("path"))).cloned().collect();
                if let Some(said) = longest {
                    let at = block.body.iter().filter(|l| !(packaged && key_of(l) == Some("path"))).position(|l| key_of(l) == Some("timeout")).unwrap_or(0);
                    body.insert(at.min(body.len()), format!("timeout = {said:?}"));
                }
                ((!packaged || body.iter().any(|l| key_of(l).is_some())).then(|| format!("runner.{new}")), body)
            }
            (Some(_), _) => (block.header.clone(), block.body.clone()),
            (None, _) => (block.header.clone(), block.body.clone()),
        };
        if !block.above.is_empty() {
            out.push(String::new());
            out.extend(block.above.iter().cloned());
        }
        match header {
            Some(name) if written.insert(name.clone()) => {
                if block.above.is_empty() {
                    out.push(String::new());
                }
                out.push(format!("[{name}]"));
                out.extend(body);
            }
            Some(_) => {}
            None if block.header.is_none() => out.extend(body),
            None => out.push(String::new()),
        }
    }
    let mut tidy: Vec<String> = vec![];
    for line in out {
        if !line.trim().is_empty() || tidy.last().is_some_and(|l| !l.trim().is_empty()) {
            tidy.push(line);
        }
    }
    while tidy.last().is_some_and(|l| l.trim().is_empty()) {
        tidy.pop();
    }
    if tidy.is_empty() { String::new() } else { tidy.join("\n") + "\n" }
}

/// Where a feature says what runs its tests.
enum Tags {
    /// Nowhere: only one thing can.
    Nowhere,
    /// Once, for every rule of the file.
    Once(String),
    AsWritten,
}

fn tags_of(model: &Model, file: &str, ways: &Ways, known: &BTreeSet<String>) -> Tags {
    let proofs: Vec<BTreeSet<&Way>> = model.components.values().flat_map(|c| &c.rules).filter(|r| r.loc.file == file)
        .filter_map(|r| Some(r.methods()?.filter_map(|m| ways.get(m)).collect())).collect();
    let runs = |p: &BTreeSet<&Way>| p.iter().filter(|w| matches!(w, Way::Runs(_))).map(|w| w.tag().to_string()).collect::<Vec<_>>();
    if known.len() == 1 && proofs.iter().all(|p| runs(p).is_empty() || p.len() == runs(p).len()) {
        return Tags::Nowhere;
    }
    let same: BTreeSet<Vec<String>> = proofs.iter().map(runs).collect();
    match same.into_iter().collect::<Vec<_>>().as_slice() {
        [only] if only.len() == 1 => Tags::Once(only[0].clone()),
        _ => Tags::AsWritten,
    }
}

fn feature_text(text: &str, ways: &Ways, tags: Tags) -> String {
    let mut out = String::with_capacity(text.len());
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut hoisted = match &tags {
        Tags::Once(name) => Some(name.as_str()),
        _ => None,
    };
    // The last line of tags above the feature's own line, where its tag goes.
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let is_blank = |l: &str| l.trim().is_empty() || l.trim_start().starts_with('#');
    let feature = lines.iter().position(|l| !is_blank(l) && !l.trim_start().starts_with('@')).unwrap_or(lines.len());
    let above = lines[..feature].iter().rposition(|l| l.trim_start().starts_with('@'));
    for (at, line) in lines.iter().enumerate() {
        let ending = &line[line.trim_end_matches(['\n', '\r']).len()..];
        if at == feature && above.is_none() && let Some(name) = hoisted.take() {
            out.push_str(&format!("@{name}{}", if ending.is_empty() { "\n" } else { ending }));
        }
        if !line.trim_start().starts_with('@') {
            if !is_blank(line) {
                seen.clear();
            }
            out.push_str(line);
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        let mut words: Vec<String> = vec![];
        let mut comment = false;
        for word in line.split_whitespace() {
            comment |= word.starts_with('#');
            let way = word.strip_prefix('@').filter(|_| !comment).and_then(|name| ways.get(name));
            match way {
                Some(Way::Runs(_)) if !matches!(tags, Tags::AsWritten) => {}
                Some(way) if !seen.insert(way.tag().into()) => {}
                Some(way) => words.push(format!("@{}", way.tag())),
                None => words.push(word.into()),
            }
        }
        if above == Some(at) && let Some(name) = hoisted.take() {
            let end = words.iter().position(|w| w.starts_with('#')).unwrap_or(words.len());
            words.insert(end, format!("@{name}"));
        }
        if !words.is_empty() {
            out.push_str(&format!("{indent}{}{ending}", words.join(" ")));
        }
    }
    out
}

/// The `verify` of each machine of the file.
fn machines_text(text: &str, file: &str, model: &Model, ways: &Ways, known: &BTreeSet<String>) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let mut machines: Vec<_> = model.components.values().flat_map(|c| &c.machines).filter(|m| m.loc.file == file && m.verify_line > 0).collect();
    machines.sort_by_key(|m| std::cmp::Reverse(m.verify_line));
    for m in machines {
        let at = m.verify_line as usize - 1;
        let Some(last) = lines.iter().enumerate().skip(at).find(|(_, l)| l.contains(']')).map(|(i, _)| i) else { continue };
        let now: BTreeSet<&Way> = m.methods().filter_map(|name| ways.get(name)).collect();
        let alone = known.len() == 1 && now.iter().all(|w| matches!(w, Way::Runs(_)));
        let names: Vec<String> = now.iter().map(|w| format!("{:?}", w.tag())).collect();
        let indent: String = lines[at].chars().take_while(|c| c.is_whitespace()).collect();
        let new = if alone { vec![] } else { vec![format!("{indent}verify = [{}]\n", names.join(", "))] };
        lines.splice(at..=last, new);
    }
    lines.concat()
}

/// Checks that every rule and event is proved as it was, said in the new form.
fn same_proofs(old: &Model, new: &Model, ways: &Ways) -> Result<(), Vec<String>> {
    let proofs = |model: &Model| -> BTreeMap<String, BTreeSet<String>> {
        let said = |name: &str| if model.before { ways.get(name).map_or(name, |w| w.tag()).to_string() } else { name.to_string() };
        model.components.values().flat_map(|c| {
            let rules = c.rules.iter().filter_map(|r| Some((format!("{}/{}", c.id, r.id), r.methods()?.map(said).collect())));
            rules.chain(c.machines.iter().map(|m| (format!("{}/{}", c.id, m.id), m.methods().map(said).collect()))).collect::<Vec<_>>()
        }).collect()
    };
    let (was, is) = (proofs(old), proofs(new));
    let listed = |names: Option<&BTreeSet<String>>| names.map_or("nothing".into(), |n| n.iter().map(|m| format!("`{m}`")).collect::<Vec<_>>().join(", "));
    let wrong: Vec<String> = was.keys().chain(is.keys()).collect::<BTreeSet<_>>().into_iter()
        .filter(|r| was.get(*r) != is.get(*r) && is.get(*r).is_none_or(|n| !n.contains(TESTS)))
        .map(|r| format!("`{r}` was proved by {} and would be by {}: write it by hand", listed(was.get(r)), listed(is.get(r)))).collect();
    if wrong.is_empty() { Ok(()) } else { Err(wrong) }
}

/// Takes the methods out of the marks of every file that counts. A file a component leaves out holds
/// samples, not marks.
fn strip_marks(root: &Path, exempt: &[String], writes: &mut Writes) -> Result<(), Vec<String>> {
    let mut wrong = vec![];
    for file in crate::folder::files(root).map_err(|e| vec![e])? {
        if crate::is_spec_name(&file) || exempt.iter().any(|e| coverage::path_matches(e, &file)) {
            continue;
        }
        let path = root.join(&file);
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if crate::folder::is_binary(&bytes) || !verify::may_hold_marks(&bytes) {
            continue;
        }
        let stripped = |text: &str| text.split_inclusive('\n').map(coverage::without_methods).collect::<String>();
        match String::from_utf8(bytes) {
            Ok(text) => {
                let new = stripped(&text);
                if new != text {
                    writes.put(&path, file, new);
                }
            }
            Err(e) => {
                let text = String::from_utf8_lossy(e.as_bytes()).into_owned();
                if stripped(&text) != text {
                    wrong.push(format!("{file} has marks that name methods but is not valid UTF-8: they cannot be rewritten until it is"));
                }
            }
        }
    }
    if wrong.is_empty() { Ok(()) } else { Err(wrong) }
}

#[cfg(test)]
mod tests;
