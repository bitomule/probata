// implements: ledger
//! Where the ledger lives, behind one interface: read a file, write or remove one, move every file
//! below a prefix, and save and share what was written.
//!
//! - In a git work tree it lives in the ref `refs/probata/ledger`, a history of commits whose tree
//!   holds the files (`_components-2/<xx>.txt`, `<component>/composition/<rule>.json`…), below
//!   the root's path in the work tree. It never touches the index, HEAD or a branch, so it
//!   never shows in a pull request. Reading joins the local ref with the copy of the remote's,
//!   `refs/probata/remotes/<remote>/ledger`, without the network. Writing commits with plumbing and
//!   a compare-and-swap of the ref; sharing fetches the remote's, joins file by file against their
//!   common base (`join_from` where both sides changed one), and pushes fast-forward, again when
//!   someone pushed in between, never forced, after a short wait that grows with each try.
//!   A read-only clone (`--no-share`, `PROBATA_NO_SHARE=1`, a CI whose token can only read) fetches
//!   and commits to its local ref, but never pushes.
//!   A line of a component that the join leaves with too many states loses its oldest, never the one
//!   of the default branch; when that one cannot be told, nothing is pushed.
//! - Anywhere else it is the folder `.probata/ledger/` of the root.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// The ref that holds the ledger of a git project.
pub const REF: &str = "refs/probata/ledger";
/// The folder that holds the ledger of a project outside git, below its root.
pub const FOLDER: &str = ".probata/ledger";
/// How many times sharing fetches, joins and pushes again when someone else pushed in between.
pub const RETRIES: usize = 8;
/// The wait before the first retry; each retry waits a random time up to twice the previous
/// ceiling, at most `MAX_WAIT_MS`, so clones that collided spread out instead of colliding again.
pub const FIRST_WAIT_MS: u64 = 50;
pub const MAX_WAIT_MS: u64 = 1000;

/// How long to wait before retry `attempt` (from 0): a random share of a ceiling that doubles.
fn backoff(attempt: usize) -> std::time::Duration {
    use std::hash::{BuildHasher, Hasher};
    let ceiling = (FIRST_WAIT_MS << attempt.min(16)).min(MAX_WAIT_MS);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.write_u32(std::process::id());
    // Half the ceiling at least, so a retry never comes at once.
    std::time::Duration::from_millis(ceiling / 2 + h.finish() % (ceiling / 2 + 1))
}

static OFFLINE: AtomicBool = AtomicBool::new(false);
static NO_SHARE: AtomicBool = AtomicBool::new(false);

/// Whether an environment switch is on: set, not empty and not `0`.
fn switch(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// Keeps every write in this clone: no fetch, no push. `PROBATA_OFFLINE=1` does the same.
pub fn set_offline(on: bool) {
    OFFLINE.store(on, Ordering::SeqCst);
}

pub fn offline() -> bool {
    OFFLINE.load(Ordering::SeqCst) || switch(std::env::var("PROBATA_OFFLINE").ok().as_deref())
}

/// Reads the remote's ledger but never pushes to it: what a write records stays in the local ref.
/// `PROBATA_NO_SHARE=1` does the same.
pub fn set_no_share(on: bool) {
    NO_SHARE.store(on, Ordering::SeqCst);
}

pub fn no_share() -> bool {
    NO_SHARE.load(Ordering::SeqCst) || switch(std::env::var("PROBATA_NO_SHARE").ok().as_deref())
}

/// What a ledger store does. Keys are paths below the ledger, `/`-separated.
pub trait Backend: Send {
    fn read(&mut self, key: &str) -> Result<Option<String>, String>;
    /// Writes a file, or removes it with `None`.
    fn write(&mut self, key: &str, text: Option<&str>) -> Result<(), String>;
    /// Every file, in order.
    fn keys(&mut self) -> Result<Vec<String>, String>;
    /// Where a key is, as a person reads it.
    fn shown(&self, key: &str) -> String;
    /// Moves the file `from`, or every file below the folder `from`, to `to`; returns each move.
    fn move_prefix(&mut self, from: &str, to: &str) -> Result<Vec<(String, String)>, String> {
        let keys: Vec<String> = self.keys()?.into_iter().filter(|k| under(k, from)).collect();
        let mut moved = vec![];
        for k in keys {
            let target = format!("{to}{}", &k[from.len()..]);
            let text = self.read(&k)?.unwrap_or_default();
            self.write(&target, Some(&text))?;
            self.write(&k, None)?;
            moved.push((k, target));
        }
        Ok(moved)
    }
    /// Makes what was written durable: a commit of the ref. A folder already is.
    fn save(&mut self) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    /// Reads the remote's ledger into the view, when it has not been read in this process.
    fn fetch(&mut self) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    /// Shares what this clone saved with the remote's ledger.
    fn share(&mut self) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    /// What has not been shared yet, or has not been read from the remote.
    fn sharing(&mut self) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    /// The files of the remote's ledger as this clone last read it, `None` without a remote.
    fn remote(&mut self) -> Result<Option<Remote>, String> {
        Ok(None)
    }
    /// The folder of what this clone knows and never shares.
    fn local(&self) -> PathBuf;
    /// Reads again what another process may have written since.
    fn refresh(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// The paths the specs of the project are read from; `specs/`, or else the root, until told.
    fn read_specs(&mut self, _specs: &[PathBuf]) {}
    /// The state on the default branch of each of `components` that is there; none outside git. An
    /// error when it cannot be told.
    fn on_main(&mut self, _components: &BTreeSet<String>) -> Result<BTreeMap<String, String>, String> {
        Ok(BTreeMap::new())
    }
}

/// Whether `key` is the file `prefix` or below the folder `prefix`.
fn under(key: &str, prefix: &str) -> bool {
    key == prefix || key.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/'))
}

/// The ledger of one root.
pub struct Store {
    backend: Mutex<Box<dyn Backend>>,
    /// The files of lines as they were last parsed: every test of every component asks for one.
    parsed: Mutex<HashMap<String, Arc<super::lines::Lines>>>,
}

impl Store {
    fn with<T>(&self, f: impl FnOnce(&mut dyn Backend) -> Result<T, String>) -> Result<T, String> {
        let mut b = self.backend.lock().map_err(|_| "the ledger store is poisoned".to_string())?;
        f(b.as_mut())
    }

    /// `with` for what may change a file. A reader parses under the lock this takes afterwards, so
    /// what it kept of the text before is forgotten.
    fn changing<T>(&self, f: impl FnOnce(&mut dyn Backend) -> Result<T, String>) -> Result<T, String> {
        let done = self.with(f);
        self.parsed.lock().unwrap_or_else(|e| e.into_inner()).clear();
        done
    }

    /// The lines of the file `key`, none when there is no such file.
    pub(crate) fn lines(&self, key: &str) -> Result<Arc<super::lines::Lines>, String> {
        let mut parsed = self.parsed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lines) = parsed.get(key) {
            return Ok(lines.clone());
        }
        let lines = match self.read(key)? {
            Some(text) => super::lines::parse_joined(&text).map_err(|e| format!("invalid ledger: {}: {e}", self.shown(key)))?,
            None => Default::default(),
        };
        Ok(parsed.entry(key.into()).or_insert(Arc::new(lines)).clone())
    }

    /// Every file with a digest of its text.
    pub(crate) fn digests(&self) -> Result<BTreeMap<String, String>, String> {
        self.with(|b| {
            b.keys()?.into_iter().map(|key| {
                let text = b.read(&key)?.unwrap_or_default();
                let digest = blake3::hash(text.as_bytes()).to_hex()[..32].to_string();
                Ok((key, digest))
            }).collect()
        })
    }

    pub fn read(&self, key: &str) -> Result<Option<String>, String> {
        self.with(|b| b.read(key))
    }
    pub fn write(&self, key: &str, text: &str) -> Result<(), String> {
        self.changing(|b| b.write(key, Some(text)))
    }
    pub fn remove(&self, key: &str) -> Result<(), String> {
        self.changing(|b| b.write(key, None))
    }
    pub fn keys(&self) -> Result<Vec<String>, String> {
        self.with(|b| b.keys())
    }
    /// Whether the file `key`, or any file below the folder `key`, exists.
    pub fn exists(&self, key: &str) -> Result<bool, String> {
        Ok(self.keys()?.iter().any(|k| under(k, key)))
    }
    pub fn shown(&self, key: &str) -> String {
        self.with(|b| Ok(b.shown(key))).unwrap_or_else(|_| key.to_string())
    }
    pub fn move_prefix(&self, from: &str, to: &str) -> Result<Vec<(String, String)>, String> {
        self.changing(|b| b.move_prefix(from, to))
    }
    pub fn save(&self) -> Result<Vec<String>, String> {
        self.changing(|b| b.save())
    }
    pub fn fetch(&self) -> Result<Vec<String>, String> {
        self.changing(|b| b.fetch())
    }
    /// Saves and shares: what a command that wrote does before it ends.
    pub fn finish(&self) -> Result<Vec<String>, String> {
        self.changing(|b| {
            let mut notes = b.save()?;
            notes.extend(b.share()?);
            Ok(notes)
        })
    }
    pub fn sharing(&self) -> Result<Vec<String>, String> {
        self.with(|b| b.sharing())
    }
    /// Reads again what another process saved since; what is written here and not saved stays.
    pub fn refresh(&self) -> Result<(), String> {
        self.changing(|b| b.refresh())
    }
    pub fn remote(&self) -> Result<Option<Remote>, String> {
        self.with(|b| b.remote())
    }
    /// Says where the specs of the project are read from.
    pub fn read_specs(&self, specs: &[PathBuf]) {
        let _ = self.with(|b| {
            b.read_specs(specs);
            Ok(())
        });
    }
    pub(crate) fn on_main(&self, components: &BTreeSet<String>) -> Result<BTreeMap<String, String>, String> {
        self.with(|b| b.on_main(components))
    }
    pub(crate) fn local(&self) -> Result<super::local::Local, String> {
        self.with(|b| Ok(super::local::Local { dir: b.local() }))
    }
}

fn stores() -> &'static Mutex<HashMap<PathBuf, Arc<Store>>> {
    static STORES: OnceLock<Mutex<HashMap<PathBuf, Arc<Store>>>> = OnceLock::new();
    STORES.get_or_init(Default::default)
}

