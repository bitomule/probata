// implements: runtime
//! What the last validation of a clone listed, so the next one looks only at the components
//! something changed in.
//!
//! A snapshot is a file in the git folder every worktree shares, never pushed. It holds what each file that
//! counts was, what each component rests on and the items it left, and it is believed only for what
//! is shown to be as it was:
//!
//! - git says which tracked files changed since, and the files are listed again to find new ones.
//!   Those, the ones git does not track or cannot compare, and the ones that were so when it was
//!   written, are read again;
//! - the ledger is compared file by file, and the results of this clone tell the components
//!   written since (`ledger::local`);
//! - a component is evaluated again, by the same code as in a whole validation, when a file that
//!   marks it, or that it names, changed, when its results did, or when a component it depends on is.
//!
//! Anything else (a change to a spec, an ignore file or how a method runs, a convention, another
//! repository git tracks inside, a file that is not whole) leaves no answer here and the whole project is validated.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::coverage::path_matches;
use crate::ledger::{self, local::Position};
use crate::methods::runs::{self, Runs, Tests};
use crate::model::{Component, Model};
use crate::survey::{self, Noted, Repo};
use crate::verify::{self, Context, Item};
use crate::{Workspace, folder, parallel, timing};

/// Raised when what a snapshot holds, or how its items are computed, changes.
const FORMAT: u32 = 3;
/// How many worktrees of a clone keep a snapshot of the same project.
const KEEP: usize = 4;
/// The files that can be read again before validating the whole project is as good.
const MANY: usize = 1000;
/// The components or files that can be looked at again each time before a new snapshot pays.
const CHEAP: usize = 32;

#[derive(Serialize, Deserialize)]
struct Head {
    /// `Repo::index_id` when the files were listed.
    index: String,
    position: Position,
    ledger: BTreeMap<String, String>,
    /// `methods::shared_state`.
    shared: String,
    /// The spec files: the name they were read by and their path from the root.
    specs: Vec<(String, String)>,
    /// Which of `specs` belong to no component.
    project: Vec<usize>,
    exempt: Vec<String>,
    /// The files git does not say when they change.
    loose: BTreeSet<String>,
    /// The files git tracks that an ignore file keeps from counting.
    uncounted: HashSet<String>,
    parts: usize,
}

/// A component.
#[derive(Serialize, Deserialize)]
struct Part {
    id: String,
    /// Which of the head's `specs` declare it.
    specs: Vec<usize>,
    depends: Vec<String>,
    /// The components whose specs say what its fingerprints rest on, itself included.
    needs: Vec<String>,
    /// `methods::named_files`.
    names: Vec<String>,
    /// The files that mark it, with those marks.
    marks: Vec<(String, Vec<Noted>)>,
    /// The files of its tests, by runner.
    tests: Tests,
    /// Its items whatever the runs gave (`verify::waiting_where`).
    items: Vec<Left>,
}

/// An item of the list.
#[derive(Serialize, Deserialize)]
struct Left {
    #[serde(rename = "m")]
    method: Option<String>,
    #[serde(rename = "k")]
    kind: String,
    #[serde(rename = "u")]
    subject: String,
    #[serde(rename = "s")]
    state: String,
    #[serde(rename = "r")]
    read: Vec<String>,
    #[serde(rename = "c")]
    changed: Vec<String>,
    #[serde(rename = "o")]
    on: Option<String>,
}

const KINDS: [&str; 5] = ["untested", "unrun", "test", "manual", "judgment"];
const STATES: [&str; 5] = ["missing", "stale", "unmet", "advice", runs::WAITING];

impl Left {
    fn of(i: &Item) -> Left {
        Left {
            method: i.method.clone(),
            kind: i.kind.into(),
            subject: i.subject.clone(),
            state: i.state.into(),
            read: i.read.clone(),
            changed: i.changed.clone(),
            on: i.on.clone(),
        }
    }

    fn item(self) -> Option<Item> {
        Some(Item {
            method: self.method,
            kind: KINDS.into_iter().find(|k| *k == self.kind)?,
            subject: self.subject,
            state: STATES.into_iter().find(|s| *s == self.state)?,
            read: self.read,
            changed: self.changed,
            on: self.on,
        })
    }
}

/// A file that counts, as it was found. Its id and hash are empty when it was not read whole.
struct Row {
    path: String,
    id: String,
    size: u64,
    hash: String,
}

fn or_dash(text: &str) -> &str {
    if text.is_empty() { "-" } else { text }
}

