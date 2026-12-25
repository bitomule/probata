// implements: runtime
//! The files that count under a root and what a validation needs of each: the hash fingerprints
//! read and the marks it holds. In a git work tree a file git has as it is on disk is not read when
//! this clone has read the same content before, in any of its worktrees.
//!
//! What was read is kept by content in the git folder every worktree shares, never pushed:
//!
//!   probata/cache/annotations-<format>-<version>.txt   <check> <content> <size> <hash> <marks>
//!
//! `content` is the id git gives the bytes that were read, computed from them, after a letter for
//! how the file's name says to read it. `check` is a digest of the rest of the line: a line cut
//! short or altered is no line, and its file is read again. The file can be deleted at any moment.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::coverage::{self, Mark};
use crate::{blob, folder, impact, sections, verify};

/// Raised when what is kept of a file, or how it is computed, changes.
const FORMAT: u32 = 1;
/// The largest file marks are looked for in: a larger one is not code a spec answers for.
pub(crate) const MARKABLE: usize = 4 << 20;
/// The lines the cache may hold beyond four times the files of a tree before it is written anew.
const SPARE: usize = 20_000;

/// A mark of a file, without the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Noted {
    #[serde(rename = "l")]
    pub line: u32,
    #[serde(rename = "m", default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(rename = "r")]
    pub reference: String,
    /// For an `implements:` mark of a Markdown file, the section it binds.
    #[serde(rename = "s", default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl Noted {
    pub fn mark(&self, file: &str) -> Mark {
        Mark { method: self.method.clone(), file: file.into(), line: self.line, reference: self.reference.clone() }
    }

    pub fn implements(&self) -> bool {
        self.method.as_deref() == Some(impact::IMPLEMENTATION)
    }

    /// What an `implements:` mark of `file` binds: the file, or its section.
    pub fn bound(&self, file: &str) -> String {
        self.section.as_ref().map_or_else(|| file.to_string(), |s| sections::join(file, s))
    }
}

/// What a validation needs of a file's content.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Facts {
    pub size: u64,
    /// `verify::file_hash` of the file; none when it was not read whole.
    pub hash: Option<String>,
    pub notes: Notes,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Notes {
    pub marks: Vec<Noted>,
    /// The sections `marks` bind, each with its hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<(String, String)>,
}

impl Facts {
    fn of(name: &str, bytes: Vec<u8>) -> Facts {
        let size = bytes.len() as u64;
        let bytes = folder::normalized(bytes);
        let notes = if crate::is_spec_name(name) || bytes.len() > MARKABLE || bytes.contains(&0) || !verify::may_hold_marks(&bytes) {
            Notes::default()
        } else {
            Notes::of(name, &bytes)
        };
        Facts { size, hash: Some(verify::content_hash(bytes)), notes }
    }
}

impl Notes {
    fn of(name: &str, bytes: &[u8]) -> Notes {
        let text = String::from_utf8_lossy(bytes);
        let noted = |m: Mark, section| Noted { line: m.line, method: m.method, reference: m.reference, section };
        let mut marks: Vec<Noted> = coverage::scan_marks(name, &text).0.into_iter().map(|m| noted(m, None)).collect();
        let mut bound = BTreeMap::new();
        for m in impact::scan(name, &text) {
            let section = sections::is_markdown(name).then(|| sections::of_line(&text, m.line)).flatten();
            if let Some(s) = &section {
                bound.entry(s.clone()).or_insert_with(|| verify::section_hash(bytes.to_vec(), s));
            }
            marks.push(noted(m, section));
        }
        Notes { marks, sections: bound.into_iter().collect() }
    }
}

/// How the name of a file says to read it: the same content may hold marks under one name and none
/// under another.
fn reading(name: &str) -> char {
    if crate::is_spec_name(name) {
        'f'
    } else if sections::is_markdown(name) {
        'm'
    } else {
        'o'
    }
}

