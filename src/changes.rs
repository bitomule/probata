// implements: projections
//! Change marks: the specs read over a baseline. With `--against <git-rev>`, `view` and `graph`
//! read the specs at that revision (with `git ls-tree` and `git show`, never checking anything
//! out) and mark every component, rule, event and decision as `new`, `changed`, `removed`
//! or `unchanged` against it, a rule also as `renamed`, and a rule or decision as `moved`. A `changed` item carries `was`: the previous value of exactly the
//! fields that changed. Items are compared by meaning, never by layout: moving a rule, reformatting
//! it or editing a comment changes nothing. Removed items are kept, with their old content, so a
//! client draws a change to the specs as marked sheets.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::model::{Component, Decision, Link, Machine, Model, Rule};
use crate::rules::PValue;
use crate::verify::Context;

pub type Fields = Map<String, Value>;

pub(crate) fn git(dir: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if let Some(bytes) = input {
        // Written from another thread, so a large answer never blocks on a full pipe.
        let mut stdin = child.stdin.take().unwrap();
        let bytes = bytes.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("`git {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// A path as the file system resolves it, even when its last parts no longer exist on disk.
pub(crate) fn resolved(p: &Path) -> Result<PathBuf, String> {
    let mut tail = vec![];
    let mut at = if p.as_os_str().is_empty() { Path::new(".") } else { p };
    loop {
        if let Ok(real) = at.canonicalize() {
            return Ok(tail.iter().rev().fold(real, |acc: PathBuf, part| acc.join(part)));
        }
        let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
            return Err(format!("`{}` is not inside a folder git can read", p.display()));
        };
        tail.push(name.to_os_string());
        at = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
    }
}

/// The spec files (`.feature`, `probata.toml`, `<name>.toml` beside a feature, `adr/*.md`) under
/// `paths` at `rev`, with their text, named as reading the folder names
/// them (each given path joined with the file's place under it), and the diagnostics of the ones
/// the folder reader would refuse (`P000`). The folders `check` skips are left out; ignore files
/// decide only what the walk of a folder on disk counts. Four `git` calls whatever the number of
/// files: the revision, the file list, and every text in one batch. Nothing is checked out.
pub fn sources_at(rev: &str, paths: &[PathBuf]) -> Result<(Vec<(String, String)>, Vec<crate::diag::Diagnostic>), String> {
    let Some(first) = paths.first() else { return Ok((vec![], vec![])) };
    let first = resolved(first)?;
    let dir = if first.is_dir() { first.clone() } else { first.parent().map(Path::to_path_buf).unwrap_or(first.clone()) };
    let top = PathBuf::from(String::from_utf8_lossy(&git(&dir, &["rev-parse", "--show-toplevel"], None)?).trim());
    let top = top.canonicalize().unwrap_or(top);
    let commit = git(&top, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")], None).map_err(|_| format!("`{rev}` is not a revision git knows"))?;
    let commit = String::from_utf8_lossy(&commit).trim().to_string();
    // Each given path: as given, and where it sits in the repository.
    let mut given = vec![];
    for p in paths {
        let inside = resolved(p)?.strip_prefix(&top).map(Path::to_path_buf).map_err(|_| format!("`{}` is outside the repository at {}", p.display(), top.display()))?;
        given.push((p.clone(), inside));
    }
    let mut args: Vec<String> = ["ls-tree", "-r", "-z", "--full-name", "--name-only", &commit, "--"].map(String::from).to_vec();
    args.extend(given.iter().map(|(_, inside)| if inside.as_os_str().is_empty() { ".".to_string() } else { inside.display().to_string() }));
    let listed = git(&top, &args.iter().map(String::as_str).collect::<Vec<_>>(), None)?;
    let listed = String::from_utf8_lossy(&listed);
    let mut wanted: BTreeMap<String, Option<PathBuf>> = BTreeMap::new();
    let mut specs: Vec<(PathBuf, String)> = vec![];
    for full in listed.split('\0').filter(|n| crate::candidate(Path::new(n))) {
        let Some((as_given, below)) = given.iter().find_map(|(p, inside)| Path::new(full).strip_prefix(inside).ok().map(|below| (p, below))) else { continue };
        wanted.insert(full.to_string(), None);
        let skipped = below.parent().into_iter().flat_map(|d| d.components()).any(|c| crate::skipped_dir(c.as_os_str()));
        if !skipped {
            let name = if below.as_os_str().is_empty() { as_given.clone() } else { as_given.join(below) };
            specs.push((name, full.to_string()));
        }
    }
    let request: String = wanted.keys().map(|n| format!("{commit}:{n}\n")).collect();
    let out = git(&top, &["cat-file", "--batch"], Some(request.as_bytes()))?;
    let bytes: BTreeMap<String, Vec<u8>> = wanted.into_keys().zip(split_batch(&out)?).collect();
    let (mut texts, mut diags) = (BTreeMap::new(), vec![]);
    for (name, full) in specs {
        let shown = name.display().to_string();
        match crate::folder::spec_text(bytes[&full].clone()) {
            Ok(text) => {
                texts.insert(name, text);
            }
            Err(e) => {
                let mut d = crate::diag::Diagnostic::error(Default::default(), "P000", format!("cannot read: {e}"));
                d.file = shown;
                diags.push(d);
            }
        }
    }
    // A TOML or Markdown file is a spec only beside the feature it belongs to, as on disk.
    let mut texts: Vec<(String, String)> = texts.into_iter().map(|(n, t)| (n.display().to_string(), t)).collect();
    let mut keep = crate::specs_among(&texts.iter().map(|(n, _)| PathBuf::from(n)).collect::<Vec<_>>()).into_iter();
    texts.retain(|_| keep.next().unwrap_or(true));
    Ok((texts, diags))
}

/// The objects of `git cat-file --batch`: `<sha> <type> <size>\n<bytes>\n` each.
pub(crate) fn split_batch(mut out: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut texts = vec![];
    while !out.is_empty() {
        let nl = out.iter().position(|b| *b == b'\n').ok_or("git cat-file: a header without its end")?;
        let header = String::from_utf8_lossy(&out[..nl]).to_string();
        let size: usize = header.rsplit(' ').next().and_then(|x| x.parse().ok()).ok_or_else(|| format!("git cat-file: `{header}`"))?;
        let body = out.get(nl + 1..nl + 1 + size).ok_or("git cat-file: a short object")?;
        texts.push(body.to_vec());
        out = out.get(nl + 2 + size..).unwrap_or(&[]);
    }
    Ok(texts)
}

/// The model at the baseline, with the revision it was read at.
pub struct Baseline {
    pub rev: String,
    pub model: Model,
    /// How many errors the baseline's specs have: they are compared as far as they can be read.
    pub errors: usize,
}

impl Baseline {
    /// A baseline from spec files a caller already holds (a library, an editor): no git, no disk.
    pub fn from_sources(rev: &str, sources: &[(String, String)]) -> Baseline {
        Baseline::from_read(rev, sources, &[])
    }

    /// A baseline from spec files and the diagnostics of the ones that could not be read.
    pub fn from_read(rev: &str, sources: &[(String, String)], unread: &[crate::diag::Diagnostic]) -> Baseline {
        let (model, diags) = crate::analyze(sources);
        let errors = diags.iter().chain(unread).filter(|d| d.severity == crate::diag::Severity::Error).count();
        Baseline { rev: rev.to_string(), model, errors }
    }
}

/// The baseline at a git revision: the CLI's edge, where git is read.
pub fn baseline(rev: &str, paths: &[PathBuf]) -> Result<Baseline, String> {
    let (sources, unread) = sources_at(rev, paths)?;
    Ok(Baseline::from_read(rev, &sources, &unread))
}

// ---------- meanings ----------

/// An item's meaning as fields: its model without source locations and without its ID.
pub fn meaning<T: Serialize>(x: &T) -> Fields {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("loc");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(x).unwrap_or_default();
    strip(&mut v);
    let mut m = match v {
        Value::Object(m) => m,
        _ => Fields::new(),
    };
    m.remove("id");
    m
}

/// A rule's meaning: its title, properties, parent and the decisions it rests on.
pub fn rule_meaning(r: &Rule) -> Fields {
    let mut m = Fields::new();
    m.insert("title".into(), json!(r.title));
    m.insert("properties".into(), crate::rules::props_json(&r.props));
    m.insert("parent".into(), json!(r.parent));
    m.insert("rests_on".into(), json!(r.rests_on.iter().map(|l| &l.path).collect::<Vec<_>>()));
    m
}

pub fn decision_meaning(d: &Decision) -> Fields {
    let mut m = Fields::new();
    m.insert("status".into(), json!(d.status));
    m.insert("title".into(), json!(d.title));
    m.insert("body".into(), json!(d.body));
    m.insert("supersedes".into(), json!(d.supersedes.as_ref().map(|l| &l.path)));
    m.insert("superseded_by".into(), json!(d.superseded_by.as_ref().map(|l| &l.path)));
    m
}

pub fn component_meaning(c: &Component) -> Fields {
    let mut m = Fields::new();
    m.insert("depends".into(), json!(c.depends.iter().map(|d| &d.component).collect::<Vec<_>>()));
    m.insert("exempt".into(), json!(c.exempt.iter().map(|e| &e.path).collect::<Vec<_>>()));
    if !c.boundaries.is_empty() {
        m.insert("boundaries".into(), json!(c.boundaries.iter().map(|b| json!({ "id": b.id, "properties": crate::rules::props_json(&b.props) })).collect::<Vec<_>>()));
    }
    m
}

/// An event's meaning: its transitions (sources, target, guard). What runs its tests is no part of it.
pub fn event_meaning(m: &Machine, event: &str) -> Fields {
    let ts: Vec<Value> = m.transitions.iter().filter(|t| t.event == event).map(|t| json!({ "from": t.from, "to": t.to, "guard": t.guard })).collect();
    let mut f = Fields::new();
    f.insert("transitions".into(), json!(ts));
    f
}

// ---------- marks ----------

/// The mark of an item from its meaning before and after: `new`, `removed`, `unchanged`, or
/// `changed` with the previous value of each field that differs (`null` for one it lacked).
pub fn mark(before: Option<&Fields>, after: Option<&Fields>) -> (&'static str, Option<Value>) {
    match (before, after) {
        (None, Some(_)) => ("new", None),
        (Some(_), None) => ("removed", None),
        (None, None) => ("unchanged", None),
        (Some(b), Some(a)) => {
            let mut was = Fields::new();
            let keys: Vec<&String> = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))).collect();
            for k in keys {
                let (x, y) = (b.get(k).unwrap_or(&Value::Null), a.get(k).unwrap_or(&Value::Null));
                if x != y {
                    was.insert(k.clone(), x.clone());
                }
            }
            if was.is_empty() { ("unchanged", None) } else { ("changed", Some(Value::Object(was))) }
        }
    }
}