fn undashed(text: &str) -> String {
    if text == "-" { String::new() } else { text.into() }
}

impl Row {
    fn line(&self) -> String {
        format!("{} {} {} {}\n", or_dash(&self.id), self.size, or_dash(&self.hash), self.path)
    }

    fn parse(line: &str) -> Option<Row> {
        let [id, size, hash, path] = line.splitn(4, ' ').collect::<Vec<_>>()[..] else { return None };
        Some(Row { path: path.into(), id: undashed(id), size: size.parse().ok()?, hash: undashed(hash) })
    }
}

struct Snapshot {
    head: Head,
    /// In order of id, as a validation lists them.
    parts: Vec<Part>,
    /// In order of path.
    rows: Arc<Vec<Row>>,
}

fn component_of(reference: &str) -> &str {
    reference.split('/').next().unwrap_or_default()
}

/// The path of `name` from the root, both as given.
pub(crate) fn below(root: &Path, name: &Path) -> Option<String> {
    let name = crate::lexical(name);
    let parts: Option<Vec<&str>> = name.strip_prefix(crate::lexical(root)).ok()?.components().map(|c| c.as_os_str().to_str()).collect();
    parts.map(|p| p.join("/"))
}

pub(crate) fn is_ignore_file(path: &str) -> bool {
    matches!(path.rsplit('/').next(), Some(".gitignore" | folder::IGNORE_FILE))
}

/// The components whose specs the fingerprints of `c` rest on: the ones it depends on, those of the
/// decisions the rules of any of them rest on, and those of the decisions that replace these.
fn needs(model: &Model, c: &Component) -> Vec<String> {
    let mut all: BTreeSet<&str> = std::iter::once(c.id.as_str()).chain(c.depends.iter().map(|d| d.component.as_str())).collect();
    for step in 0..2 {
        let found: Vec<&str> = all.iter().filter_map(|id| model.components.get(*id)).flat_map(|c| {
            let rested = c.rules.iter().flat_map(|r| &r.rests_on);
            let replaced = c.decisions.iter().flat_map(|d| d.supersedes.iter().chain(&d.superseded_by));
            let links: Vec<_> = if step == 0 { rested.collect() } else { replaced.collect() };
            links.into_iter().map(|l| component_of(&l.path))
        }).collect();
        all.extend(found);
    }
    all.into_iter().filter(|id| model.components.contains_key(*id)).map(str::to_string).collect()
}