/// The ledger of `root`: its git ref in a git work tree, else its folder. One per root in a
/// process, so every reader sees what was written before. Each call asks git whether another process
/// moved the refs, so what reads many entries keeps the store it opened: `verify::Context::ledger`.
pub fn open(root: &Path) -> Result<Arc<Store>, String> {
    let at = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut all = stores().lock().map_err(|_| "the ledger stores are poisoned".to_string())?;
    if let Some(s) = all.get(&at) {
        let s = s.clone();
        drop(all);
        s.refresh()?;
        return Ok(s);
    }
    let backend: Box<dyn Backend> = match GitRef::open(&at)? {
        Some(g) => Box::new(g),
        None => Box::new(Folder { root: root.to_path_buf() }),
    };
    let s = Arc::new(Store { backend: Mutex::new(backend), parsed: Default::default() });
    all.insert(at, s.clone());
    Ok(s)
}

/// Forgets the ledger of `root`: the next `open` reads it again. For a program that goes on after
/// it is done with a project.
pub fn close(root: &Path) {
    let at = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    stores().lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
}

/// The ledger as files below `.probata/ledger/` of the root.
pub struct Folder {
    pub root: PathBuf,
}

impl Folder {
    fn dir(&self) -> PathBuf {
        self.root.join(FOLDER)
    }
}