/// Writes a mark on a JSON item.
pub fn put(v: &mut Value, (change, was): (&'static str, Option<Value>)) {
    v["change"] = json!(change);
    if let Some(w) = was {
        v["was"] = w;
    }
}

pub fn find_rule<'a>(m: &'a Model, reference: &str) -> Option<(&'a Component, &'a Rule)> {
    let (c, r) = reference.split_once('/')?;
    let comp = m.components.get(c)?;
    comp.rules.iter().find(|x| x.id == r).map(|r| (comp, r))
}

pub fn find_decision<'a>(m: &'a Model, reference: &str) -> Option<(&'a Component, &'a Decision)> {
    let (c, d) = reference.split_once('/')?;
    let comp = m.components.get(c)?;
    comp.decisions.iter().find(|x| x.id == d).map(|d| (comp, d))
}

pub fn find_machine<'a>(m: &'a Model, component: &str, machine: &str) -> Option<&'a Machine> {
    m.components.get(component)?.machines.iter().find(|x| x.id == machine)
}

/// Every rule reference of a model, in model order.
pub fn rule_refs(m: &Model) -> Vec<String> {
    m.components.values().flat_map(|c| c.rules.iter().map(move |r| format!("{}/{}", c.id, r.id))).collect()
}

pub fn decision_refs(m: &Model) -> Vec<String> {
    m.components.values().flat_map(|c| c.decisions.iter().map(move |d| format!("{}/{}", c.id, d.id))).collect()
}

/// Every event of a model: (component, machine, event).
pub fn event_refs(m: &Model) -> Vec<(String, String, String)> {
    let mut out = vec![];
    for c in m.components.values() {
        for mc in &c.machines {
            let mut seen = BTreeSet::new();
            for t in mc.transitions.iter().filter(|t| seen.insert(t.event.clone())) {
                out.push((c.id.clone(), mc.id.clone(), t.event.clone()));
            }
        }
    }
    out
}