impl Snapshot {
    /// The snapshot of a whole validation, when one can be believed later.
    fn of(ws: &Workspace, cx: &Context, position: Position, items: &[Item]) -> Option<Snapshot> {
        let survey = cx.survey.as_ref()?;
        let tree = survey.tree.as_ref()?;
        let model = cx.model;
        if ws.files.is_empty()
            || ws.errors().next().is_some()
            || tree.tracked.iter().any(|t| t.repository.is_some())
            || survey.files.iter().any(|f| f.contains(['\n', '\r']))
            || model.components.values().any(|c| c.rules.iter().any(|r| r.applies_to.is_some()))
        {
            return None;
        }
        let specs = ws.files.iter().map(|f| Some((f.display().to_string(), below(&cx.root, f)?))).collect::<Option<Vec<_>>>()?;
        if specs.iter().any(|(_, path)| !cx.counts(path)) {
            return None;
        }
        let mut loose: BTreeSet<String> = survey.files.iter().zip(&survey.reads).filter(|(_, r)| !r.clean).map(|(f, _)| f.clone()).collect();
        loose.extend(tree.tracked.iter().filter(|t| !tree.is_clean(&t.path)).map(|t| t.path.clone()));
        let absent: BTreeSet<String> = tree.tracked.iter().map(|t| &t.path).filter(|f| tree.is_clean(f)).filter(|f| !cx.counts(f)).cloned().collect();
        // A file made since the list, or a link whose target can appear, is not kept out by a rule.
        let counted = timing::of("tracked files that do not count", || folder::counted(&cx.root, &absent)).ok()?;
        let (uncounted, seen_again): (HashSet<String>, HashSet<String>) = absent.into_iter().partition(|f| !counted.contains(f) && survey::size(&cx.root, f).is_some());
        loose.extend(seen_again);
        if loose.len() > MANY {
            return None;
        }

        let place: HashMap<&str, usize> = specs.iter().enumerate().map(|(i, (name, _))| (name.as_str(), i)).collect();
        let places = |names: &[String]| names.iter().map(|n| place.get(n.as_str()).copied()).collect::<Option<Vec<_>>>();
        let mut parts = BTreeMap::new();
        for (id, c) in &model.components {
            parts.insert(id.as_str(), Part {
                id: id.clone(),
                specs: places(&c.files)?,
                depends: c.depends.iter().map(|d| d.component.clone()).collect(),
                needs: needs(model, c),
                names: crate::methods::named_files(model, c).into_iter().collect(),
                marks: vec![],
                tests: runs::tests_of(cx, |c| c == id),
                items: vec![],
            });
        }
        let exempt: Vec<String> = model.components.values().flat_map(|c| &c.exempt).map(|e| e.path.clone()).collect();
        for (file, noted) in survey.marks().filter(|(file, _)| !exempt.iter().any(|e| path_matches(e, file))) {
            let Some(part) = parts.get_mut(component_of(&noted.reference)) else { continue };
            match part.marks.last_mut().filter(|(last, _)| last == file) {
                Some((_, marks)) => marks.push(noted.clone()),
                None => part.marks.push((file.into(), vec![noted.clone()])),
            }
        }
        for item in items {
            parts.get_mut(component_of(&item.subject))?.items.push(Left::of(item));
        }
        let rows = survey.files.iter().zip(&survey.reads).map(|(path, r)| Row {
            path: path.clone(),
            id: r.id.clone(),
            size: r.facts.size,
            hash: r.facts.hash.clone().unwrap_or_default(),
        }).collect();
        let head = Head {
            index: tree.index.clone(),
            position,
            ledger: cx.ledger().ok()?.digests().ok()?,
            shared: crate::methods::shared_state(cx).ok()?,
            project: places(&model.project_files)?,
            specs,
            exempt,
            loose,
            uncounted,
            parts: parts.len(),
        };
        // The model is of the specs as they were before the files were listed.
        timing::of("specs read again", || ws.ensure_current()).ok()?;
        Some(Snapshot { head, parts: parts.into_values().collect(), rows: Arc::new(rows) })
    }

    fn write(&self, file: &Path) -> Option<()> {
        let parts = parallel::map(&self.parts, |p| serde_json::to_string(p).ok()).into_iter().collect::<Option<Vec<_>>>()?;
        let mut body = serde_json::to_string(&self.head).ok()? + "\n";
        for part in parts {
            body.push_str(&part);
            body.push('\n');
        }
        self.rows.iter().for_each(|r| body.push_str(&r.line()));
        if !file.exists() {
            ledger::local::prune(file.parent()?, KEEP);
        }
        ledger::write_file_text(file, &(title(&body) + &body)).ok()
    }

    fn load(file: &Path) -> Option<Snapshot> {
        let text = std::fs::read_to_string(file).ok()?;
        let body = &text[text.find('\n')? + 1..];
        if !text.starts_with(&title(body)) {
            return None;
        }
        let mut lines = body.lines();
        let head: Head = serde_json::from_str(lines.next()?).ok()?;
        let rest: Vec<&str> = lines.collect();
        let (parts, rows) = rest.split_at_checked(head.parts)?;
        let parts = parallel::map(parts, |l| serde_json::from_str(l).ok()).into_iter().collect::<Option<Vec<Part>>>()?;
        let rows = parallel::map(rows, |l| Row::parse(l)).into_iter().collect::<Option<Vec<_>>>()?;
        Some(Snapshot { head, parts, rows: Arc::new(rows) })
    }
}

/// The first line of a file whose other lines are `body`.
fn title(body: &str) -> String {
    let blocks: Vec<&[u8]> = body.as_bytes().chunks(1 << 20).collect();
    let digests: Vec<u8> = parallel::map(&blocks, |b| *blake3::hash(b).as_bytes()).concat();
    format!("probata-snapshot-{FORMAT} {}\n", blake3::hash(&digests).to_hex())
}

/// The folder of the snapshots of `specs` as read from `root`, one per worktree: the same project
/// read by other names lists its items by other names.
fn folder_of(repo: &Repo, root: &Path, specs: &[PathBuf]) -> PathBuf {
    let read_as: Vec<String> = std::iter::once(root).chain(specs.iter().map(PathBuf::as_path)).map(|p| p.display().to_string()).collect();
    let key = serde_json::json!([FORMAT, env!("CARGO_PKG_VERSION"), repo.prefix, read_as]).to_string();
    repo.cache.join("snapshots").join(&blake3::hash(key.as_bytes()).to_hex()[..16])
}