/// Reads a file: its content's id and what it holds. A binary file and one too large to hold marks
/// are not read whole and have no id here.
pub(crate) fn examine(root: &Path, name: &str) -> (Option<String>, Facts) {
    let read = || -> std::io::Result<(Option<String>, Facts)> {
        let mut file = std::fs::File::open(root.join(name))?;
        let size = file.metadata()?.len();
        let unread = Facts { size, ..Facts::default() };
        if size > 2 * MARKABLE as u64 {
            return Ok((None, unread));
        }
        let mut bytes = vec![];
        std::io::Read::by_ref(&mut file).take(folder::SNIFF as u64).read_to_end(&mut bytes)?;
        if folder::is_binary(&bytes) {
            return Ok((None, unread));
        }
        file.read_to_end(&mut bytes)?;
        Ok((Some(blob::id(&bytes)), Facts::of(name, bytes)))
    };
    read().unwrap_or_default()
}

/// A git work tree, as the root sits in it.
pub(crate) struct Repo {
    root: PathBuf,
    /// The root's path in the work tree, `""` or ending in `/`.
    pub prefix: String,
    /// The git folder of this worktree.
    pub dir: PathBuf,
    /// Where every worktree of the clone keeps what Probata caches.
    pub cache: PathBuf,
    index: PathBuf,
}

/// A file git tracks.
pub(crate) struct Tracked {
    pub path: String,
    /// The id of its content, when git compares the file on disk with it: a regular file, not
    /// marked to be left alone and not in conflict.
    pub id: Option<String>,
    /// Another repository, whose files this one does not know.
    pub repository: bool,
}

impl Repo {
    pub fn open(root: &Path) -> Option<Repo> {
        let out = Command::new("git").arg("-C").arg(root).args(["rev-parse", "--is-inside-work-tree", "--absolute-git-dir", "--git-common-dir", "--show-prefix", "--git-path", "index"])
            .stdin(Stdio::null()).output().ok().filter(|out| out.status.success())?;
        let said = String::from_utf8(out.stdout).ok()?;
        let ["true", dir, common, prefix, index] = said.lines().collect::<Vec<_>>()[..] else { return None };
        Some(Repo { root: root.to_path_buf(), prefix: prefix.into(), dir: dir.into(), cache: root.join(common).join("probata/cache"), index: root.join(index) })
    }

    /// What identifies the index: its length and the digest git ends it with, or the digest of all of
    /// it when git leaves that out.
    pub fn index_id(&self) -> Option<String> {
        let mut file = match std::fs::File::open(&self.index) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some("none".into()),
            opened => opened.ok()?,
        };
        let length = file.metadata().ok()?.len();
        let mut end = [0; 20];
        file.seek(std::io::SeekFrom::Start(length.checked_sub(20)?)).ok()?;
        file.read_exact(&mut end).ok()?;
        if end != [0; 20] {
            return Some(format!("{length}-{}", end.map(|b| format!("{b:02x}")).concat()));
        }
        Some(blake3::hash(&std::fs::read(&self.index).ok()?).to_hex().to_string())
    }

    /// The names git prints, each ended by a NUL byte; none when it fails or one is not UTF-8.
    fn names(&self, args: &[&str]) -> Option<Vec<String>> {
        let out = Command::new("git").arg("-C").arg(&self.root).args(args).env("GIT_OPTIONAL_LOCKS", "0").stdin(Stdio::null()).output().ok()?;
        let said = String::from_utf8(out.stdout).ok().filter(|_| out.status.success())?;
        Some(said.split_terminator('\0').map(str::to_string).collect())
    }

    pub fn tracked(&self) -> Option<Vec<Tracked>> {
        self.names(&["ls-files", "-z", "-s", "-v"])?.into_iter().map(|record| {
            let (about, path) = record.split_once('\t')?;
            let [tag, mode, id, stage] = about.split(' ').collect::<Vec<_>>()[..] else { return None };
            let compared = tag == "H" && mode.starts_with("100") && stage == "0" && id.len() == 40;
            Some(Tracked { path: path.into(), id: compared.then(|| id.to_string()), repository: mode == "160000" })
        }).collect()
    }

    /// The tracked files that are not on disk as the index has them.
    pub fn changed(&self) -> Option<HashSet<String>> {
        Some(self.names(&["diff-files", "-z", "--name-only", "--relative", "--no-renames", "--ignore-submodules=all"])?.into_iter().collect())
    }

    /// The files git does not track and no `.gitignore` of the project ignores, an ignore file always
    /// among them. What only this machine ignores is here, since it counts, and so are names written
    /// as the disk has them.
    pub fn untracked(&self) -> Option<Vec<String>> {
        self.names(&["-c", "core.ignorecase=false", "-c", "core.precomposeunicode=false", "ls-files", "-z", "-o",
            "--exclude-per-directory=.gitignore", "-x", "!.gitignore", "-x", "!.probataignore"])
    }
}

