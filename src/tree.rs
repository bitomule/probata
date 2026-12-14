//! Where a project's files are read from: its folder on disk, or a commit read from git's objects,
//! which needs no working tree. Paths are relative to the project root and `/`-separated.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

/// How many links a path may go through before it is taken for a loop.
const MAX_LINKS: usize = 40;

#[derive(Debug)]
pub enum Tree {
    Folder(PathBuf),
    Commit(Commit),
}

#[derive(Debug)]
pub struct Commit {
    root: PathBuf,
    /// The nearest folder of the root that exists on disk, where git runs: a bare repository has
    /// none of the project's folders.
    dir: PathBuf,
    id: String,
    /// The root's place in the repository, empty at its top and in a bare repository.
    prefix: String,
    /// Every entry of the commit, from the top of the repository: path → mode and object.
    entries: BTreeMap<String, (String, String)>,
    objects: Mutex<Objects>,
}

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

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(root).args(args).output().map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!("`git {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Where git runs for `root`, and the root's place in the repository. In a bare repository a
/// folder under it names the project's folder, whether or not it happens to exist (`hooks/`).
fn place(root: &Path) -> Result<(PathBuf, String), String> {
    let found = root.ancestors().find(|a| a.as_os_str().is_empty() || a.is_dir()).unwrap_or(Path::new(""));
    let missing = root.strip_prefix(found).unwrap_or(Path::new(""));
    let dir = if found.as_os_str().is_empty() { Path::new(".") } else { found };
    let outside = |_| format!("{} is not inside a git repository", root.display());
    let asked = git(dir, &["rev-parse", "--is-inside-git-dir", "--absolute-git-dir", "--show-prefix"]).map_err(outside)?;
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

impl Commit {
    pub fn open(root: &Path, rev: &str) -> Result<Commit, String> {
        let (dir, prefix) = place(root)?;
        let dir = dir.as_path();
        let id = git(dir, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{rev}^{{commit}}")])
            .map_err(|_| format!("`{rev}` is not a revision git knows"))?
            .trim().to_string();
        let entries: BTreeMap<String, (String, String)> = git(dir, &["ls-tree", "-r", "-z", "--full-tree", &id])?
            .split('\0')
            .filter_map(|line| {
                let (meta, path) = line.split_once('\t')?;
                let mut meta = meta.split(' ');
                let (mode, _, object) = (meta.next()?, meta.next()?, meta.next()?);
                Some((path.to_string(), (mode.to_string(), object.to_string())))
            })
            .collect();
        if !prefix.is_empty() && !entries.keys().any(|p| p.starts_with(&prefix)) {
            return Err(format!("`{rev}` holds nothing under {}", root.display()));
        }
        let mut child = Command::new("git").arg("-C").arg(dir).args(["cat-file", "--batch"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|e| format!("cannot run git: {e}"))?;
        let (ask, answer) = (child.stdin.take(), BufReader::new(child.stdout.take().expect("piped")));
        Ok(Commit { root: root.to_path_buf(), dir: dir.to_path_buf(), id, prefix, entries, objects: Mutex::new(Objects { child, ask, answer }) })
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
        self.entries.keys().filter_map(|p| p.strip_prefix(&self.prefix)).map(str::to_string).collect()
    }

    /// The blob of each plain file under the root: a link's blob is not the content it reads.
    pub fn blobs(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.entries.iter().filter_map(|(p, (mode, object))| {
            Some((p.strip_prefix(&self.prefix)?, mode.starts_with("100").then_some(object.as_str())))
        })
    }

    /// The files that hold a `spec:` or `implements:` mark, when git can say.
    pub fn with_marks(&self) -> Option<HashSet<String>> {
        let out = Command::new("git").arg("-C").arg(&self.dir)
            .args(["grep", "--full-name", "-l", "-z", "-F", "-e", "spec:", "-e", "implements:", &self.id])
            .output().ok()?;
        let found = |o: &[u8]| String::from_utf8_lossy(o).split('\0').filter_map(|s| s.split_once(':')?.1.strip_prefix(&self.prefix).map(str::to_string)).collect();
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

impl Tree {
    /// The bytes of a file, `None` when there is none.
    pub fn read(&self, rel: &str) -> Result<Option<Vec<u8>>, String> {
        match self {
            Tree::Folder(root) => match std::fs::read(root.join(rel)) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("{}: {e}", root.join(rel).display())),
            },
            Tree::Commit(c) => match c.entry(rel) {
                // A submodule is a folder on disk: nothing to read.
                Some((mode, _)) if mode == "160000" => Err(format!("{rel}: is a submodule")),
                Some((_, object)) => c.object(object).map(Some),
                None => Ok(None),
            },
        }
    }

    /// `read` of a path already joined to the root.
    pub fn read_at_path(&self, path: &Path) -> Result<Option<Vec<u8>>, String> {
        let root = match self {
            Tree::Folder(root) => root,
            Tree::Commit(c) => &c.root,
        };
        let rel = path.strip_prefix(root).map_err(|_| format!("{} is outside {}", path.display(), root.display()))?;
        let parts: Vec<_> = rel.components().filter(|c| *c != Component::CurDir).map(|c| c.as_os_str().to_string_lossy()).collect();
        self.read(&parts.join("/"))
    }

    pub fn is_file(&self, rel: &str) -> bool {
        match self {
            Tree::Folder(root) => root.join(rel).is_file(),
            Tree::Commit(c) => c.entry(rel).is_some_and(|(mode, _)| mode != "160000"),
        }
    }
}
