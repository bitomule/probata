//! Where a project's files are read from: a commit, or a working folder. Both give what git
//! stores: a commit its blobs, a working folder what `git add` would make of each file, so line
//! endings and clean filters never make the two differ. Paths are relative to the project root and
//! `/`-separated.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// How many links a path may go through before it is taken for a loop.
const MAX_LINKS: usize = 40;

#[derive(Debug)]
pub enum Tree {
    /// The bytes on disk, for what is parsed and never fingerprinted.
    Folder(PathBuf),
    Git(Git),
}

/// The files of a commit, or of a working folder as git would store them.
#[derive(Debug)]
pub struct Git {
    root: PathBuf,
    /// The nearest folder of the root that exists on disk, where git runs: a bare repository has
    /// none of the project's folders.
    dir: PathBuf,
    /// The commit read; empty for a working folder.
    id: String,
    /// The root's place in the repository, empty at its top and in a bare repository.
    prefix: String,
    /// Every entry, from the top of the repository: path → mode and object.
    entries: BTreeMap<String, (String, String)>,
    objects: Mutex<Objects>,
    work: Option<Work>,
}

#[derive(Debug)]
struct Work {
    top: PathBuf,
    /// The versioned files under the root, a deleted one included.
    listed: Vec<String>,
    scratch: OnceLock<Result<Scratch, String>>,
    ignored_results: OnceLock<Result<HashSet<String>, String>>,
}