/// A work tree as git knew it when its files were listed.
pub(crate) struct Tree {
    pub repo: Repo,
    pub index: String,
    pub tracked: Vec<Tracked>,
    /// The files that are on disk as the index has them, with the id of their content.
    clean: HashMap<String, String>,
}

impl Tree {
    pub fn is_clean(&self, file: &str) -> bool {
        self.clean.contains_key(file)
    }

    fn of(root: &Path) -> Option<Tree> {
        let repo = Repo::open(root)?;
        let index = repo.index_id()?;
        let (tracked, changed) = std::thread::scope(|s| {
            let changed = s.spawn(|| repo.changed());
            (repo.tracked(), changed.join().ok().flatten())
        });
        let (tracked, changed) = (tracked?, changed?);
        // The two answers are of one index only if nobody wrote it meanwhile.
        if repo.index_id()? != index {
            return None;
        }
        let clean = tracked.iter().filter(|t| !changed.contains(&t.path)).filter_map(|t| Some((t.path.clone(), t.id.clone()?))).collect();
        Some(Tree { repo, index, tracked, clean })
    }
}

/// What this clone read before, by how it was read and the id of the content.
#[derive(Default)]
struct Annotations {
    kept: HashMap<String, Arc<Facts>>,
    lines: usize,
}

fn line_of(key: &str, facts: &Facts) -> Option<String> {
    let notes = if facts.notes.marks.is_empty() { String::new() } else { serde_json::to_string(&facts.notes).ok()? };
    let rest = format!("{key} {} {} {notes}", facts.size, facts.hash.as_ref()?);
    Some(format!("{} {rest}\n", check(&rest)))
}

fn check(rest: &str) -> String {
    blake3::hash(rest.as_bytes()).to_hex()[..16].to_string()
}

fn facts_in(line: &str) -> Option<(String, Arc<Facts>)> {
    let (sum, rest) = line.split_once(' ')?;
    if check(rest) != sum {
        return None;
    }
    let [key, size, hash, notes] = rest.splitn(4, ' ').collect::<Vec<_>>()[..] else { return None };
    let notes = if notes.is_empty() { Notes::default() } else { serde_json::from_str(notes).ok()? };
    Some((key.into(), Arc::new(Facts { size: size.parse().ok()?, hash: Some(hash.into()), notes })))
}

impl Annotations {
    fn file(repo: &Repo) -> PathBuf {
        repo.cache.join(format!("annotations-{FORMAT}-{}.txt", env!("CARGO_PKG_VERSION")))
    }

    fn load(repo: &Repo) -> Annotations {
        let bytes = std::fs::read(Annotations::file(repo)).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        Annotations { lines: lines.len(), kept: crate::parallel::map(&lines, |l| facts_in(l)).into_iter().flatten().collect() }
    }

    /// Keeps what was read of `files`. What cannot be written is read again the next time.
    fn keep(&self, repo: &Repo, files: &[String], reads: &[Read]) {
        let mut new = BTreeMap::new();
        for (name, read) in files.iter().zip(reads).filter(|(_, r)| r.fresh) {
            let key = format!("{}{}", reading(name), read.id);
            if !self.kept.contains_key(&key) {
                new.entry(key).or_insert(&read.facts);
            }
        }
        if new.is_empty() {
            return;
        }
        let path = Annotations::file(repo);
        let text: String = new.iter().filter_map(|(key, facts)| line_of(key, facts)).collect();
        if self.lines > 4 * files.len() + SPARE {
            let mut all: BTreeMap<String, &Arc<Facts>> = files.iter().zip(reads).map(|(name, r)| (format!("{}{}", reading(name), r.id), &r.facts)).collect();
            all.extend(new);
            let _ = crate::ledger::write_file_text(&path, &all.iter().filter_map(|(key, facts)| line_of(key, facts)).collect::<String>());
            return;
        }
        let _ = std::fs::create_dir_all(&repo.cache).and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(&path)).and_then(|mut f| {
            // A line another process was cut short in ends here, not in the first of these.
            f.write_all(format!("\n{text}").as_bytes())
        });
    }
}