fn file_of(repo: &Repo, folder: &Path) -> PathBuf {
    folder.join(format!("{}.txt", &blake3::hash(repo.dir.as_os_str().as_encoded_bytes()).to_hex()[..16]))
}

/// The snapshot of this worktree, or else the newest of another one, and whether it is its own.
fn newest(repo: &Repo, folder: &Path) -> Option<(PathBuf, bool)> {
    let own = file_of(repo, folder);
    if own.exists() {
        return Some((own, true));
    }
    std::fs::read_dir(folder).ok()?.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "txt"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max().map(|(_, file)| (file, false))
}

/// Keeps what a whole validation listed. `position` is the place in the changes of this clone from
/// before it read any result. What cannot be kept costs time later, and nothing else.
pub(crate) fn save(ws: &Workspace, cx: &Context, position: Position, items: &[Item]) {
    let Some(tree) = cx.survey.as_ref().and_then(|s| s.tree.as_ref()) else { return };
    let file = file_of(&tree.repo, &folder_of(&tree.repo, &cx.root, &ws.spec_roots));
    if Snapshot::of(ws, cx, position, items).and_then(|s| s.write(&file)).is_none() {
        let _ = std::fs::remove_file(&file);
    }
    timing::mark("snapshot kept");
}

/// What git says of the work tree now.
struct Now {
    changed: HashSet<String>,
    /// The files that count, in byte order.
    files: Vec<String>,
    /// The tracked files, when the index is not the one of the snapshot.
    tracked: Option<Vec<survey::Tracked>>,
}

/// The files that may not be what they were; none when git cannot see all of them.
fn candidates(root: &Path, snapshot: &Snapshot, now: &Now) -> Option<BTreeSet<String>> {
    let Snapshot { head, rows, .. } = snapshot;
    let before = || rows.iter().map(|r| r.path.as_str());
    let counted = || now.files.iter().map(String::as_str);
    let mut out: BTreeSet<String> = head.loose.iter().chain(&now.changed).cloned().collect();
    out.extend(only_in(counted(), before()).chain(only_in(before(), counted())).map(str::to_string));
    let Some(tracked) = &now.tracked else { return Some(out) };
    if tracked.iter().any(|t| t.repository.is_some()) {
        return None;
    }
    let same = parallel::map(tracked, |t| match (row(rows, &t.path), &t.id) {
        (Some(r), Some(id)) => r.id == *id && survey::size(root, &t.path) == Some(r.size),
        (None, Some(_)) => head.uncounted.contains(&t.path),
        (_, None) => false,
    });
    out.extend(tracked.iter().zip(same).filter(|(_, same)| !same).map(|(t, _)| t.path.clone()));
    let known: HashSet<&str> = tracked.iter().map(|t| t.path.as_str()).collect();
    out.extend(rows.iter().filter(|r| !known.contains(r.path.as_str())).map(|r| r.path.clone()));
    Some(out)
}

/// The names of `one` that `other` does not have, both in order.
fn only_in<'a>(one: impl Iterator<Item = &'a str>, other: impl Iterator<Item = &'a str>) -> impl Iterator<Item = &'a str> {
    let mut other = other.peekable();
    one.filter(move |name| {
        while other.next_if(|o| o < name).is_some() {}
        other.peek() != Some(name)
    })
}

fn row<'a>(rows: &'a [Row], path: &str) -> Option<&'a Row> {
    rows.binary_search_by(|r| r.path.as_str().cmp(path)).ok().map(|i| &rows[i])
}

/// A file that is not what it was: how it is now, or nothing when it no longer counts.
type Delta = BTreeMap<String, Option<(Row, survey::Notes)>>;

fn delta(root: &Path, rows: &[Row], candidates: &BTreeSet<String>) -> Option<Delta> {
    let counted = folder::counted(root, candidates).ok()?;
    let names: Vec<&String> = candidates.iter().collect();
    let found = parallel::map(&names, |f| counted.contains(*f).then(|| survey::examine(root, f)));
    Some(names.into_iter().zip(found).filter(|(f, found)| match (row(rows, f), found) {
        (None, None) => false,
        (Some(before), Some((Some(id), _))) => before.id != *id,
        _ => true,
    }).map(|(f, found)| {
        let now = found.map(|(id, facts)| (Row { path: f.clone(), id: id.unwrap_or_default(), size: facts.size, hash: facts.hash.unwrap_or_default() }, facts.notes));
        (f.clone(), now)
    }).collect())
}