/// A copy of the index and a folder for new objects, so that cleaning files as `git add` does
/// writes nothing to the repository.
#[derive(Debug)]
struct Scratch {
    dir: PathBuf,
    env: Vec<(&'static str, OsString)>,
}

impl Scratch {
    fn new(at: &Path) -> Result<Scratch, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let paths = git(at, &[], &["rev-parse", "--path-format=absolute", "--git-path", "index", "--git-path", "objects"])?;
        let mut paths = paths.lines().map(PathBuf::from);
        let (Some(index), Some(objects)) = (paths.next(), paths.next()) else { return Err("git names no index".into()) };
        let dir = std::env::temp_dir().join(format!("probata-read-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
        std::fs::create_dir_all(dir.join("objects")).map_err(failed)?;
        let env = vec![
            ("GIT_INDEX_FILE", dir.join("index").into_os_string()),
            ("GIT_OBJECT_DIRECTORY", dir.join("objects").into_os_string()),
            ("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects.into_os_string()),
        ];
        let scratch = Scratch { dir: dir.clone(), env };
        if index.is_file() {
            // With its own time, so git still doubts the files written in the same instant.
            let written = std::fs::metadata(&index).and_then(|m| m.modified()).map_err(failed)?;
            std::fs::copy(&index, dir.join("index")).map_err(failed)?;
            std::fs::File::options().write(true).open(dir.join("index")).and_then(|f| f.set_modified(written)).map_err(failed)?;
        }
        Ok(scratch)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Options that keep reading from failing or writing where `git add` would.
const QUIET: [&str; 6] = ["-c", "core.safecrlf=false", "-c", "core.splitIndex=false", "-c", "core.hooksPath=/dev/null"];

/// One `git cat-file --batch`, asked for one object at a time.
#[derive(Debug)]
struct Objects {
    child: Child,
    ask: Option<ChildStdin>,
    answer: BufReader<ChildStdout>,
}

impl Objects {
    fn read(&mut self, object: &str) -> Result<Vec<u8>, String> {
        let ask = self.ask.as_mut().ok_or("git cat-file is closed")?;
        writeln!(ask, "{object}").and_then(|_| ask.flush()).map_err(|e| format!("git cat-file: {e}"))?;
        let mut header = String::new();
        self.answer.read_line(&mut header).map_err(|e| format!("git cat-file: {e}"))?;
        let size: usize = header.trim_end().rsplit(' ').next().and_then(|x| x.parse().ok())
            .ok_or_else(|| format!("git cat-file: `{}`", header.trim_end()))?;
        let mut body = vec![0; size + 1];
        self.answer.read_exact(&mut body).map_err(|e| format!("git cat-file: {e}"))?;
        body.pop();
        Ok(body)
    }
}

impl Drop for Objects {
    fn drop(&mut self) {
        self.ask = None;
        let _ = self.child.wait();
    }
}

fn command(at: &Path, env: &[(&'static str, OsString)], args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(at).args(QUIET).args(args).envs(env.iter().map(|(k, v)| (k, v)));
    command
}

fn git(at: &Path, env: &[(&'static str, OsString)], args: &[&str]) -> Result<String, String> {
    answer(command(at, env, args).output(), args)
}

/// Several questions that do not wait for each other.
fn together<const N: usize>(at: &Path, asked: [&[&str]; N]) -> [Result<String, String>; N] {
    let running = asked.map(|args| command(at, &[], args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn());
    let mut args = asked.into_iter();
    running.map(|child| answer(child.and_then(Child::wait_with_output), args.next().unwrap_or_default()))
}

fn answer(out: std::io::Result<std::process::Output>, args: &[&str]) -> Result<String, String> {
    let out = out.map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!("`git {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn cat_file(at: &Path, env: &[(&'static str, OsString)]) -> Result<Mutex<Objects>, String> {
    let mut child = Command::new("git").arg("-C").arg(at).args(["cat-file", "--batch"]).envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("cannot run git: {e}"))?;
    let (ask, answer) = (child.stdin.take(), BufReader::new(child.stdout.take().expect("piped")));
    Ok(Mutex::new(Objects { child, ask, answer }))
}

/// The entries of `ls-files -s` or `ls-tree -r`: mode, object and path.
fn entries(listing: &str) -> impl Iterator<Item = (String, (String, String), bool)> + '_ {
    listing.split('\0').filter_map(|line| {
        let (meta, path) = line.split_once('\t')?;
        let meta: Vec<&str> = meta.split(' ').collect();
        let (mode, object) = match meta.as_slice() {
            [mode, "blob" | "commit", object] => (mode, object),
            [mode, object, _] => (mode, object),
            _ => return None,
        };
        let conflict = meta[2] != "0" && meta[1] != "blob" && meta[1] != "commit";
        Some((path.to_string(), (mode.to_string(), object.to_string()), conflict))
    })
}

/// Where git runs for `root`, and the root's place in the repository. In a bare repository a
/// folder under it names the project's folder, whether or not it happens to exist (`hooks/`).
fn place(root: &Path) -> Result<(PathBuf, String), String> {
    let found = root.ancestors().find(|a| a.as_os_str().is_empty() || a.is_dir()).unwrap_or(Path::new(""));
    let missing = root.strip_prefix(found).unwrap_or(Path::new(""));
    let dir = if found.as_os_str().is_empty() { Path::new(".") } else { found };
    let outside = |_| format!("{} is not inside a git repository", root.display());
    let asked = git(dir, &[], &["rev-parse", "--is-inside-git-dir", "--absolute-git-dir", "--show-prefix"]).map_err(outside)?;
    let mut answers = asked.split('\n');
    let (inside, git_dir, shown) = (answers.next(), answers.next().unwrap_or_default(), answers.next().unwrap_or_default());
    let (dir, mut prefix) = if inside == Some("true") {
        let real = |p: &Path| p.canonicalize().map_err(|e| format!("{}: {e}", p.display()));
        let git_dir = real(Path::new(git_dir))?;
        let below = real(dir)?.strip_prefix(&git_dir).map(Path::to_path_buf).unwrap_or_default();
        (git_dir, below.components().map(|c| format!("{}/", c.as_os_str().to_string_lossy())).collect())
    } else {
        (dir.to_path_buf(), shown.to_string())
    };
    for part in missing.components().filter(|c| *c != Component::CurDir) {
        prefix.push_str(&format!("{}/", part.as_os_str().to_string_lossy()));
    }
    Ok((dir, prefix))
}

impl Git {
    pub fn commit(root: &Path, rev: &str) -> Result<Git, String> {
        let (dir, prefix) = place(root)?;
        let dir = dir.as_path();
        let id = git(dir, &[], &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{rev}^{{commit}}")])
            .map_err(|_| format!("`{rev}` is not a revision git knows"))?
            .trim().to_string();
        let entries: BTreeMap<String, (String, String)> = entries(&git(dir, &[], &["ls-tree", "-r", "-z", "--full-tree", &id])?)
            .map(|(path, entry, _)| (path, entry))
            .collect();
        if !prefix.is_empty() && !entries.keys().any(|p| p.starts_with(&prefix)) {
            return Err(format!("`{rev}` holds nothing under {}", root.display()));
        }
        Ok(Git { root: root.to_path_buf(), dir: dir.to_path_buf(), id, prefix, entries, objects: cat_file(dir, &[])?, work: None })
    }

    /// The working folder `root`: what `git add` of its versioned files would commit.
    pub fn working(root: &Path) -> Result<Git, String> {
        let index: &[&str] = &["ls-files", "-s", "-z", "--full-name", "--", ":/"];
        let [places, real, changed] = together(root, [&["rev-parse", "--show-toplevel", "--show-prefix"], index, &["diff-files", "--name-only", "-z"]]);
        let places = places.map_err(|_| format!("{} is not inside a git repository", root.display()))?;
        let mut places = places.split('\n');
        let (top, prefix) = (PathBuf::from(places.next().unwrap_or_default()), places.next().unwrap_or_default().to_string());
        let real = real?;
        let mut listed = vec![];
        for (path, _, conflict) in entries(&real) {
            let Some(below) = path.strip_prefix(&prefix) else { continue };
            if conflict {
                return Err(format!("unresolved git conflict in {below}"));
            }
            listed.push(below.to_string());
        }
        let work = Work { top: top.clone(), listed, scratch: OnceLock::new(), ignored_results: OnceLock::new() };
        // Files that differ from the index are cleaned by adding them to a copy of it.
        let (added, env) = if !changed?.is_empty() {
            let env = &work.scratch()?.env;
            git(&top, env, &["add", "-u", "--", ":/"])?;
            (git(root, env, index)?, env.clone())
        } else {
            (real, vec![])
        };
        let entries = entries(&added).map(|(path, entry, _)| (path, entry)).collect();
        let objects = cat_file(root, &env)?;
        Ok(Git { root: root.to_path_buf(), dir: root.to_path_buf(), id: String::new(), prefix, entries, objects, work: Some(work) })
    }

    /// Where git can run for this project.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    fn object(&self, object: &str) -> Result<Vec<u8>, String> {
        self.objects.lock().map_err(|_| "git cat-file: poisoned".to_string())?.read(object)
    }

    /// The versioned files under the root, sorted as git lists them.
    pub fn files(&self) -> Vec<String> {
        match &self.work {
            Some(work) => work.listed.clone(),
            None => self.entries.keys().filter_map(|p| p.strip_prefix(&self.prefix)).map(str::to_string).collect(),
        }
    }

    /// Whether a versioned file of the folder is gone, as `git add` would record it.
    fn deleted(&self, rel: &str) -> bool {
        self.work.is_some() && !self.entries.contains_key(&format!("{}{rel}", self.prefix))
    }

    /// The blob of each plain file under the root: a link's blob is not the content it reads.
    pub fn blobs(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.entries.iter().filter_map(|(p, (mode, object))| {
            Some((p.strip_prefix(&self.prefix)?, mode.starts_with("100").then_some(object.as_str())))
        })
    }

    /// The files that hold a `spec:` or `implements:` mark, when git can say.
    pub fn with_marks(&self) -> Option<HashSet<String>> {
        let env = match &self.work {
            Some(work) => work.scratch.get().and_then(|s| s.as_ref().ok()).map(|s| s.env.clone()).unwrap_or_default(),
            None => vec![],
        };
        // What git stores, never the working files: a filter may make them hold other marks.
        let of = if self.work.is_some() { "--cached" } else { &self.id };
        let out = Command::new("git").arg("-C").arg(&self.dir).envs(env.iter().map(|(k, v)| (k, v)))
            .args(["grep", "--full-name", "-l", "-z", "-F", "-e", "spec:", "-e", "implements:", of])
            .output().ok()?;
        let found = |o: &[u8]| String::from_utf8_lossy(o).split('\0')
            .filter_map(|s| if self.work.is_some() { Some(s) } else { s.split_once(':').map(|x| x.1) })
            .filter_map(|p| p.strip_prefix(&self.prefix).map(str::to_string)).collect();
        matches!(out.status.code(), Some(0 | 1)).then(|| found(&out.stdout))
    }

    /// The path from the top of the repository that `rel` names, following the links on its way as
    /// the file system would; `None` when it leaves the repository or loops.
    fn resolve(&self, rel: &str) -> Option<String> {
        let mut todo: Vec<String> = format!("{}{rel}", self.prefix).split('/').rev().map(str::to_string).collect();
        let mut at: Vec<String> = vec![];
        let mut links = 0;
        while let Some(part) = todo.pop() {
            match part.as_str() {
                "" | "." => continue,
                ".." => {
                    at.pop()?;
                    continue;
                }
                _ => at.push(part),
            }
            let Some((mode, object)) = self.entries.get(&at.join("/")) else { continue };
            if mode == "120000" {
                links += 1;
                let target = String::from_utf8(self.object(object).ok()?).ok()?;
                if links > MAX_LINKS || target.starts_with('/') {
                    return None;
                }
                at.pop();
                todo.extend(target.split('/').rev().map(str::to_string));
            }
        }
        Some(at.join("/"))
    }

    fn entry(&self, rel: &str) -> Option<&(String, String)> {
        self.entries.get(&self.resolve(rel)?)
    }

    /// The bytes git would store for the file `rel`: only what the index or the commit holds,
    /// but for the results just recorded. A submodule is the commit it points at.
    pub(crate) fn read(&self, rel: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(path) = self.resolve(rel) else { return Ok(None) };
        match self.entries.get(&path) {
            Some((mode, object)) if mode == "160000" => Ok(Some(format!("Subproject commit {object}\n").into_bytes())),
            Some((_, object)) => self.object(object).map(Some),
            None => match &self.work {
                Some(work) if path.starts_with(&format!("{}.probata/ledger/", self.prefix)) => work.new_result(&path),
                _ => Ok(None),
            },
        }
    }

    /// Those of `files`, in this working folder's repository, that git does not track.
    pub(crate) fn untracked<'a>(&self, files: &'a [PathBuf]) -> Vec<&'a PathBuf> {
        let Some(top) = self.work.as_ref().and_then(|w| w.top.canonicalize().ok()) else { return vec![] };
        files.iter().filter(|f| {
            let path = from(&top, f);
            path.is_some_and(|p| !self.entries.contains_key(&p))
        }).collect()
    }

    /// The files of the folder `rel`, named under it; `None` when it is not a folder.
    pub fn folder(&self, rel: &str) -> Option<Vec<String>> {
        let at = self.resolve(rel)?;
        let below = if at.is_empty() { at } else { format!("{at}/") };
        let name = |p: &str| if rel.is_empty() { p.to_string() } else { format!("{rel}/{p}") };
        let files: Vec<String> = self.entries.range(below.clone()..)
            .map_while(|(p, _)| p.strip_prefix(&below))
            .map(name)
            .collect();
        (!files.is_empty()).then_some(files)
    }
}

impl Work {
    fn scratch(&self) -> Result<&Scratch, String> {
        self.scratch.get_or_init(|| Scratch::new(&self.top)).as_ref().map_err(Clone::clone)
    }

    /// A result recorded and not added yet, by its path from the top: parsed, never
    /// fingerprinted. One git ignores would never be committed, so it is not there.
    fn new_result(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let ignored = self.ignored_results.get_or_init(|| {
            let listed = git(&self.top, &[], &["ls-files", "-o", "-i", "--exclude-standard", "-z"])?;
            Ok(listed.split('\0').filter(|p| p.contains(".probata/ledger/")).map(str::to_string).collect())
        });
        if ignored.as_ref().map_err(Clone::clone)?.contains(path) {
            return Ok(None);
        }
        let file = self.top.join(path);
        match std::fs::read(&file) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }
}

impl Tree {
    /// The bytes of a file, `None` when there is none.
    pub fn deleted(&self, rel: &str) -> bool {
        matches!(self, Tree::Git(git) if git.deleted(rel))
    }

    pub fn read(&self, rel: &str) -> Result<Option<Vec<u8>>, String> {
        match self {
            Tree::Folder(root) => match std::fs::read(root.join(rel)) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("{}: {e}", root.join(rel).display())),
            },
            Tree::Git(g) => g.read(rel),
        }
    }

    /// `read` of a path already joined to the root.
    pub fn read_at_path(&self, path: &Path) -> Result<Option<Vec<u8>>, String> {
        let root = match self {
            Tree::Folder(root) => root,
            Tree::Git(g) => &g.root,
        };
        let rel = path.strip_prefix(root).map_err(|_| format!("{} is outside {}", path.display(), root.display()))?;
        let parts: Vec<_> = rel.components().filter(|c| *c != Component::CurDir).map(|c| c.as_os_str().to_string_lossy()).collect();
        self.read(&parts.join("/"))
    }

    /// Whether a working folder has on disk a file that git does not hold.
    pub(crate) fn unadded(&self, rel: &str) -> bool {
        let Tree::Git(git) = self else { return false };
        git.work.is_some() && git.entry(rel).is_none() && git.root.join(rel).is_file()
    }

    pub fn is_file(&self, rel: &str) -> bool {
        match self {
            Tree::Folder(root) => root.join(rel).is_file(),
            Tree::Git(g) => g.entry(rel).is_some_and(|(mode, _)| mode != "160000"),
        }
    }
}

/// `file`'s path from `top`, its folder's links followed; `None` outside it.
fn from(top: &Path, file: &Path) -> Option<String> {
    let real = folder_of(file).canonicalize().ok()?.join(file.file_name()?);
    Some(real.strip_prefix(top).ok()?.to_str()?.to_string())
}

fn folder_of(file: &Path) -> &Path {
    file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// `files` without those git ignores, which no commit of theirs holds.
pub(crate) fn not_ignored(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    let Some(first) = files.first() else { return files };
    let at = folder_of(first).to_path_buf();
    let real: Vec<Option<String>> = files.iter().map(|f| {
        Some(folder_of(f).canonicalize().ok()?.join(f.file_name()?).to_str()?.to_string())
    }).collect();
    let asked: String = real.iter().flatten().map(|p| format!("{p}\0")).collect();
    let ignored = command(&at, &[], &["check-ignore", "-z", "--stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .and_then(|mut child| {
            let mut ask = child.stdin.take().expect("piped");
            let writing = std::thread::spawn(move || ask.write_all(asked.as_bytes()));
            let out = child.wait_with_output();
            let _ = writing.join();
            out
        });
    // Outside a repository git cannot say, and every file is read.
    let Ok(out) = ignored else { return files };
    if out.status.code() != Some(0) {
        return files;
    }
    let ignored: HashSet<&str> = std::str::from_utf8(&out.stdout).unwrap_or_default().split('\0').collect();
    let mut real = real.into_iter();
    files.retain(|_| !real.next().flatten().is_some_and(|p| ignored.contains(p.as_str())));
    files
}

/// Reads spec files on disk as git would store them, those of one repository; the bytes on disk
/// of a file git does not track (verification refuses it) and outside a repository.
pub fn stored(files: &[PathBuf]) -> impl Fn(&Path) -> std::io::Result<Vec<u8>> + use<> {
    let repository = files.first().and_then(|f| {
        let top = git(folder_of(f), &[], &["rev-parse", "--show-toplevel"]).ok()?;
        let git = Git::working(Path::new(top.trim_end_matches('\n'))).ok()?;
        Some((git.root.canonicalize().ok()?, git))
    });
    move |file| {
        let inside = repository.as_ref().and_then(|(top, git)| Some((git, from(top, file)?)));
        match inside {
            Some((git, rel)) if git.entries.contains_key(&rel) => git.read(&rel).map_err(std::io::Error::other)?.ok_or_else(|| std::io::ErrorKind::NotFound.into()),
            _ => std::fs::read(file),
        }
    }
}