/// A file as it was found.
pub(crate) struct Read {
    /// The id of its content; empty when it was not read whole and git does not say.
    pub id: String,
    /// Whether git says when it changes: its content is the one the index has.
    pub clean: bool,
    pub facts: Arc<Facts>,
    /// Read from disk now, whole.
    fresh: bool,
}

/// The files that count under a root, in byte order, and what each holds.
pub(crate) struct Survey {
    pub files: Vec<String>,
    pub reads: Vec<Read>,
    /// The git work tree, when the root is in one that says what changed.
    pub tree: Option<Tree>,
}

impl Survey {
    pub fn hash(&self, file: &str) -> Option<String> {
        let (name, section) = sections::split(file);
        let facts = &self.reads[self.files.binary_search_by(|f| f.as_str().cmp(name)).ok()?].facts;
        match section {
            None => facts.hash.clone(),
            Some(s) => facts.notes.sections.iter().find(|(name, _)| name == s).map(|(_, hash)| hash.clone()),
        }
    }

    pub fn marks(&self) -> impl Iterator<Item = (&str, &Noted)> {
        self.files.iter().zip(&self.reads).flat_map(|(f, r)| r.facts.notes.marks.iter().map(move |m| (f.as_str(), m)))
    }
}

fn look(root: &Path, name: &str, tree: Option<&Tree>, known: &Annotations) -> Read {
    let expected = tree.and_then(|t| t.clean.get(name));
    if let Some(id) = expected {
        // A filter of git can give a file on disk other bytes than the content its index names.
        if let Some(facts) = known.kept.get(&format!("{}{id}", reading(name))).filter(|f| size(root, name) == Some(f.size)) {
            return Read { id: id.clone(), clean: true, facts: facts.clone(), fresh: false };
        }
    }
    let (id, facts) = examine(root, name);
    let facts = Arc::new(facts);
    match id {
        Some(id) => Read { clean: Some(&id) == expected, id, facts, fresh: true },
        None => Read { clean: expected.is_some(), id: expected.cloned().unwrap_or_default(), facts, fresh: false },
    }
}

pub(crate) fn size(root: &Path, name: &str) -> Option<u64> {
    std::fs::symlink_metadata(root.join(name)).ok().filter(|m| m.is_file()).map(|m| m.len())
}