/// Every ledger file below `dir`, relative and `/`-separated, in order.
fn walk(dir: &Path) -> Result<Vec<String>, String> {
    fn go(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
        let entries = match std::fs::read_dir(dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{}: {e}", dir.display())),
            Ok(entries) => entries,
        };
        for e in entries {
            let path = e.map_err(|e| e.to_string())?.path();
            if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                go(base, &path, out)?;
            } else if path.extension().is_some_and(|x| x == "json" || x == "txt") {
                let rel = path.strip_prefix(base).unwrap();
                out.push(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
            }
        }
        Ok(())
    }
    let mut out = vec![];
    go(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

impl Backend for Folder {
    fn read(&mut self, key: &str) -> Result<Option<String>, String> {
        let path = self.dir().join(key);
        match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
            Ok(s) => Ok(Some(s)),
        }
    }

    fn write(&mut self, key: &str, text: Option<&str>) -> Result<(), String> {
        let path = self.dir().join(key);
        let Some(text) = text else {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", path.display())),
                _ => {}
            }
            // Empty folders left behind go too, up to the ledger's.
            let mut dir = path.parent();
            while let Some(d) = dir.filter(|d| *d != self.dir()) {
                if std::fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
            return Ok(());
        };
        super::write_file_text(&path, text)
    }

    fn keys(&mut self) -> Result<Vec<String>, String> {
        walk(&self.dir())
    }

    fn shown(&self, key: &str) -> String {
        format!("{FOLDER}/{key}")
    }

    fn local(&self) -> PathBuf {
        self.root.join(".probata/runs/local")
    }

    fn move_prefix(&mut self, from: &str, to: &str) -> Result<Vec<(String, String)>, String> {
        let (src, dst) = (self.dir().join(from), self.dir().join(to));
        if !src.exists() {
            return Ok(vec![]);
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::rename(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        Ok(vec![(from.to_string(), to.to_string())])
    }
}

/// One file of the ref's tree.
#[derive(Clone, Debug, PartialEq)]
enum Entry {
    /// As git has it: the id of its blob, read when the text is asked for.
    Stored(String),
    /// Written here and not saved yet.
    Written(String),
}

impl Entry {
    fn written(&self) -> Option<&str> {
        match self {
            Entry::Written(text) => Some(text),
            Entry::Stored(_) => None,
        }
    }
}

/// The files of the ledger as this process sees them, and the commits they come from.
#[derive(Default)]
struct View {
    files: BTreeMap<String, Entry>,
    /// The commits a save makes its commit on: the local ref, the remote's, or both when they
    /// were joined.
    parents: Vec<String>,
    /// The files a join could not join, said when the join is shared.
    unjoined: Vec<String>,
}

/// git, run in the root.
#[derive(Clone)]
struct Git {
    dir: PathBuf,
    git_dir: PathBuf,
    /// The git folder every worktree shares.
    common_dir: PathBuf,
}

static SCRATCH: AtomicUsize = AtomicUsize::new(0);

impl Git {
    fn command(&self) -> Command {
        let mut c = Command::new("git");
        // Messages in English: what a failure says decides what to do next.
        c.arg("-C").arg(&self.dir).env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C").stdin(Stdio::null());
        c
    }

    /// Runs git and returns what it printed, or what it said on failure.
    fn run(&self, args: &[&str], input: Option<&[u8]>, env: &[(&str, &Path)]) -> Result<Vec<u8>, String> {
        let mut c = self.command();
        c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (k, v) in env {
            c.env(k, v);
        }
        if input.is_some() {
            c.stdin(Stdio::piped());
        }
        let mut child = c.spawn().map_err(|e| format!("cannot run git: {e}"))?;
        let writer = input.map(|bytes| {
            let mut stdin = child.stdin.take().unwrap();
            let bytes = bytes.to_vec();
            std::thread::spawn(move || stdin.write_all(&bytes))
        });
        let out = child.wait_with_output().map_err(|e| format!("cannot run git: {e}"))?;
        if let Some(w) = writer {
            let _ = w.join();
        }
        if out.status.success() {
            Ok(out.stdout)
        } else {
            let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if said.is_empty() { format!("git {} failed", args.first().unwrap_or(&"")) } else { said })
        }
    }

    fn text(&self, args: &[&str]) -> Result<String, String> {
        self.run(args, None, &[]).map(|o| String::from_utf8_lossy(&o).trim().to_string())
    }

    /// Every ref below `refs/probata/` with its commit.
    fn refs(&self) -> Result<BTreeMap<String, String>, String> {
        Ok(self.text(&["for-each-ref", "--format=%(refname) %(objectname)", "refs/probata/"])?
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(r, o)| (r.to_string(), o.to_string()))
            .collect())
    }

    /// The blobs of a commit's tree, by path.
    fn tree(&self, commit: &str) -> Result<BTreeMap<String, String>, String> {
        let out = self.run(&["ls-tree", "-r", "-z", "--full-tree", commit], None, &[])?;
        let mut files = BTreeMap::new();
        for record in out.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let record = String::from_utf8_lossy(record);
            let Some((meta, path)) = record.split_once('\t') else { continue };
            let parts: Vec<&str> = meta.split(' ').collect();
            if parts.get(1) == Some(&"blob") {
                files.insert(path.to_string(), parts[2].to_string());
            }
        }
        Ok(files)
    }

    /// The text of each blob, with one `git cat-file --batch`.
    fn cat(&self, oids: &BTreeSet<String>) -> Result<HashMap<String, String>, String> {
        if oids.is_empty() {
            return Ok(HashMap::new());
        }
        let input: String = oids.iter().map(|o| format!("{o}\n")).collect();
        let out = self.run(&["cat-file", "--batch"], Some(input.as_bytes()), &[])?;
        let mut texts = HashMap::new();
        let mut at = 0;
        while at < out.len() {
            let end = out[at..].iter().position(|b| *b == b'\n').map(|p| at + p).ok_or("git cat-file: truncated output")?;
            let header = String::from_utf8_lossy(&out[at..end]).to_string();
            at = end + 1;
            let parts: Vec<&str> = header.split(' ').collect();
            let [oid, _, size] = parts.as_slice() else { return Err(format!("git cat-file: {header}")) };
            let size: usize = size.parse().map_err(|_| format!("git cat-file: {header}"))?;
            texts.insert(oid.to_string(), String::from_utf8_lossy(&out[at..at + size]).to_string());
            at += size + 1;
        }
        Ok(texts)
    }

    fn is_ancestor(&self, a: &str, b: &str) -> Result<bool, String> {
        let out = self.command().args(["merge-base", "--is-ancestor", a, b]).output().map_err(|e| format!("cannot run git: {e}"))?;
        match out.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        }
    }

    fn merge_base(&self, a: &str, b: &str) -> Option<String> {
        self.text(&["merge-base", a, b]).ok().filter(|s| !s.is_empty())
    }

    /// A scratch path in the git folder, unique in this process.
    fn scratch(&self, what: &str) -> PathBuf {
        self.git_dir.join(format!("probata-{what}-{}-{}", std::process::id(), SCRATCH.fetch_add(1, Ordering::SeqCst)))
    }

    /// Writes the texts as blobs, with one `git hash-object`, and returns their ids in order.
    fn hash(&self, texts: &[&str]) -> Result<Vec<String>, String> {
        if texts.is_empty() {
            return Ok(vec![]);
        }
        let dir = self.scratch("blobs");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut paths = String::new();
        let written = texts.iter().enumerate().try_for_each(|(i, t)| {
            let p = dir.join(i.to_string());
            paths.push_str(&format!("{}\n", p.display()));
            std::fs::write(&p, t).map_err(|e| format!("{}: {e}", p.display()))
        });
        let out = written.and_then(|()| self.run(&["hash-object", "-w", "--no-filters", "--stdin-paths"], Some(paths.as_bytes()), &[]));
        let _ = std::fs::remove_dir_all(&dir);
        let oids: Vec<String> = String::from_utf8_lossy(&out?).lines().map(str::to_string).collect();
        if oids.len() != texts.len() {
            return Err("git hash-object gave fewer ids than files".into());
        }
        Ok(oids)
    }

    /// The tree of these blobs, built in a temporary index: the user's index is never touched.
    fn mktree(&self, files: &BTreeMap<String, Entry>) -> Result<String, String> {
        let index = self.scratch("index");
        let mut info = vec![];
        for (path, e) in files {
            let Entry::Stored(oid) = e else { return Err(format!("{path} has no blob yet")) };
            info.extend_from_slice(format!("100644 {oid}\t{path}").as_bytes());
            info.push(0);
        }
        let env = [("GIT_INDEX_FILE", index.as_path())];
        let tree = self.run(&["update-index", "-z", "--add", "--index-info"], Some(&info), &env)
            .and_then(|_| self.run(&["write-tree"], None, &env));
        let _ = std::fs::remove_file(&index);
        Ok(String::from_utf8_lossy(&tree?).trim().to_string())
    }

    fn commit(&self, tree: &str, parents: &[String], message: &str) -> Result<String, String> {
        let mut args = vec!["commit-tree", "--no-gpg-sign", tree];
        for p in parents {
            args.extend(["-p", p.as_str()]);
        }
        args.extend(["-m", message]);
        let who = Path::new("Probata");
        let mail = Path::new("probata@localhost");
        let env = [("GIT_AUTHOR_NAME", who), ("GIT_AUTHOR_EMAIL", mail), ("GIT_COMMITTER_NAME", who), ("GIT_COMMITTER_EMAIL", mail)];
        self.run(&args, None, &env).map(|o| String::from_utf8_lossy(&o).trim().to_string())
    }

    /// Moves `name` to `new` only while it still is `old` (absent when `None`).
    fn update_ref(&self, name: &str, new: &str, old: Option<&str>) -> Result<(), String> {
        self.run(&["update-ref", "-m", "probata: ledger", name, new, old.unwrap_or("")], None, &[]).map(|_| ())
    }

    fn tree_of(&self, commit: &str) -> Result<String, String> {
        self.text(&["rev-parse", &format!("{commit}^{{tree}}")])
    }

    /// The last commit of the default branch: what the remote answers now, or else what this clone last
    /// fetched of it. None in a repository with no remote and no branch yet.
    fn main_commit(&self, remote: Option<&str>) -> Result<Option<String>, String> {
        if let Some(commit) = remote.filter(|_| !offline()).and_then(|r| self.main_on(r)) {
            return Ok(Some(commit));
        }
        let of_remote = remote.into_iter().flat_map(|r| ["HEAD", "main", "master"].map(|b| format!("refs/remotes/{r}/{b}")));
        for name in of_remote.chain(["refs/heads/main".into(), "refs/heads/master".into()]) {
            if let Ok(commit) = self.text(&["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]) {
                return Ok(Some(commit));
            }
        }
        let branches = self.text(&["for-each-ref", "--format=%(objectname)", "refs/heads/"])?;
        match (remote, &branches.lines().collect::<Vec<_>>()[..]) {
            (None, []) => Ok(None),
            (None, [only]) => Ok(Some(only.to_string())),
            _ => Err("this clone has no copy of the default branch".into()),
        }
    }

    /// The commit the default branch of `remote` is at, fetched when this clone does not have it. No
    /// ref moves.
    fn main_on(&self, remote: &str) -> Option<String> {
        let said = self.text(&["ls-remote", remote, "HEAD", "refs/heads/main", "refs/heads/master"]).ok()?;
        let tips: HashMap<&str, &str> = said.lines().filter_map(|l| l.split_once('\t')).map(|(id, name)| (name, id)).collect();
        let commit = ["HEAD", "refs/heads/main", "refs/heads/master"].iter().find_map(|name| tips.get(name))?.to_string();
        let here = || self.run(&["cat-file", "-e", &format!("{commit}^{{tree}}")], None, &[]).is_ok();
        if !here() {
            let mut args = vec!["fetch", "--quiet", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head"];
            // A shallow clone would bring the whole history. In any other this would cut it.
            if self.text(&["rev-parse", "--is-shallow-repository"]).is_ok_and(|said| said == "true") {
                args.push("--depth=1");
            }
            args.extend([remote, commit.as_str()]);
            self.run(&args, None, &[]).ok()?;
        }
        here().then_some(commit)
    }
}

/// The ledger in `refs/probata/ledger`.
pub struct GitRef {
    git: Git,
    /// The root's path in the work tree, `""` or ending in `/`: what every key starts with.
    prefix: String,
    remote: Option<String>,
    /// The local ref as it was when the view was read: what a save swaps.
    local: Option<String>,
    /// The remote's copy as it was when the view was read.
    tracking: Option<String>,
    view: View,
    /// Written since the last save.
    written: bool,
    /// The remote was read in this process.
    fetched: bool,
    /// Where the specs are read from, when a command said.
    specs: Option<Vec<PathBuf>>,
    main: Main,
    blobs: Arc<Blobs>,
}

/// The files of the remote's ledger, each read when it is asked for.
pub struct Remote {
    oids: BTreeMap<String, String>,
    blobs: Arc<Blobs>,
}

impl Remote {
    pub(crate) fn get(&self, key: &str) -> Option<String> {
        self.blobs.get(self.oids.get(key)?).ok()
    }
}

/// The blobs of the ledger, one `git cat-file --batch` for as long as the store is open.
struct Blobs {
    git: Git,
    reader: Mutex<Option<(Child, BufReader<ChildStdout>)>>,
}

impl Blobs {
    fn get(&self, oid: &str) -> Result<String, String> {
        let mut held = self.reader.lock().unwrap_or_else(|e| e.into_inner());
        let read = self.ask(&mut held, oid);
        // What a failed answer left in the pipe would be read as the next one.
        if read.is_err() {
            stop(&mut held);
        }
        read
    }

    fn ask(&self, held: &mut Option<(Child, BufReader<ChildStdout>)>, oid: &str) -> Result<String, String> {
        let said = |e: std::io::Error| format!("git cat-file: {e}");
        if held.is_none() {
            let mut child = self.git.command().args(["cat-file", "--batch"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("cannot run git: {e}"))?;
            let out = BufReader::new(child.stdout.take().ok_or("git cat-file: no output")?);
            *held = Some((child, out));
        }
        let (child, out) = held.as_mut().ok_or("git cat-file is not running")?;
        child.stdin.as_mut().ok_or("git cat-file: no input")?.write_all(format!("{oid}\n").as_bytes()).map_err(said)?;
        let mut header = String::new();
        out.read_line(&mut header).map_err(said)?;
        let size: usize = header.trim().rsplit(' ').next().and_then(|n| n.parse().ok()).ok_or_else(|| format!("git cat-file: {}", header.trim()))?;
        let mut bytes = vec![0; size + 1];
        out.read_exact(&mut bytes).map_err(said)?;
        bytes.pop();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn stop(held: &mut Option<(Child, BufReader<ChildStdout>)>) {
    if let Some((mut child, _)) = held.take() {
        drop(child.stdin.take());
        let _ = child.wait();
    }
}

impl Drop for Blobs {
    fn drop(&mut self) {
        stop(self.reader.get_mut().unwrap_or_else(|e| e.into_inner()));
    }
}

/// The states worked out of the default branch at a commit, by the root's path in the work tree and
/// component; none for a component that is not there.
#[derive(Default)]
struct Main {
    commit: String,
    states: BTreeMap<(String, String), Option<String>>,
}

/// What a push gave.
enum Pushed {
    Done,
    /// Someone pushed in between: fetch, join and try again.
    Behind,
}

impl GitRef {
    /// The ledger of `root` when it is in a git work tree.
    fn open(root: &Path) -> Result<Option<GitRef>, String> {
        let probe = Command::new("git").arg("-C").arg(root).args(["rev-parse", "--is-inside-work-tree", "--git-dir", "--git-common-dir", "--show-prefix"]).output();
        let Ok(out) = probe else { return Ok(None) };
        let said = String::from_utf8_lossy(&out.stdout).to_string();
        let lines: Vec<&str> = said.lines().collect();
        if !out.status.success() || lines.first() != Some(&"true") {
            return Ok(None);
        }
        let git_dir = root.join(lines.get(1).copied().unwrap_or(".git"));
        let common_dir = root.join(lines.get(2).copied().unwrap_or(".git"));
        let prefix = lines.get(3).copied().unwrap_or("").to_string();
        let git = Git { dir: root.to_path_buf(), git_dir, common_dir };
        let remotes = git.text(&["remote"])?;
        let remotes: Vec<&str> = remotes.lines().collect();
        let remote = if remotes.contains(&"origin") { Some("origin".to_string()) } else if remotes.len() == 1 { Some(remotes[0].to_string()) } else { None };
        let blobs = Arc::new(Blobs { git: git.clone(), reader: Default::default() });
        let mut g = GitRef { blobs, git, prefix, remote, local: None, tracking: None, view: View::default(), written: false, fetched: false, specs: None, main: Main::default() };
        g.reload()?;
        Ok(Some(g))
    }

    fn tracking_ref(&self) -> Option<String> {
        self.remote.as_ref().map(|r| format!("refs/probata/remotes/{r}/ledger"))
    }

    fn current(&self) -> Result<(Option<String>, Option<String>), String> {
        let refs = self.git.refs()?;
        Ok((refs.get(REF).cloned(), self.tracking_ref().and_then(|t| refs.get(&t).cloned())))
    }

    /// Reads the view again from the refs and the old folder.
    fn reload(&mut self) -> Result<(), String> {
        let (local, tracking) = self.current()?;
        self.view = self.combine(local.as_deref(), tracking.as_deref())?;
        self.local = local;
        self.tracking = tracking;
        self.written = false;
        Ok(())
    }

    /// The files of one commit, or of two joined: when one contains the other, the newer; else a
    /// three-way join file by file against their common base.
    fn combine(&self, ours: Option<&str>, theirs: Option<&str>) -> Result<View, String> {
        let (ours, theirs) = match (ours, theirs) {
            (None, None) => return Ok(View::default()),
            (Some(o), None) | (None, Some(o)) => return self.load(o),
            (Some(o), Some(t)) if o == t || self.git.is_ancestor(t, o)? => return self.load(o),
            (Some(o), Some(t)) if self.git.is_ancestor(o, t)? => return self.load(t),
            (Some(o), Some(t)) => (o, t),
        };
        let base = match self.git.merge_base(ours, theirs) {
            Some(b) => self.git.tree(&b)?,
            None => BTreeMap::new(),
        };
        let (a, b) = (self.git.tree(ours)?, self.git.tree(theirs)?);
        let bases = base.iter().filter(|(path, oid)| a.get(*path) != Some(*oid) && b.get(*path) != Some(*oid)).map(|(_, oid)| oid);
        let apart = |side: &BTreeMap<String, String>, other: &BTreeMap<String, String>| {
            side.iter().filter(|(path, oid)| other.get(*path) != Some(*oid) && base.get(*path) != Some(*oid)).map(|(_, oid)| oid.clone()).collect::<Vec<_>>()
        };
        let texts = self.git.cat(&apart(&a, &b).into_iter().chain(apart(&b, &a)).chain(bases.cloned()).collect())?;
        let text = |oid: &String| texts.get(oid).map(String::as_str).unwrap_or_default();
        let entry = |oid: &String| Entry::Stored(oid.clone());
        let paths: BTreeSet<&String> = base.keys().chain(a.keys()).chain(b.keys()).collect();
        let mut files = BTreeMap::new();
        let mut unjoined = vec![];
        for path in paths {
            let (o, x, y) = (base.get(path), a.get(path), b.get(path));
            let joined = if x == y || y == o {
                x.map(entry)
            } else if x == o {
                y.map(entry)
            } else {
                let was = o.map(text).unwrap_or_default();
                match (x, y) {
                    // Changed on both sides: joined entry by entry, unmet winning.
                    // One Probata cannot read stays as this clone has it; both stay in the history.
                    (Some(x), Some(y)) => Some(match super::join_from(path, was, text(x), text(y)) {
                        Ok(text) => Entry::Written(text),
                        Err(_) => {
                            unjoined.push(format!("{path}: one side is not a ledger entry Probata can read, so this clone's version is kept (the other is in the ref's history, {theirs})"));
                            entry(x)
                        }
                    }),
                    // The last line of a file of lines went on one side: the other's join it.
                    (Some(left), None) | (None, Some(left)) if super::lines::is_key(path) || super::targets::is_key(path) => {
                        let text = super::lines::join(was, "", text(left)).unwrap_or_else(|_| text(left).to_string());
                        (!text.is_empty()).then_some(Entry::Written(text))
                    }
                    // Removed on one side, changed on the other: the change is kept.
                    (Some(x), None) => Some(entry(x)),
                    (None, Some(y)) => Some(entry(y)),
                    (None, None) => None,
                }
            };
            if let Some(e) = joined {
                files.insert(path.clone(), e);
            }
        }
        Ok(View { files, parents: vec![ours.to_string(), theirs.to_string()], unjoined })
    }

    /// The state of `components` at `commit`, of the project at `prefix` in the work tree.
    fn states_at(&mut self, commit: &str, prefix: &str, components: &BTreeSet<String>) -> Result<BTreeMap<String, String>, String> {
        if self.main.commit != commit {
            self.main = Main { commit: commit.into(), states: BTreeMap::new() };
        }
        let of = |component: &String| (prefix.to_string(), component.clone());
        let unknown: BTreeSet<String> = components.iter().filter(|c| !self.main.states.contains_key(&of(c))).cloned().collect();
        if !unknown.is_empty() {
            let top = self.git.dir.ancestors().nth(self.prefix.matches('/').count()).unwrap_or(&self.git.dir);
            let root = if prefix.is_empty() { top.to_path_buf() } else { top.join(prefix.trim_end_matches('/')) };
            let specs = self.specs.as_deref().filter(|_| prefix == self.prefix);
            let found = crate::mainline::states(&root, specs, commit, &self.git.scratch("main"), &unknown)?;
            crate::timing::mark("states of the default branch");
            self.main.states.extend(found.into_iter().map(|(c, state)| (of(&c), state)));
        }
        Ok(components.iter().filter_map(|c| Some((c.clone(), self.main.states.get(&of(c))?.clone()?))).collect())
    }

    /// The files whose join left a line with more states than it keeps.
    fn over(&self) -> BTreeMap<String, Vec<String>> {
        self.view.files.iter().filter(|(path, _)| super::lines::is_key(path))
            .filter_map(|(path, e)| Some((path.clone(), super::lines::over(e.written()?)))).filter(|(_, over)| !over.is_empty()).collect()
    }

    /// Leaves in each line of the view the states it keeps. An error, with the view as it was, when the
    /// state of the default branch cannot be told: any of them could be it.
    fn trim(&mut self) -> Result<(), String> {
        let over = self.over();
        if over.is_empty() {
            return Ok(());
        }
        let mut full: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, components) in &over {
            full.entry(super::lines::prefix(path).into()).or_default().extend(components.iter().cloned());
        }
        let unknown = |why: String| format!("a line has no room, and which of its states is the default branch's cannot be told: {}", first_line(&why));
        let commit = self.git.main_commit(self.remote.as_deref()).map_err(unknown)?;
        let mut main = BTreeMap::new();
        for (prefix, components) in full {
            let states = match &commit {
                Some(commit) => self.states_at(commit, &prefix, &components).map_err(unknown)?,
                None => BTreeMap::new(),
            };
            main.insert(prefix, states);
        }
        for path in over.into_keys() {
            let text = super::lines::trimmed(self.view.files[&path].written().unwrap_or_default(), &main[super::lines::prefix(&path)])?;
            self.view.files.insert(path, Entry::Written(text));
        }
        Ok(())
    }

    /// Goes back on the join of the lines with too many states, to save the rest: they keep what this
    /// clone has, and the remote's version is joined again by the next write.
    fn keep_ours(&mut self, why: String) -> Result<(), String> {
        let [ours, theirs] = &self.view.parents[..] else { return Err(why) };
        if self.local.as_ref() != Some(ours) {
            return Err(why);
        }
        let (ours, theirs) = (ours.clone(), theirs.clone());
        for path in self.over().into_keys() {
            let lines_at = |commit: &str| -> Result<super::lines::Lines, String> {
                let Some(oid) = self.git.tree(commit)?.remove(&path) else { return Ok(Default::default()) };
                super::lines::parse(&self.git.cat(&BTreeSet::from([oid.clone()]))?.remove(&oid).unwrap_or_default())
            };
            let text = super::lines::without_theirs(self.view.files[&path].written().unwrap_or_default(), &lines_at(&ours)?, &lines_at(&theirs)?)?;
            self.view.files.insert(path, Entry::Written(text));
        }
        if !self.over().is_empty() {
            return Err(why);
        }
        self.view.parents = vec![ours];
        Ok(())
    }

    fn load(&self, commit: &str) -> Result<View, String> {
        let files = self.git.tree(commit)?.into_iter().map(|(p, oid)| (p, Entry::Stored(oid))).collect();
        Ok(View { files, parents: vec![commit.to_string()], unjoined: vec![] })
    }

    /// Commits the view on its parents and swaps the local ref to it, joining again with whatever
    /// another process of this clone saved in between.
    fn commit_view(&mut self, message: &str) -> Result<(), String> {
        for _ in 0..8 {
            let (pending, texts): (Vec<String>, Vec<&str>) = self.view.files.iter().filter_map(|(p, e)| Some((p.clone(), e.written()?))).unzip();
            let oids = self.git.hash(&texts)?;
            for (p, oid) in pending.into_iter().zip(oids) {
                self.view.files.insert(p, Entry::Stored(oid));
            }
            let tree = self.git.mktree(&self.view.files)?;
            let commit = match self.view.parents.as_slice() {
                [only] if self.git.tree_of(only)? == tree => only.clone(),
                parents => self.git.commit(&tree, parents, message)?,
            };
            if self.local.as_deref() == Some(commit.as_str()) {
                break;
            }
            match self.git.update_ref(REF, &commit, self.local.as_deref()) {
                Ok(()) => {
                    self.local = Some(commit.clone());
                    self.view.parents = vec![commit];
                    break;
                }
                Err(_) => {
                    let (now, _) = self.current()?;
                    self.view = self.combine(Some(&commit), now.as_deref())?;
                    self.local = now;
                    self.trim()?;
                }
            }
        }
        self.written = false;
        Ok(())
    }

    /// Fetches the remote's ledger into its copy: `Ok(None)` when the remote has none.
    fn fetch_remote(&mut self) -> Result<Option<String>, String> {
        let (remote, tracking) = (self.remote.clone().unwrap(), self.tracking_ref().unwrap());
        self.add_refspec(&remote, &tracking);
        let spec = format!("+{REF}:{tracking}");
        match self.git.run(&["fetch", "--quiet", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head", &remote, &spec], None, &[]) {
            Ok(_) => {}
            Err(e) if e.contains("couldn't find remote ref") => {
                let _ = self.git.run(&["update-ref", "-d", &tracking], None, &[]);
            }
            Err(e) => return Err(e),
        }
        self.fetched = true;
        Ok(self.current()?.1)
    }

    /// Once per clone: a plain `git fetch` then brings the remote's ledger too.
    fn add_refspec(&self, remote: &str, tracking: &str) {
        let spec = format!("+{REF}:{tracking}");
        let key = format!("remote.{remote}.fetch");
        let have = self.git.text(&["config", "--get-all", &key]).unwrap_or_default();
        if !have.lines().any(|l| l.trim() == spec) {
            let _ = self.git.run(&["config", "--add", &key, &spec], None, &[]);
        }
    }

    fn push(&self, commit: &str) -> Result<Pushed, String> {
        let remote = self.remote.as_deref().unwrap();
        let spec = format!("{commit}:{REF}");
        let out = self.git.command().args(["push", "--porcelain", "--no-verify", remote, &spec]).output().map_err(|e| format!("cannot run git: {e}"))?;
        let said = String::from_utf8_lossy(&out.stdout);
        if out.status.success() {
            return Ok(Pushed::Done);
        }
        // Someone pushed first: the remote refused a push that is not fast-forward, or it moved
        // the ref while it took ours.
        let behind = |l: &str| l.contains("[rejected]") || (l.contains("[remote rejected]") && ["failed to update ref", "cannot lock ref", "incorrect old value"].iter().any(|why| l.contains(why)));
        if said.lines().any(|l| l.starts_with('!') && behind(l)) {
            return Ok(Pushed::Behind);
        }
        // The remote's reason (`[remote rejected] … (permission denied)`), else what git said.
        if let Some(line) = said.lines().find(|l| l.starts_with('!')) {
            return Err(line.rsplit('\t').next().unwrap_or(line).trim().to_string());
        }
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }

    /// How many files of the local ref the remote's copy does not have as they are.
    fn unshared(&self) -> Result<usize, String> {
        let Some(local) = &self.local else { return Ok(0) };
        let remote = match &self.tracking {
            Some(t) if t == local || self.git.is_ancestor(local, t)? => return Ok(0),
            Some(t) => self.git.tree(t)?,
            None => BTreeMap::new(),
        };
        let ours = self.git.tree(local)?;
        Ok(ours.iter().filter(|(p, oid)| remote.get(*p) != Some(oid)).count())
    }
}

impl Backend for GitRef {
    fn read(&mut self, key: &str) -> Result<Option<String>, String> {
        self.view.files.get(&format!("{}{key}", self.prefix)).map(|e| match e {
            Entry::Stored(oid) => self.blobs.get(oid),
            Entry::Written(text) => Ok(text.clone()),
        }).transpose()
    }

    fn write(&mut self, key: &str, text: Option<&str>) -> Result<(), String> {
        let full = format!("{}{key}", self.prefix);
        match text {
            Some(t) if self.read(key)?.as_deref() == Some(t) => return Ok(()),
            Some(t) => {
                self.view.files.insert(full, Entry::Written(t.to_string()));
            }
            None => {
                if self.view.files.remove(&full).is_none() {
                    return Ok(());
                }
            }
        }
        self.written = true;
        Ok(())
    }

    fn keys(&mut self) -> Result<Vec<String>, String> {
        Ok(self.view.files.keys().filter_map(|k| k.strip_prefix(&self.prefix)).map(str::to_string).collect())
    }

    fn shown(&self, key: &str) -> String {
        format!("{REF}:{}{key}", self.prefix)
    }

    fn local(&self) -> PathBuf {
        self.git.common_dir.join("probata").join(&blake3::hash(self.prefix.as_bytes()).to_hex()[..16])
    }

    fn save(&mut self) -> Result<Vec<String>, String> {
        if self.written {
            if let Err(why) = self.trim() {
                self.keep_ours(why)?;
            }
            self.commit_view("probata: record results")?;
        }
        Ok(vec![])
    }

    fn fetch(&mut self) -> Result<Vec<String>, String> {
        if self.fetched || offline() || self.remote.is_none() {
            return Ok(vec![]);
        }
        match self.fetch_remote() {
            Err(e) => {
                self.fetched = true;
                Ok(vec![format!("could not read the ledger of {}: {}", self.remote.as_deref().unwrap(), first_line(&e))])
            }
            Ok(_) => {
                // What this process wrote is joined with the remote's when it shares.
                if !self.written {
                    self.reload()?;
                }
                Ok(vec![])
            }
        }
    }

    fn share(&mut self) -> Result<Vec<String>, String> {
        let Some(remote) = self.remote.clone() else { return Ok(vec![]) };
        if no_share() {
            // Read the remote's, when this command has not yet, so the clone sees both; never push.
            let mut notes = self.fetch()?;
            notes.push(match self.unshared()? {
                0 => format!("read-only: nothing pushed to {remote}"),
                n => format!("read-only: nothing pushed to {remote}, {n} ledger files kept in this clone"),
            });
            return Ok(notes);
        }
        if offline() {
            return Ok(match self.unshared()? {
                0 => vec![],
                n => vec![format!("offline: {n} ledger files kept in this clone, shared with {remote} by the next write")],
            });
        }
        // PROBATA_TIMING shows each try: how many and how long a write takes to share.
        crate::timing::mark("ledger share start");
        let mut notes = vec![];
        for attempt in 0..=RETRIES {
            let tracking = match self.fetch_remote() {
                Ok(t) => t,
                Err(e) => return Ok([notes, self.kept(&remote, &e)].concat()),
            };
            let (local, _) = self.current()?;
            self.local = local.clone();
            self.tracking = tracking.clone();
            let Some(local) = local else { break };
            if let Some(t) = &tracking {
                if *t == local || self.git.is_ancestor(&local, t)? {
                    // Nothing of ours is missing there: catch up.
                    if *t != local {
                        let _ = self.git.update_ref(REF, t, Some(&local));
                    }
                    break;
                }
                if !self.git.is_ancestor(t, &local)? {
                    self.view = self.combine(Some(&local), Some(t))?;
                    if let Err(why) = self.trim() {
                        return Ok([notes, self.kept(&remote, &why)].concat());
                    }
                    notes.extend(self.view.unjoined.drain(..).map(|u| format!("not joined: {u}")));
                    self.commit_view(&format!("probata: join the ledger of {remote}"))?;
                }
            }
            let Some(head) = self.local.clone() else { break };
            match self.push(&head) {
                Ok(Pushed::Done) => {
                    let tracking = self.tracking_ref().unwrap();
                    let _ = self.git.run(&["update-ref", &tracking, &head], None, &[]);
                    self.reload()?;
                    crate::timing::mark("ledger shared");
                    return Ok(notes);
                }
                Ok(Pushed::Behind) => {
                    crate::timing::mark("ledger push behind");
                    if attempt < RETRIES {
                        std::thread::sleep(backoff(attempt));
                    }
                    continue;
                }
                Err(e) => return Ok([notes, self.kept(&remote, &e)].concat()),
            }
        }
        if self.unshared()? > 0 {
            notes.push(format!("{remote} kept changing its ledger: results kept in this clone, shared by the next write"));
        }
        self.reload()?;
        crate::timing::mark("ledger share end");
        Ok(notes)
    }

    fn remote(&mut self) -> Result<Option<Remote>, String> {
        if self.remote.is_none() {
            return Ok(None);
        }
        let tree = match &self.tracking {
            Some(tracking) => self.git.tree(tracking)?,
            None => BTreeMap::new(),
        };
        let oids = tree.into_iter().filter_map(|(k, oid)| Some((k.strip_prefix(&self.prefix)?.to_string(), oid))).collect();
        Ok(Some(Remote { oids, blobs: self.blobs.clone() }))
    }

    fn sharing(&mut self) -> Result<Vec<String>, String> {
        let Some(remote) = self.remote.clone() else { return Ok(vec![]) };
        let mut notes = vec![];
        if self.tracking.is_none() {
            notes.push(format!("the ledger of {remote} has not been read yet: `probata validate` or `git fetch` once Probata has written reads it"));
        }
        match self.unshared()? {
            0 => {}
            // A read-only clone never shares them: nothing is waiting.
            n if no_share() => notes.push(format!("read-only: {n} ledger files kept in this clone, never pushed to {remote}")),
            n => notes.push(format!("{n} ledger files not shared with {remote} yet: the next write shares them")),
        }
        Ok(notes)
    }

    fn read_specs(&mut self, specs: &[PathBuf]) {
        let specs: Option<Vec<PathBuf>> = (!specs.is_empty()).then(|| specs.iter().map(|p| p.canonicalize().unwrap_or_else(|_| p.clone())).collect());
        if self.specs != specs {
            self.specs = specs;
            self.main = Main::default();
        }
    }

    fn on_main(&mut self, components: &BTreeSet<String>) -> Result<BTreeMap<String, String>, String> {
        let Some(commit) = self.git.main_commit(self.remote.as_deref())? else { return Ok(BTreeMap::new()) };
        let prefix = self.prefix.clone();
        self.states_at(&commit, &prefix, components)
    }

    fn refresh(&mut self) -> Result<(), String> {
        if self.written {
            return Ok(());
        }
        let (local, tracking) = self.current()?;
        if local != self.local || tracking != self.tracking {
            self.reload()?;
        }
        Ok(())
    }
}

impl GitRef {
    /// What a share that could not reach the remote says: the results stay here.
    fn kept(&mut self, remote: &str, why: &str) -> Vec<String> {
        let _ = self.reload();
        vec![format!("could not share the ledger with {remote} ({}): results kept in this clone, shared by the next write", first_line(why))]
    }
}

fn first_line(text: &str) -> &str {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or(text).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn git(root: &Path, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn each_retry_waits_longer_up_to_a_ceiling() {
        for attempt in 0..=RETRIES {
            let ceiling = (FIRST_WAIT_MS << attempt).min(MAX_WAIT_MS);
            let wait = backoff(attempt).as_millis() as u64;
            assert!((ceiling / 2..=ceiling).contains(&wait), "retry {attempt} waits {wait} ms, not within {ceiling}/2..{ceiling}");
        }
        let total: u64 = (0..RETRIES).map(|a| (FIRST_WAIT_MS << a).min(MAX_WAIT_MS)).sum();
        assert!(total <= 5000, "a write waits {total} ms at most, a few seconds");
    }

    #[test]
    fn a_switch_is_on_when_set_to_anything_but_empty_or_zero() {
        // PROBATA_NO_SHARE and PROBATA_OFFLINE read the same way.
        assert!(!switch(None));
        assert!(!switch(Some("")));
        assert!(!switch(Some("0")));
        assert!(switch(Some("1")));
        assert!(switch(Some("true")));
    }

    const ENTRY: &str = "{\n  \"format\": 1,\n  \"entries\": []\n}\n";

    // spec: ledger/the-ledger-lives-outside-the-branches/a-project-outside-git-keeps-its-folder
    #[test]
    fn outside_git_the_ledger_is_the_folder() {
        let root = dir("folder");
        let s = open(&root).unwrap();
        s.write("c/methods/r/unit.json", ENTRY).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(".probata/ledger/c/methods/r/unit.json")).unwrap(), ENTRY);
        assert_eq!(s.move_prefix("c/methods/r", "d/methods/s").unwrap(), [("c/methods/r".to_string(), "d/methods/s".to_string())]);
        assert_eq!(s.keys().unwrap(), ["d/methods/s/unit.json"]);
        s.remove("d/methods/s/unit.json").unwrap();
        assert!(!root.join(".probata/ledger/d").exists(), "empty folders go with the last file");
        assert!(s.finish().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: ledger/the-ledger-lives-outside-the-branches/results-never-touch-the-branch
    #[test]
    fn in_git_the_ledger_is_a_ref_and_the_branch_is_untouched() {
        let root = dir("ref");
        git(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        git(&root, &["add", "a.txt"]);
        let index = std::fs::read(root.join(".git/index")).unwrap();
        let s = open(&root).unwrap();
        s.write("c/methods/r/unit.json", ENTRY).unwrap();
        s.write("c/composition/r.json", ENTRY).unwrap();
        assert!(s.finish().unwrap().is_empty());
        assert!(!root.join(".probata").exists(), "nothing in the work tree");
        assert_eq!(std::fs::read(root.join(".git/index")).unwrap(), index, "the index is untouched");
        assert_eq!(git(&root, &["ls-tree", "-r", "--name-only", REF]), "c/composition/r.json\nc/methods/r/unit.json");
        assert_eq!(git(&root, &["status", "--porcelain"]), "A  a.txt");
        s.move_prefix("c/methods/r", "c/methods/s").unwrap();
        s.save().unwrap();
        assert_eq!(git(&root, &["ls-tree", "-r", "--name-only", REF]), "c/composition/r.json\nc/methods/s/unit.json");
        assert_eq!(git(&root, &["rev-list", "--count", REF]), "2");
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: ledger/the-ledger-lives-outside-the-branches/only-the-files-asked-for-are-read
    #[test]
    fn a_file_nobody_asks_for_is_never_read() {
        let base = dir("lazy");
        let (root, remote) = (base.join("clone"), base.join("remote.git"));
        git(&base, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(&base, &["init", "-q", "-b", "main", "clone"]);
        git(&root, &["remote", "add", "origin", remote.to_str().unwrap()]);
        let entry = |n: usize| format!("{{\n  \"format\": 1,\n  \"entries\": [],\n  \"n\": {n}\n}}\n");
        let mut g = GitRef::open(&root).unwrap().unwrap();
        for n in 0..3 {
            g.write(&format!("c/composition/{n}.json"), Some(&entry(n))).unwrap();
        }
        g.save().unwrap();
        g.share().unwrap();
        drop(g);
        // The blobs of the two files nobody asks for are gone: reading either of them fails.
        for n in 1..3 {
            let oid = git(&root, &["rev-parse", &format!("{REF}:c/composition/{n}.json")]);
            std::fs::remove_file(root.join(".git/objects").join(&oid[..2]).join(&oid[2..])).unwrap();
        }
        let mut g = GitRef::open(&root).unwrap().unwrap();
        assert_eq!(g.read("c/composition/0.json").unwrap(), Some(entry(0)));
        let shared = g.remote().unwrap().unwrap();
        assert_eq!(shared.get("c/composition/0.json"), Some(entry(0)));
        assert!(g.read("c/composition/1.json").is_err());
        assert_eq!(g.read("c/composition/0.json").unwrap(), Some(entry(0)), "a failed read spoils no later one");
        assert_eq!(g.keys().unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&base);
    }

    // spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/refuse-unknown-ledger-fields
    #[test]
    fn a_file_that_cannot_be_joined_keeps_this_clones_version_and_says_so() {
        let root = dir("unjoined");
        git(&root, &["init", "-q", "-b", "main"]);
        let entry = |fp: &str| format!("{{\"format\":1,\"entries\":[{{\"fingerprint\":\"{fp}\",\"verdict\":\"met\",\"evidence\":[]}}]}}\n");
        let commit = |text: &str, at: Option<&str>| {
            match at {
                Some(c) => git(&root, &["update-ref", REF, c]),
                None => String::new(),
            };
            let mut g = GitRef::open(&root).unwrap().unwrap();
            g.write("c/methods/r/unit.json", Some(text)).unwrap();
            g.save().unwrap();
            git(&root, &["rev-parse", REF])
        };
        let base = commit(&entry("base"), None);
        let theirs = commit(&entry("theirs").replace("\"evidence\"", "\"note\":\"x\",\"evidence\""), Some(&base));
        let ours = commit(&entry("ours"), Some(&base));
        let g = GitRef::open(&root).unwrap().unwrap();
        let view = g.combine(Some(&ours), Some(&theirs)).unwrap();
        let kept = match &view.files["c/methods/r/unit.json"] {
            Entry::Stored(oid) => g.blobs.get(oid).unwrap(),
            Entry::Written(text) => text.clone(),
        };
        assert_eq!(kept, entry("ours"));
        assert_eq!(view.parents, [ours, theirs]);
        assert!(view.unjoined[0].starts_with("c/methods/r/unit.json: one side is not a ledger entry"), "{:?}", view.unjoined);
        let both = g.combine(Some(&commit(&entry("again"), Some(&base))), Some(&base)).unwrap();
        assert!(both.unjoined.is_empty() && both.parents.len() == 1, "a descendant is taken whole");
        let _ = std::fs::remove_dir_all(&root);
    }
}