pub fn rule_mark(before: &Model, after: &Model, pairs: &RulePairs, reference: &str) -> (&'static str, Option<Value>) {
    let earlier = pairs.of_new.get(reference).map_or(reference, |(old, _)| old.as_str());
    let said = |m, r| find_rule(m, r).map(|(_, rule)| rule.description.as_deref());
    with_description(meaning_mark(before, after, pairs, reference), said(before, earlier), said(after, reference))
}

/// Adds the earlier prose of an item whose prose differs. Prose is not meaning, so the mark stays.
fn with_description((change, was): (&'static str, Option<Value>), before: Option<Option<&str>>, after: Option<Option<&str>>) -> (&'static str, Option<Value>) {
    match (before, after) {
        (Some(before), Some(after)) if before != after => {
            let mut was = was.unwrap_or_else(|| json!({}));
            was["description"] = json!(before);
            (change, Some(was))
        }
        _ => (change, was),
    }
}

/// Writes on a rule its mark and, when its steps changed, which were added and removed.
pub fn put_rule(v: &mut Value, before: &Model, after: &Model, pairs: &RulePairs, reference: &str) {
    let mark = rule_mark(before, after, pairs, reference);
    if mark.0 == "changed"
        && let (Some((_, old)), Some((_, new))) = (find_rule(before, reference), find_rule(after, reference))
        && let Some(steps) = step_changes(old, new)
    {
        v["step_changes"] = steps;
    }
    put(v, mark);
}

fn section_steps(r: &Rule, section: &str) -> Vec<Value> {
    if section == "given" {
        return crate::rules::steps(r);
    }
    let text = |value: &PValue| match value {
        PValue::Text(text) => Some(json!({ "text": text })),
        _ => None,
    };
    match r.props.iter().find(|p| p.name == section).map(|p| &p.value) {
        Some(PValue::List(items)) => items.iter().filter_map(text).collect(),
        Some(value) => text(value).into_iter().collect(),
        None => vec![],
    }
}

/// The `given`, `when` and `then` steps of a rule before and after, or `None` when all are equal.
fn step_changes(before: &Rule, after: &Rule) -> Option<Value> {
    let mut out = Fields::new();
    let mut differs = false;
    for section in ["given", "when", "then"] {
        let (old, new) = (section_steps(before, section), section_steps(after, section));
        differs |= old != new;
        if !old.is_empty() || !new.is_empty() {
            out.insert(section.into(), json!(diff_steps(&old, &new)));
        }
    }
    differs.then_some(Value::Object(out))
}

/// Two lists of steps as one, in order: those of their longest common sequence are `unchanged`,
/// the others `removed` or `added`.
fn diff_steps(before: &[Value], after: &[Value]) -> Vec<Value> {
    let mut common = vec![vec![0usize; after.len() + 1]; before.len() + 1];
    for i in (0..before.len()).rev() {
        for j in (0..after.len()).rev() {
            common[i][j] = if before[i] == after[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    let marked = |step: &Value, change: &str| {
        let mut step = step.clone();
        step["change"] = json!(change);
        step
    };
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < before.len() || j < after.len() {
        if i < before.len() && j < after.len() && before[i] == after[j] {
            out.push(marked(&after[j], "unchanged"));
            (i, j) = (i + 1, j + 1);
        } else if i < before.len() && (j == after.len() || common[i + 1][j] >= common[i][j + 1]) {
            out.push(marked(&before[i], "removed"));
            i += 1;
        } else {
            out.push(marked(&after[j], "added"));
            j += 1;
        }
    }
    out
}

fn meaning_mark(before: &Model, after: &Model, pairs: &RulePairs, reference: &str) -> (&'static str, Option<Value>) {
    let b = find_rule(before, reference).map(|(_, r)| rule_meaning(r));
    let a = find_rule(after, reference).map(|(_, r)| rule_meaning(r));
    if let (None, Some(_)) = (&b, &a) {
        if let Some((old, kind)) = pairs.of_new.get(reference) {
            let (o, n) = (find_rule(before, old).expect("paired").1, find_rule(after, reference).expect("paired").1);
            let mut was = Fields::new();
            was.insert("ref".into(), json!(old));
            if o.title != n.title {
                was.insert("title".into(), json!(o.title));
            }
            if o.parent != n.parent {
                was.insert("parent".into(), json!(o.parent));
            }
            return (kind, Some(Value::Object(was)));
        }
    }
    mark(b.as_ref(), a.as_ref())
}

/// The rules renamed or moved between two models, and the decisions moved. Pairing compares every
/// removed rule with every added one, so it is found once and asked for each rule.
pub struct RulePairs {
    of_new: BTreeMap<String, (String, &'static str)>,
    old: BTreeSet<String>,
    decisions: DecisionPairs,
}

/// The decisions moved to another component: new reference → old one, and the old ones.
#[derive(Default)]
struct DecisionPairs {
    of_new: BTreeMap<String, String>,
    old: BTreeSet<String>,
}

impl DecisionPairs {
    fn of(found: &[(String, &Decision, String, &Decision)]) -> DecisionPairs {
        DecisionPairs {
            of_new: found.iter().map(|(new, _, old, _)| (new.clone(), old.clone())).collect(),
            old: found.iter().map(|(_, _, old, _)| old.clone()).collect(),
        }
    }

    /// The reference in the earlier model of the decision `reference` of the later one.
    fn before<'a>(&'a self, reference: &'a String) -> &'a String {
        self.of_new.get(reference).unwrap_or(reference)
    }
}

/// The decisions of `after` that `before` held in another component with the same ID and content.
/// The decision one supersedes, or that supersedes it, may have moved too.
fn decision_pairs(before: &Model, after: &Model) -> DecisionPairs {
    let of = |m: &Model, other: &Model| -> Vec<String> { decision_refs(m).into_iter().filter(|d| find_decision(other, d).is_none()).collect() };
    let mut removed: BTreeMap<&str, Vec<(String, &Decision)>> = BTreeMap::new();
    for old in of(before, after) {
        let d = find_decision(before, &old).expect("listed").1;
        removed.entry(&d.id).or_default().push((old, d));
    }
    let mut found = vec![];
    for new in of(after, before) {
        let d = find_decision(after, &new).expect("listed").1;
        let Some(olds) = removed.get_mut(d.id.as_str()) else { continue };
        if let Some(at) = olds.iter().position(|(_, o)| (&o.status, &o.title, &o.body) == (&d.status, &d.title, &d.body)) {
            let (old, o) = olds.remove(at);
            found.push((new, d, old, o));
        }
    }
    // One that now supersedes another decision did more than move, and so did those linked to it.
    loop {
        let pairs = DecisionPairs::of(&found);
        let paired = found.len();
        found.retain(|(_, d, _, o)| {
            [(&o.supersedes, &d.supersedes), (&o.superseded_by, &d.superseded_by)]
                .into_iter()
                .all(|(was, now)| was.as_ref().map(|l| &l.path) == now.as_ref().map(|l| pairs.before(&l.path)))
        });
        if found.len() == paired {
            return pairs;
        }
    }
}

/// The rules of `after` under a reference `before` lacks that `before` held under another one with
/// the same meaning: new reference → (old reference, `renamed` or `moved`). A rule is `renamed`
/// when it keeps its component and parent (a parent's rename renames its children too), and
/// `moved` when it keeps its title under another parent or component. A decision that only moved is
/// still the same one for the rules that rest on it.
pub fn rule_pairs(before: &Model, after: &Model) -> RulePairs {
    let decisions = decision_pairs(before, after);
    let removed: Vec<String> = rule_refs(before).into_iter().filter(|r| find_rule(after, r).is_none()).collect();
    let mut added: Vec<String> = rule_refs(after).into_iter().filter(|r| find_rule(before, r).is_none()).collect();
    if removed.is_empty() || added.is_empty() {
        return RulePairs { of_new: BTreeMap::new(), old: BTreeSet::new(), decisions };
    }
    // Parents first, so a child compares its parent as it is called now.
    added.sort_by_key(|r| r.matches('/').count());
    // A decision is compared by what it is, not by how it is written: `keep` or `shop/keep`.
    let rest = |r: &Rule, cited: &dyn Fn(&Link) -> String| {
        let mut properties = crate::rules::props_json(&r.props);
        if let Some(written) = properties.as_object_mut() {
            written.retain(|name, _| name != "rests on" && name != "applies to");
        }
        json!([properties, r.rests_on.iter().map(cited).collect::<Vec<_>>(), r.applies_to.as_ref().map(cited)]).to_string()
    };
    // Only rules that say the same can pair, so each added one looks among those, in their order.
    let mut alike: std::collections::HashMap<String, Vec<(&String, &Component, &Rule)>> = Default::default();
    for old in &removed {
        let (oc, or) = find_rule(before, old).expect("listed");
        alike.entry(rest(or, &|l| l.path.clone())).or_default().push((old, oc, or));
    }
    let (mut pairs, mut taken) = (BTreeMap::new(), BTreeMap::<String, String>::new());
    for new in &added {
        let (nc, nr) = find_rule(after, new).expect("listed");
        let found = alike.get(&rest(nr, &|l| decisions.before(&l.path).clone())).into_iter().flatten().filter(|(old, ..)| !taken.contains_key(*old)).find_map(|(old, oc, or)| {
            let parent = or.parent.as_ref().map(|p| taken.get(p).unwrap_or(p));
            if oc.id == nc.id && parent == nr.parent.as_ref() {
                Some(((*old).clone(), "renamed"))
            } else if or.title == nr.title {
                Some(((*old).clone(), "moved"))
            } else {
                None
            }
        });
        if let Some((old, kind)) = found {
            taken.insert(old.clone(), new.clone());
            pairs.insert(new.clone(), (old, kind));
        }
    }
    RulePairs { of_new: pairs, old: taken.into_keys().collect(), decisions }
}

/// Whether the rule `reference` of `before` is gone from `after`, not renamed nor moved.
pub fn rule_gone(after: &Model, pairs: &RulePairs, reference: &str) -> bool {
    find_rule(after, reference).is_none() && !pairs.old.contains(reference)
}

/// Whether the decision `reference` of `before` is gone from `after`, not moved.
pub fn decision_gone(after: &Model, pairs: &RulePairs, reference: &str) -> bool {
    find_decision(after, reference).is_none() && !pairs.decisions.old.contains(reference)
}

pub fn decision_mark(before: &Model, after: &Model, pairs: &RulePairs, reference: &str) -> (&'static str, Option<Value>) {
    if let Some(old) = pairs.decisions.of_new.get(reference) {
        return ("moved", Some(json!({ "ref": old })));
    }
    let b = find_decision(before, reference).map(|(_, d)| decision_meaning(d));
    let a = find_decision(after, reference).map(|(_, d)| decision_meaning(d));
    mark(b.as_ref(), a.as_ref())
}

pub fn component_mark(before: &Model, after: &Model, id: &str) -> (&'static str, Option<Value>) {
    let b = before.components.get(id).map(component_meaning);
    let a = after.components.get(id).map(component_meaning);
    let said = |m: &'_ Model| m.components.get(id).map(|c| c.description.clone());
    let (was_said, says) = (said(before), said(after));
    with_description(mark(b.as_ref(), a.as_ref()), was_said.as_ref().map(Option::as_deref), says.as_ref().map(Option::as_deref))
}

pub fn event_mark(before: &Model, after: &Model, c: &str, m: &str, e: &str) -> (&'static str, Option<Value>) {
    let get = |model: &Model| find_machine(model, c, m).filter(|mc| mc.transitions.iter().any(|t| t.event == e)).map(|mc| event_meaning(mc, e));
    mark(get(before).as_ref(), get(after).as_ref())
}

// ---------- the summary ----------

/// The top-level `against` object: the revision, how many items of each kind are new, changed,
/// removed or unchanged, and what the change re-opens in validation in the working tree.
pub fn summary(base: &Baseline, after: &Model, cx: Option<&Context>) -> Value {
    summarize(base, after, cx).0
}

/// The counts of rules, events and decisions, all at zero.
fn no_counts() -> Fields {
    let mut counts = Fields::new();
    counts.insert("rules".into(), json!({ "new": 0, "changed": 0, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 0 }));
    counts.insert("events".into(), json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 0 }));
    counts.insert("decisions".into(), json!({ "new": 0, "changed": 0, "moved": 0, "removed": 0, "unchanged": 0 }));
    counts
}

fn add_one(counts: &mut Fields, kind: &str, change: &str) {
    let e = &mut counts[kind];
    e[change] = json!(e[change].as_u64().unwrap_or(0) + 1);
}

/// `summary` and, by component, the counts that add up to its totals.
pub(crate) fn summarize(base: &Baseline, after: &Model, cx: Option<&Context>) -> (Value, BTreeMap<String, Value>) {
    let before = &base.model;
    let mut counts = no_counts();
    counts.insert("components".into(), json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 0 }));
    let union = |a: Vec<String>, b: Vec<String>| {
        let mut seen: std::collections::HashSet<String> = a.iter().cloned().collect();
        let mut v = a;
        v.extend(b.into_iter().filter(|x| seen.insert(x.clone())));
        v
    };
    let comps = union(after.components.keys().cloned().collect(), before.components.keys().cloned().collect());
    let mut by_component: BTreeMap<String, Fields> = BTreeMap::new();
    for c in &comps {
        add_one(&mut counts, "components", component_mark(before, after, c).0);
        by_component.insert(c.clone(), no_counts());
    }
    let mut count = |kind: &str, reference: &str, change: &str| {
        add_one(&mut counts, kind, change);
        add_one(by_component.entry(reference.split('/').next().unwrap_or_default().to_string()).or_insert_with(no_counts), kind, change);
    };
    let mut tests: BTreeSet<String> = BTreeSet::new();
    let mut judgements: BTreeSet<(String, &'static str)> = BTreeSet::new();
    // The components whose state changes: every test of them runs again, and so does the review of
    // each parent rule of a component that depends on one.
    let mut reopened: BTreeSet<String> = BTreeSet::new();
    let component_of = |r: &str| r.split('/').next().unwrap_or_default().to_string();
    // A parent's composition covers its own contract and its direct children's: a change to
    // either reopens it.
    let compose = |r: &str, judgements: &mut BTreeSet<(String, &'static str)>| {
        for model in [after, before] {
            if let Some((_, rule)) = find_rule(model, r) {
                if rule.has_children && find_rule(after, r).is_some() {
                    judgements.insert((r.to_string(), "composition"));
                }
                if let Some(parent) = rule.parent.as_ref().filter(|p| find_rule(after, p).is_some_and(|x| x.1.has_children)) {
                    judgements.insert((parent.clone(), "composition"));
                }
            }
        }
    };
    let pairs = rule_pairs(before, after);
    let decisions_changed: BTreeSet<String> =
        union(decision_refs(after), decision_refs(before)).into_iter().filter(|d| decision_mark(before, after, &pairs, d).0 != "unchanged").collect();
    let settings = |model: &Model, name: &str| model.declared.get(name).map(|d| (d.path.clone(), crate::rules::props_json(&d.settings)));
    for (new, (old, how)) in &pairs.of_new {
        if *how == "moved" {
            reopened.extend([component_of(new), component_of(old)]);
        }
    }
    for r in union(rule_refs(after), rule_refs(before)).into_iter().filter(|r| !pairs.old.contains(r)) {
        let (change, _) = rule_mark(before, after, &pairs, &r);
        count("rules", &r, change);
        if cx.is_some() && change != "unchanged" {
            compose(&r, &mut judgements);
            if let Some((old, _)) = pairs.of_new.get(&r) {
                compose(old, &mut judgements);
            }
        }
        // The decisions a rule rests on are part of its meaning.
        let rests_on_changed = find_rule(after, &r).is_some_and(|(_, ar)| ar.rests_on.iter().any(|l| decisions_changed.contains(&l.path)));
        if matches!(change, "new" | "changed" | "removed") || rests_on_changed {
            reopened.insert(component_of(&r));
        }
    }
    for (c, m, e) in {
        let mut v = event_refs(after);
        let mut seen: std::collections::HashSet<(String, String, String)> = v.iter().cloned().collect();
        v.extend(event_refs(before).into_iter().filter(|x| seen.insert(x.clone())));
        v
    } {
        let (change, _) = event_mark(before, after, &c, &m, &e);
        count("events", &c, change);
        if change != "unchanged" {
            reopened.insert(c);
        }
    }
    for d in union(decision_refs(after), decision_refs(before)).into_iter().filter(|d| !pairs.decisions.old.contains(d)) {
        count("decisions", &d, decision_mark(before, after, &pairs, &d).0);
    }
    let mut asked: Vec<Value> = vec![];
    if let Some(cx) = cx {
        let judged_before = crate::methods::asked_judgments(before);
        for ((reference, method, on), (by, rests_on)) in crate::methods::asked_judgments(after) {
            if judged_before.get(&(reference.clone(), method.clone(), on.clone())).is_some_and(|(_, was)| *was == rests_on) {
                continue;
            }
            let mut entry = json!({ "ref": reference, "kind": "judgment", "method": method, "by": by });
            if let Some(on) = on {
                entry["on"] = json!(on);
            }
            asked.push(entry);
        }
        let runs = |r: &String| cx.method_links.get(r).into_iter().flatten().filter(move |(method, _)| after.runners.contains_key(*method));
        for c in after.components.values() {
            let units = crate::verify::units_of(c);
            if units.iter().flat_map(runs).any(|(method, _)| settings(before, method) != settings(after, method)) {
                reopened.insert(c.id.clone());
            }
            if reopened.contains(&c.id) || before.global != after.global {
                tests.extend(units.iter().flat_map(runs).flat_map(|(_, locations)| locations).map(|l| l.rsplit_once(':').expect("file:line").0.to_owned()));
            }
        }
        let depends = |c: &Component| c.depends.iter().map(|d| d.component.clone()).collect::<BTreeSet<_>>();
        for c in after.components.values() {
            let other = before.components.get(&c.id).is_some_and(|b| depends(b) != depends(c));
            if other || depends(c).iter().any(|d| reopened.contains(d)) {
                judgements.extend(c.rules.iter().filter(|r| r.has_children).map(|r| (format!("{}/{}", c.id, r.id), "composition")));
            }
        }
    }
    let mut reopened_judgements: Vec<Value> = judgements.iter().map(|(r, k)| json!({ "ref": r, "kind": k })).chain(asked).collect();
    reopened_judgements.sort_by_cached_key(|j| ["ref", "kind", "method", "on"].map(|k| j[k].as_str().unwrap_or_default().to_string()));
    let summary = json!({
        "rev": base.rev,
        "counts": counts,
        "reopens": { "tests": tests, "judgements": reopened_judgements },
    });
    (summary, by_component.into_iter().map(|(id, counts)| (id, Value::Object(counts))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_of_objects_is_split_by_size() {
        let out = b"abc blob 5\nhe\nlo\ndef blob 0\n\nghi blob 2\nok\n";
        assert_eq!(split_batch(out).unwrap(), [b"he\nlo".to_vec(), vec![], b"ok".to_vec()]);
    }

    const PROJECT: &str = "[runner.unit]\n";

    fn models(files: &[(&str, &str)]) -> Model {
        let sources: Vec<(String, String)> = files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
        let (m, diags) = crate::analyze(&sources);
        assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
        m
    }

    /// The component `x` from one feature.
    fn model(src: &str) -> Model {
        models(&[("probata.toml", PROJECT), ("x.feature", src)])
    }

    const BASE: &str = "@unit\nFeature: X\n\n  Scenario: Top\n    When a buyer pays\n    Then Buyers are protected.\n\n  Scenario: Pay\n    When the buyer pays\n    Then hold the payment\n\n  Scenario: Gone\n    When w\n    Then old\n";

    #[test]
    fn hundreds_of_renamed_rules_are_paired_once() {
        let feature = |parent: &str| {
            (0..40).fold("@unit\nFeature: X\n".to_owned(), |text, rule| {
                (0..30).fold(format!("{text}\n  Rule: {parent} {rule}\n    When: w\n    Then: t\n"), |text, n| {
                    format!("{text}\n    Scenario: Case {rule} {n}\n      Given a case\n      When it runs\n      Then it holds\n")
                })
            })
        };
        let (before, after) = (model(&feature("Answers")), model(&feature("Replies")));
        let view = crate::view::views_against(&after, None, Some(&Baseline { rev: "HEAD".into(), model: before, errors: 0 }), None);
        let counts = &view["against"]["counts"]["rules"];
        assert_eq!((&counts["renamed"], &counts["new"], &counts["removed"]), (&json!(1240), &json!(0), &json!(0)), "{counts}");
    }

    #[test]
    fn the_baseline_reads_only_the_spec_files_of_a_revision() {
        let root = crate::verify::tests::repo("sources-at", &[
            ("specs/probata.toml", PROJECT),
            ("specs/x.feature", BASE),
            ("specs/adr/keep.md", "---\ntitle: Keep it\n---\nBecause.\n"),
            ("specs/notes/adr/other.md", "no front matter\n"),
            ("specs/Cargo.toml", "[package]\nname = \"x\"\n"),
            ("specs/other.toml", "depends = []\n"),
        ]);
        crate::verify::tests::stage(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "specs"]);
        let (sources, unread) = sources_at("HEAD", &[root.join("specs")]).unwrap();
        assert!(unread.is_empty(), "{unread:?}");
        let names: Vec<String> = sources.iter().map(|(n, _)| Path::new(n).strip_prefix(&root).unwrap().display().to_string()).collect();
        assert_eq!(names, ["specs/adr/keep.md", "specs/probata.toml", "specs/x.feature"]);
        let base = Baseline::from_sources("HEAD", &sources);
        assert!(base.model.components.contains_key("x"));
        assert_eq!(Baseline::from_read("HEAD", &sources, &unread).errors, 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn marks_compare_by_meaning_and_keep_what_was() {
        let base = model(BASE);
        let moved = model("@unit\nFeature: X\n\n  # a comment\n  Scenario: Gone\n    When w\n    Then old\n\n  Scenario:   Pay\n    When   the buyer pays\n    Then hold the payment\n\n  Scenario: Top\n    When a buyer pays\n    Then Buyers are protected.\n");
        for r in ["x/top", "x/pay", "x/gone"] {
            assert_eq!(rule_mark(&base, &moved, &rule_pairs(&base, &moved), r), ("unchanged", None), "{r}");
        }
        let head = model(&BASE.replace("Then hold the payment", "Then hold the payment until the buyer confirms").replace("Scenario: Gone\n    When w\n    Then old", "Scenario: New one\n    When w\n    Then new"));
        assert_eq!(rule_mark(&base, &head, &rule_pairs(&base, &head), "x/top").0, "unchanged");
        assert_eq!(rule_mark(&base, &head, &rule_pairs(&base, &head), "x/gone").0, "removed");
        assert_eq!(rule_mark(&base, &head, &rule_pairs(&base, &head), "x/new-one").0, "new");
        let (change, was) = rule_mark(&base, &head, &rule_pairs(&base, &head), "x/pay");
        assert_eq!(change, "changed");
        assert_eq!(was.unwrap(), json!({ "properties": { "when": "the buyer pays", "then": "hold the payment" } }));
    }

    // spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/compare-rules-and-decisions
    #[test]
    fn what_runs_the_tests_is_no_change_of_a_rule_or_an_event() {
        let files = [("x.feature", "Feature: X\n\n  Scenario: Pay\n    When the buyer pays\n    Then hold the payment\n"), ("x.toml", "[machine.Order]\nstates = [\"open*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"open\", to = \"paid\" }]\n")];
        let sources: Vec<(String, String)> = files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
        let base = Baseline::from_read("HEAD", &sources, &[]);
        let head = models(&[files[0], files[1], ("probata.toml", PROJECT)]);
        assert_eq!(head.components["x"].machines[0].runner.as_deref(), Some("unit"));
        assert_eq!(event_mark(&base.model, &head, "x", "Order", "pay").0, "unchanged");
        assert_eq!(rule_mark(&base.model, &head, &rule_pairs(&base.model, &head), "x/pay").0, "unchanged");
    }

    const NESTED: &str = "@unit\nFeature: X\n\n  Scenario: Pay\n    When the buyer pays\n    Then hold the payment\n\n  Rule: Parent\n    Scenario: Leaf\n      When input\n      Then output\n";

    // spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/tell-a-move-and-a-rename-from-a-change
    #[test]
    fn a_new_title_is_a_rename_and_a_new_place_is_a_move() {
        let base = model(NESTED);
        let renamed = model(&NESTED.replace("Rule: Parent", "Rule: Ancestor").replace("Scenario: Pay", "Scenario: Pay later"));
        assert_eq!(rule_mark(&base, &renamed, &rule_pairs(&base, &renamed), "x/pay-later"), ("renamed", Some(json!({ "ref": "x/pay", "title": "Pay" }))));
        assert_eq!(rule_mark(&base, &renamed, &rule_pairs(&base, &renamed), "x/ancestor").0, "renamed");
        assert_eq!(rule_mark(&base, &renamed, &rule_pairs(&base, &renamed), "x/ancestor/leaf"), ("renamed", Some(json!({ "ref": "x/parent/leaf", "parent": "x/parent" }))), "a parent's rename renames its child");
        assert!(!rule_gone(&renamed, &rule_pairs(&base, &renamed), "x/pay") && !rule_gone(&renamed, &rule_pairs(&base, &renamed), "x/parent/leaf"));
        let s = summary(&Baseline { rev: "HEAD".into(), model: model(NESTED), errors: 0 }, &renamed, None);
        assert_eq!(s["counts"]["rules"], json!({ "new": 0, "changed": 0, "moved": 0, "renamed": 3, "removed": 0, "unchanged": 0 }));

        let pay = "  Scenario: Pay\n    When the buyer pays\n    Then hold the payment\n\n";
        let moved = models(&[("probata.toml", PROJECT), ("x.feature", &NESTED.replace(pay, "")), ("y.feature", &format!("@unit\nFeature: Y\n\n{pay}"))]);
        assert_eq!(rule_mark(&base, &moved, &rule_pairs(&base, &moved), "y/pay"), ("moved", Some(json!({ "ref": "x/pay" }))));
        assert!(!rule_gone(&moved, &rule_pairs(&base, &moved), "x/pay"));

        let changed = model(&NESTED.replace("Scenario: Pay", "Scenario: Pay later").replace("hold the payment", "hold it"));
        assert_eq!(rule_mark(&base, &changed, &rule_pairs(&base, &changed), "x/pay-later").0, "new", "a new title and a new meaning is another rule");
        assert!(rule_gone(&changed, &rule_pairs(&base, &changed), "x/pay"));
    }

    const KEEP: &str = "---\ntitle: Keep it\n---\nBecause a.\n";
    const LATER: &str = "---\ntitle: Keep it longer\nsupersedes: keep\n---\nBecause b.\n";
    const CALM: &str = "  Scenario: Calm\n    When c\n    Then d\n";

    /// A component `x` with the rules `x_rules` and the component `y` with `y_rules`, and `adrs` as
    /// (component, id, text).
    fn two(x_rules: &str, y_rules: &str, adrs: &[(&str, &str, &str)]) -> Model {
        let mut files = vec![
            ("specs/probata.toml".to_owned(), PROJECT.to_owned()),
            ("specs/x/x.feature".to_owned(), format!("@unit\nFeature: X\n\n{CALM}\n{x_rules}")),
            ("specs/y/y.feature".to_owned(), format!("@unit\nFeature: Y\n\n{CALM}\n{y_rules}")),
            ("specs/y/y.toml".to_owned(), "depends = [\"x\"]\n".to_owned()),
        ];
        files.extend(adrs.iter().map(|(c, id, text)| (format!("specs/{c}/adr/{id}.md"), text.to_string())));
        models(&files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect::<Vec<_>>())
    }

    fn pay(decision: &str) -> String {
        format!("  @decision:{decision}\n  Scenario: Pay\n    When the buyer pays\n    Then hold the payment\n")
    }

    // spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/tell-a-moved-decision-from-a-new-one
    #[test]
    fn a_decision_in_another_component_is_a_move_and_so_are_the_rules_that_move_with_it() {
        let before = two(&pay("keep"), "", &[("x", "keep", KEEP)]);
        let after = two("", &pay("keep"), &[("y", "keep", KEEP)]);
        let pairs = rule_pairs(&before, &after);
        assert_eq!(decision_mark(&before, &after, &pairs, "y/keep"), ("moved", Some(json!({ "ref": "x/keep" }))));
        assert_eq!(rule_mark(&before, &after, &pairs, "y/pay"), ("moved", Some(json!({ "ref": "x/pay" }))));
        assert!(!decision_gone(&after, &pairs, "x/keep") && !rule_gone(&after, &pairs, "x/pay"));
        let base = Baseline { rev: "HEAD".into(), model: before, errors: 0 };
        let view = crate::view::views_against(&after, None, Some(&base), None);
        let graph = crate::graph::graph(&after, None, Some(&base)).unwrap();
        for output in [&view, &graph] {
            let counts = &output["against"]["counts"];
            assert_eq!(counts["decisions"], json!({ "new": 0, "changed": 0, "moved": 1, "removed": 0, "unchanged": 0 }));
            assert_eq!(counts["rules"], json!({ "new": 0, "changed": 0, "moved": 1, "renamed": 0, "removed": 0, "unchanged": 2 }));
        }
        let listed = |items: &Value| items.as_array().unwrap().iter().filter(|d| d["id"] == "keep").map(|d| (d["ref"].clone(), d["change"].clone())).collect::<Vec<_>>();
        assert_eq!(listed(&view["views"]), [(json!("y/keep"), json!("moved"))], "the old one does not come back as removed");
        assert_eq!(listed(&graph["decisions"]), [(json!("y/keep"), json!("moved"))]);
    }

    // spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/tell-a-moved-decision-from-a-new-one
    #[test]
    fn a_rule_that_moves_away_from_its_decision_or_names_it_by_its_component_still_moved() {
        let before = two(&pay("keep"), "", &[("x", "keep", KEEP)]);
        let stays = two("", &pay("x/keep"), &[("x", "keep", KEEP)]);
        let pairs = rule_pairs(&before, &stays);
        assert_eq!(decision_mark(&before, &stays, &pairs, "x/keep").0, "unchanged");
        assert_eq!(rule_mark(&before, &stays, &pairs, "y/pay").0, "moved");
        let back = rule_pairs(&stays, &before);
        assert_eq!(rule_mark(&stays, &before, &back, "x/pay").0, "moved");
        let convention = |scenario: &str| format!("  Scenario: No clock\n    Applies to: {scenario}\n    When a test runs\n    Then it reads no clock\n");
        let (here, there) = (two(&convention("keep"), "", &[("x", "keep", KEEP)]), two("", &convention("x/keep"), &[("x", "keep", KEEP)]));
        assert_eq!(rule_mark(&here, &there, &rule_pairs(&here, &there), "y/no-clock").0, "moved");
        // The rule keeps its place and names the decision where it is now: its citation changed.
        let cited = two("", &pay("keep"), &[("y", "keep", KEEP)]);
        let pairs = rule_pairs(&stays, &cited);
        assert_eq!(decision_mark(&stays, &cited, &pairs, "y/keep").0, "moved");
        let (change, was) = rule_mark(&stays, &cited, &pairs, "y/pay");
        assert_eq!((change, &was.unwrap()["rests_on"]), ("changed", &json!(["x/keep"])));
    }

    // spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/tell-a-moved-decision-from-a-new-one
    #[test]
    fn a_decision_whose_content_changes_or_that_is_copied_is_not_a_move() {
        let before = two(&pay("keep"), "", &[("x", "keep", KEEP)]);
        let rewritten = two("", &pay("keep"), &[("y", "keep", "---\ntitle: Keep it\n---\nBecause z.\n")]);
        let pairs = rule_pairs(&before, &rewritten);
        assert_eq!(decision_mark(&before, &rewritten, &pairs, "y/keep").0, "new");
        assert_eq!(rule_mark(&before, &rewritten, &pairs, "y/pay").0, "new", "it rests on another decision");
        assert!(decision_gone(&rewritten, &pairs, "x/keep") && rule_gone(&rewritten, &pairs, "x/pay"));
        let copied = two(&pay("keep"), "", &[("x", "keep", KEEP), ("y", "keep", KEEP)]);
        assert_eq!(decision_mark(&before, &copied, &rule_pairs(&before, &copied), "y/keep").0, "new");
    }

    // spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/tell-a-moved-decision-from-a-new-one
    #[test]
    fn a_decision_and_the_one_it_replaces_move_together() {
        let rest = pay("later");
        let before = two(&rest, "", &[("x", "keep", KEEP), ("x", "later", LATER)]);
        let after = two("", &rest, &[("y", "keep", KEEP), ("y", "later", LATER)]);
        let pairs = rule_pairs(&before, &after);
        for (new, old) in [("y/keep", "x/keep"), ("y/later", "x/later")] {
            assert_eq!(decision_mark(&before, &after, &pairs, new), ("moved", Some(json!({ "ref": old }))));
        }
        assert_eq!(rule_mark(&before, &after, &pairs, "y/pay").0, "moved");
        let superseded = two("", &rest, &[("y", "keep", KEEP), ("y", "later", LATER)]);
        let alone = two(&pay("keep"), "", &[("x", "keep", KEEP)]);
        assert_eq!(decision_mark(&alone, &superseded, &rule_pairs(&alone, &superseded), "y/keep").0, "new", "it is now superseded");
    }

    // spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/tell-a-moved-decision-from-a-new-one
    #[test]
    fn a_move_reopens_the_composition_of_the_parent_it_left_and_of_the_one_it_joined() {
        let parent = |name: &str, scenarios: &str| format!("  Rule: {name}\n    Scenario: Leaf\n      When l\n      Then m\n\n{scenarios}");
        let nested = |decision: &str| pay(decision).lines().map(|l| format!("  {l}\n")).collect::<String>();
        let before = two(&parent("Old", &nested("keep")), &parent("New", ""), &[("x", "keep", KEEP)]);
        let after = two(&parent("Old", ""), &parent("New", &nested("keep")), &[("y", "keep", KEEP)]);
        assert_eq!(rule_mark(&before, &after, &rule_pairs(&before, &after), "y/new/pay").0, "moved");
        let root = crate::verify::tests::repo("summary-moved-decision", &[("specs/probata.toml", PROJECT)]);
        let cx = crate::verify::context(&after, &root).unwrap();
        let judgements = summary(&Baseline { rev: "HEAD".into(), model: before, errors: 0 }, &after, Some(&cx))["reopens"]["judgements"].clone();
        assert_eq!(judgements, json!([{ "ref": "x/old", "kind": "composition" }, { "ref": "y/new", "kind": "composition" }]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_summary_counts_and_says_what_reopens() {
        let base = Baseline { rev: "HEAD".into(), model: model(BASE), errors: 0 };
        let head = model(&BASE.replace("Then hold the payment", "Then hold it").replace("\n  Scenario: Gone\n    When w\n    Then old\n", ""));
        let s = summary(&base, &head, None);
        assert_eq!(s["rev"], json!("HEAD"));
        assert_eq!(s["counts"]["rules"], json!({ "new": 0, "changed": 1, "moved": 0, "renamed": 0, "removed": 1, "unchanged": 1 }));
        assert_eq!(s["counts"]["components"], json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 1 }));
        assert_eq!(s["reopens"], json!({ "tests": [], "judgements": [] }));
    }

    // spec: discovery/inherit-implementation-inputs
    #[test]
    fn a_changed_child_or_parent_reopens_the_composition_and_nothing_else_is_judged_again() {
        let root = crate::verify::tests::repo("summary-composition", &[("specs/probata.toml", PROJECT), ("specs/x.feature", NESTED)]);
        let base = Baseline { rev: "HEAD".into(), model: model(NESTED), errors: 0 };
        let reopened = |text: &str| {
            let head = model(text);
            let cx = crate::verify::context(&head, &root).unwrap();
            summary(&base, &head, Some(&cx))["reopens"]["judgements"].clone()
        };
        assert_eq!(reopened(&NESTED.replace("Then output", "Then other")), json!([{ "ref": "x/parent", "kind": "composition" }]));
        assert_eq!(reopened(&NESTED.replace("Then hold the payment", "Then hold it")), json!([]), "a rule with no parent and no children");
        assert_eq!(reopened(NESTED), json!([]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn decisions_and_components_are_marked() {
        let feature = "@unit\n@decision:keep\nFeature: X\n\n  Scenario: R\n    When w\n    Then r\n";
        let adr = "---\ntitle: Keep it\n---\nBecause b.\n";
        let files = |adr: &'static str| [("specs/probata.toml", PROJECT), ("specs/x.feature", feature), ("specs/adr/keep.md", adr)];
        let (before, after) = (models(&files("---\ntitle: Keep it\n---\nBecause a.\n")), models(&files(adr)));
        assert_eq!(decision_mark(&before, &after, &rule_pairs(&before, &after), "x/keep"), ("changed", Some(json!({ "body": "\nBecause a.\n" }))));
        let two = models(&[("specs/probata.toml", PROJECT), ("specs/x.feature", feature), ("specs/adr/keep.md", adr), ("specs/y/y.feature", "@unit\nFeature: Y\n\n  Scenario: R\n    When w\n    Then r\n")]);
        assert_eq!(component_mark(&after, &two, "y").0, "new");
        assert_eq!(component_mark(&two, &after, "y").0, "removed");
        assert_eq!(component_mark(&after, &two, "x").0, "unchanged");
    }
}