pub(crate) fn of(root: &Path) -> Result<Survey, String> {
    std::thread::scope(|s| {
        let tree = s.spawn(|| {
            let tree = Tree::of(root)?;
            let known = Annotations::load(&tree.repo);
            Some((tree, known))
        });
        let files = folder::files(root)?;
        crate::timing::mark("counted files");
        let (tree, known) = tree.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)).unzip();
        let known = known.unwrap_or_default();
        crate::timing::mark("what git and the cache know");
        let reads = crate::parallel::map(&files, |f| look(root, f, tree.as_ref(), &known));
        if let Some(tree) = &tree {
            known.keep(&tree.repo, &files, &reads);
        }
        Ok(Survey { files, reads, tree })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verify::tests::{repo, stage};

    const CODE: &str = concat!("// ", "implements: shop\nfn code() {}\n");

    fn project(name: &str) -> PathBuf {
        let root = repo(name, &[("src/a.rs", CODE), ("src/b.rs", "fn b() {}\n"), ("docs/a.md", concat!("# One\n\n<!-- ", "implements: shop/hold -->\n\n# Two\n"))]);
        stage(&root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "files"]);
        root
    }

    fn cache(root: &Path) -> PathBuf {
        Annotations::file(&Repo::open(root).unwrap())
    }

    fn fresh(survey: &Survey) -> Vec<&str> {
        survey.files.iter().zip(&survey.reads).filter(|(_, r)| r.fresh).map(|(f, _)| f.as_str()).collect()
    }

    /// The survey is what reading every file gives.
    fn exact(root: &Path, survey: &Survey) {
        assert_eq!(survey.files, folder::files(root).unwrap());
        for (f, r) in survey.files.iter().zip(&survey.reads) {
            assert_eq!(*r.facts, examine(root, f).1, "{f}");
        }
    }

    // spec: runtime/validation-reads-only-what-changed/a-file-read-once-is-not-read-again [unit]
    #[test]
    fn only_a_file_whose_content_is_new_is_read() {
        let root = project("survey-reads");
        assert_eq!(fresh(&of(&root).unwrap()), ["docs/a.md", "src/a.rs", "src/b.rs"]);
        let again = of(&root).unwrap();
        assert!(fresh(&again).is_empty(), "{:?}", fresh(&again));
        exact(&root, &again);
        assert_eq!(again.hash("docs/a.md#One"), Some(verify::section_hash(std::fs::read(root.join("docs/a.md")).unwrap(), "One")));
        std::fs::write(root.join("src/b.rs"), CODE).unwrap();
        std::fs::write(root.join("src/c.rs"), CODE).unwrap();
        let changed = of(&root).unwrap();
        assert_eq!(fresh(&changed), ["src/b.rs", "src/c.rs"]);
        exact(&root, &changed);
        let other = root.with_extension("worktree");
        stage(&root, &["worktree", "add", "-q", "--detach", other.to_str().unwrap()]);
        let elsewhere = of(&other).unwrap();
        assert!(fresh(&elsewhere).is_empty(), "a new worktree reads what the clone never read: {:?}", fresh(&elsewhere));
        exact(&other, &elsewhere);
        let _ = std::fs::remove_dir_all(&other);
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: runtime/validation-reads-only-what-changed/a-damaged-cache-changes-no-answer [unit]
    #[test]
    fn a_line_altered_or_cut_short_is_not_believed() {
        let root = project("survey-damaged");
        of(&root).unwrap();
        let whole = std::fs::read_to_string(cache(&root)).unwrap();
        assert!(whole.contains("shop"), "{whole}");
        for damaged in [whole.replace("shop", "slop"), whole[..whole.len() - 5].to_string(), "\u{0}garbage\n\n".into(), String::new()] {
            std::fs::write(cache(&root), damaged).unwrap();
            let survey = of(&root).unwrap();
            assert!(!fresh(&survey).is_empty());
            exact(&root, &survey);
            assert!(fresh(&of(&root).unwrap()).is_empty(), "what was read again is kept again");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: runtime/validation-reads-only-what-changed/a-damaged-cache-changes-no-answer [unit]
    #[test]
    fn a_file_git_is_told_to_leave_alone_is_read() {
        let root = project("survey-assumed");
        of(&root).unwrap();
        stage(&root, &["update-index", "--assume-unchanged", "src/a.rs"]);
        std::fs::write(root.join("src/a.rs"), "fn other() {}\n").unwrap();
        let survey = of(&root).unwrap();
        assert_eq!(fresh(&survey), ["src/a.rs"]);
        exact(&root, &survey);
        let _ = std::fs::remove_dir_all(&root);
    }

    // spec: runtime/validation-reads-only-what-changed/a-damaged-cache-changes-no-answer [unit]
    #[test]
    fn a_file_git_converts_is_not_taken_for_its_content_in_the_index() {
        let root = project("survey-converted");
        of(&root).unwrap();
        stage(&root, &["config", "filter.add.clean", "grep -v added"]);
        stage(&root, &["config", "filter.add.smudge", "cat; echo 'fn added() {}'"]);
        std::fs::write(root.join(".gitattributes"), "src/a.rs filter=add\n").unwrap();
        std::fs::remove_file(root.join("src/a.rs")).unwrap();
        stage(&root, &["checkout", "src/a.rs"]);
        assert_ne!(std::fs::read_to_string(root.join("src/a.rs")).unwrap(), CODE);
        let survey = of(&root).unwrap();
        exact(&root, &survey);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_outside_git_is_read_whole() {
        let tree = folder::tests::Tree::new("survey-plain", &[("src/a.rs", CODE)]);
        let survey = of(&tree.0).unwrap();
        exact(&tree.0, &survey);
    }
}