/// Moves the marks of the changed files to the components they name now, and returns the components
/// that lost or gained one, or that name a changed file. None when a mark names no component.
fn mark(parts: &mut [Part], exempt: &[String], delta: &Delta) -> Option<BTreeSet<String>> {
    let mut touched = BTreeSet::new();
    for part in parts.iter_mut() {
        let before = part.marks.len();
        part.marks.retain(|(file, _)| !delta.contains_key(file));
        if part.marks.len() != before || part.names.iter().any(|n| delta.keys().any(|f| path_matches(n, f))) {
            touched.insert(part.id.clone());
        }
    }
    for (file, now) in delta {
        let Some((_, notes)) = now else { continue };
        if exempt.iter().any(|e| path_matches(e, file)) {
            continue;
        }
        for noted in &notes.marks {
            let id = component_of(&noted.reference);
            let Ok(at) = parts.binary_search_by(|p| p.id.as_str().cmp(id)) else {
                if noted.implements() {
                    return None;
                }
                continue;
            };
            let marks = &mut parts[at].marks;
            match marks.last_mut().filter(|(last, _)| last == file) {
                Some((_, mine)) => mine.push(noted.clone()),
                None => marks.push((file.clone(), vec![noted.clone()])),
            }
            touched.insert(id.into());
        }
    }
    Some(touched)
}

/// The components a file of the ledger that changed says something of.
fn recorded(before: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> BTreeSet<String> {
    let changed: BTreeSet<&String> = before.keys().chain(now.keys()).filter(|k| before.get(*k) != now.get(*k)).collect();
    changed.into_iter().map(|k| component_of(k).to_string()).collect()
}

/// The items of `probata validate --list`, from the last validation of this clone and what changed
/// since, reading nothing else. None when that is not enough to be sure of them: validate the whole
/// project (`Workspace::validate`), which also gives the errors.
pub fn pending(root: &Path, specs: &[PathBuf]) -> Option<Vec<Item>> {
    timing::mark("start");
    let repo = Repo::open(root)?;
    let place = folder_of(&repo, root, specs);
    let (file, own) = newest(&repo, &place)?;
    let index = repo.index_id()?;
    let (snapshot, now, names, store, content) = std::thread::scope(|s| {
        let content = s.spawn(|| timing::of("the content of the project", || crate::content::of(root).ok()));
        let store = s.spawn(|| timing::of("read the ledger", || ledger::store::open(root).ok()));
        let names = s.spawn(|| timing::of("list the specs", || crate::spec_files(specs)));
        let changed = s.spawn(|| timing::of("git diff-files", || repo.changed()));
        let files = s.spawn(|| timing::of("list the files", || folder::files(root).ok()));
        let snapshot = Snapshot::load(&file)?;
        timing::mark("snapshot read");
        let tracked = if own && snapshot.head.index == index { None } else { Some(timing::of("git ls-files", || repo.tracked())?) };
        let now = Now { changed: changed.join().ok()??, files: files.join().ok()??, tracked };
        Some((snapshot, now, names.join().ok()?, store.join().ok()??, content.join().ok()??))
    })?;
    timing::mark("what git and the ledger say");
    if !names.iter().map(|n| n.display().to_string()).eq(snapshot.head.specs.iter().map(|(name, _)| name.clone())) {
        return None;
    }
    let candidates = candidates(root, &snapshot, &now)?;
    if candidates.len() > MANY {
        return None;
    }
    let Snapshot { mut head, mut parts, rows } = snapshot;
    let delta = delta(root, &rows, &candidates)?;
    let is_spec = |f: &String| head.specs.iter().any(|(_, path)| path == f) || crate::selects(specs, &root.join(f));
    if delta.keys().any(|f| is_ignore_file(f) || is_spec(f) || f.contains(['\n', '\r'])) {
        return None;
    }

    let local = store.local().ok()?;
    let position = local.position().ok()?;
    let mut touched = local.since(&head.position)?;
    let recorded_now = store.digests().ok()?;
    touched.extend(recorded(&head.ledger, &recorded_now));
    touched.extend(mark(&mut parts, &head.exempt, &delta)?);
    let reached: BTreeSet<String> = parts.iter().filter(|p| touched.contains(&p.id) || p.depends.iter().any(|d| touched.contains(d))).map(|p| p.id.clone()).collect();

    let changes = delta.len();
    let rows = if delta.is_empty() { rows } else { Arc::new(replaced(Arc::into_inner(rows)?, delta)) };
    let (left, runs) = evaluate(root, &head, &mut parts, &rows, &reached, store, content)?;
    timing::mark("components that changed");
    // What git said is of one index only if nobody wrote it meanwhile.
    if repo.index_id()? != index {
        return None;
    }
    for part in parts.iter_mut().filter(|p| reached.contains(&p.id)) {
        part.items.clear();
    }
    for item in &left {
        let at = parts.binary_search_by(|p| p.id.as_str().cmp(component_of(&item.subject))).ok()?;
        parts[at].items.push(Left::of(item));
    }
    if now.tracked.is_some() || reached.len() > CHEAP || changes > CHEAP {
        let ids: HashMap<&str, &str> = now.tracked.iter().flatten().filter(|t| !now.changed.contains(&t.path)).filter_map(|t| Some((t.path.as_str(), t.id.as_deref()?))).collect();
        head.loose = candidates.into_iter().filter(|f| ids.get(f.as_str()).is_none_or(|id| row(&rows, f).is_none_or(|r| r.id != **id))).collect();
        (head.index, head.position, head.ledger) = (index, position, recorded_now);
        let kept = Snapshot { head, parts, rows };
        let _ = kept.write(&file_of(&repo, &place));
        timing::mark("snapshot kept");
        parts = kept.parts;
    }
    Some(runs.listed(parts.into_iter().flat_map(|p| p.items).map(Left::item).collect::<Option<_>>()?))
}

/// `rows` with the changed files as they are now.
fn replaced(rows: Vec<Row>, delta: Delta) -> Vec<Row> {
    let mut out: Vec<Row> = rows.into_iter().filter(|r| !delta.contains_key(&r.path)).collect();
    out.extend(delta.into_values().flatten().map(|(row, _)| row));
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The items of the components `reached`, evaluated as a whole validation does on a model of only
/// what they rest on, and the runs of the project, whose tests in them are written in `parts`. None when how the project's methods run is not what it was.
fn evaluate(root: &Path, head: &Head, parts: &mut [Part], rows: &Arc<Vec<Row>>, reached: &BTreeSet<String>, store: Arc<ledger::store::Store>, content: String) -> Option<(Vec<Item>, Runs)> {
    let needed: BTreeSet<&str> = parts.iter().filter(|p| reached.contains(&p.id)).flat_map(|p| &p.needs).map(String::as_str).collect();
    let part = |id: &&str| parts.binary_search_by(|p| p.id.as_str().cmp(id)).ok().map(|at| &parts[at]);
    let of_needed: Vec<&Part> = needed.iter().map(part).collect::<Option<_>>()?;
    let places: BTreeSet<usize> = head.project.iter().chain(of_needed.iter().flat_map(|p| &p.specs)).copied().collect();
    let texts = places.into_iter().map(|at| {
        let name = &head.specs.get(at)?.0;
        Some((name.clone(), folder::spec_text(std::fs::read(name).ok()?).ok()?))
    }).collect::<Option<Vec<_>>>()?;
    let model = crate::part_of(&texts, root)?;
    if !needed.iter().all(|id| model.components.contains_key(*id)) {
        return None;
    }
    let files = rows.iter().map(|r| r.path.clone()).collect();
    let marks = of_needed.iter().flat_map(|p| &p.marks).flat_map(|(file, marks)| marks.iter().map(move |m| (file.as_str(), m)));
    let known = rows.clone();
    let known = move |f: &str| row(&known, f).map(|r| r.hash.clone()).filter(|hash| !hash.is_empty());
    let cx = Context::of_marks(&model, root, files, marks, Arc::new(known)).ok()?.with_ledger(store).with_content(content);
    cx.memoize_hashes();
    if crate::methods::shared_state(&cx).ok()? != head.shared {
        return None;
    }
    let items = verify::waiting_where(&cx, |id| reached.contains(id)).ok()?;
    let mut tests = Tests::new();
    for part in parts.iter_mut() {
        if reached.contains(&part.id) {
            part.tests = runs::tests_of(&cx, |c| c == part.id);
        }
        for (runner, files) in &part.tests {
            tests.entry(runner.clone()).or_default().extend(files.iter().cloned());
        }
    }
    Some((items, Runs::of(&cx, &tests).ok()?))
}
