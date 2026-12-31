// implements: runtime
//! The files that count under a root at a commit, and what each holds: what `super::of` would find with
//! the commit checked out. Nothing is checked out. A file the work tree has as the commit does is the one
//! found there, one this clone read before is in the cache, and only the others are read from git.

use std::collections::BTreeSet;

use super::*;
use crate::changes;
use crate::snapshot::is_ignore_file;

const LINK: &str = "120000";
const REPOSITORY: &str = "160000";
/// How many links in a row are followed.
const HOPS: usize = 8;

/// An entry of a commit's tree.
struct Held {
    mode: String,
    id: String,
}

/// Where the content of a file is.
enum Source {
    /// In the work tree, as the commit has it.
    Disk,
    /// In git, under the path it has in the commit: another one for a link.
    Git { id: String, path: String },
}

pub(crate) struct Past {
    pub survey: Survey,
    root: PathBuf,
    on_disk: HashSet<String>,
}

impl Past {
    pub fn hash(&self, file: &str) -> Option<String> {
        let on_disk = || self.on_disk.contains(sections::split(file).0).then(|| verify::file_hash(&self.root, file));
        self.survey.hash(file).or_else(on_disk)
    }
}

/// The files of `commit` below the root, by their path from it.
fn held(repo: &Repo, commit: &str) -> Result<BTreeMap<String, Held>, String> {
    let mut args = vec!["ls-tree", "-r", "-z", "--full-tree", commit];
    if !repo.prefix.is_empty() {
        args.extend(["--", repo.prefix.as_str()]);
    }
    let said = String::from_utf8(changes::git(&repo.root, &args, None)?).map_err(|_| "the commit has a name that is not valid UTF-8")?;
    let mut held = BTreeMap::new();
    for record in said.split_terminator('\0') {
        let entry = record.split_once('\t').and_then(|(about, path)| Some((about.split(' ').collect::<Vec<_>>(), path.strip_prefix(&repo.prefix)?)));
        let Some((about, path)) = entry else { return Err(format!("git ls-tree: `{record}`")) };
        let [mode, _, id] = about[..] else { return Err(format!("git ls-tree: `{record}`")) };
        // What git was sent may hold any name, and some of these are written below a folder.
        if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Err(format!("`{path}` is not the path of a file"));
        }
        held.insert(path.to_string(), Held { mode: mode.into(), id: id.into() });
    }
    Ok(held)
}

/// The bytes of each blob, with one git process.
fn blobs(repo: &Repo, ids: BTreeSet<String>) -> Result<HashMap<String, Vec<u8>>, String> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let request: String = ids.iter().map(|id| format!("{id}\n")).collect();
    let texts = changes::split_batch(&changes::git(&repo.root, &["cat-file", "--batch"], Some(request.as_bytes()))?)?;
    if texts.len() != ids.len() {
        return Err("git cat-file gave fewer files than asked for".into());
    }
    Ok(ids.into_iter().zip(texts).collect())
}

/// Which of `paths` git writes to disk with other bytes than it keeps, line ends aside.
fn converted(repo: &Repo, paths: &BTreeSet<&str>) -> Result<HashSet<String>, String> {
    if paths.is_empty() {
        return Ok(HashSet::new());
    }
    let request: String = paths.iter().map(|p| format!("{p}\0")).collect();
    let said = changes::git(&repo.root, &["check-attr", "-z", "--stdin", "filter", "working-tree-encoding", "ident"], Some(request.as_bytes()))?;
    let said = String::from_utf8(said).map_err(|e| e.to_string())?;
    let words: Vec<&str> = said.split_terminator('\0').collect();
    Ok(words.chunks_exact(3).filter(|w| !matches!(w[2], "unspecified" | "unset")).map(|w| w[0].to_string()).collect())
}

/// The file a link leads to, when the commit has it.
fn target(held: &BTreeMap<String, Held>, texts: &HashMap<String, Vec<u8>>, link: &str) -> Option<String> {
    let mut at = link.to_string();
    for _ in 0..HOPS {
        let file = held.get(&at)?;
        if file.mode != LINK {
            return (file.mode != REPOSITORY).then_some(at);
        }
        let to = std::str::from_utf8(texts.get(&file.id)?).ok().filter(|to| !to.starts_with('/'))?;
        let mut parts: Vec<&str> = at.split('/').collect();
        parts.pop();
        for part in to.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                name => parts.push(name),
            }
        }
        let next = parts.join("/");
        at = next;
    }
    None
}

/// Whether the contents of a file say something on their own to who reads the folder: an ignore file or the
/// manifest of an extension.
fn is_read_there(path: &str) -> bool {
    is_ignore_file(path) || (path.starts_with("extensions/") && path.ends_with("/extension.json"))
}

/// The survey of `root` at `commit`. `scratch`, a new folder, is left with the ignore files and the
/// extensions of the commit, as `methods::package` reads them.
pub(crate) fn at(root: &Path, commit: &str, scratch: &Path) -> Result<Past, String> {
    let now = super::of(root)?;
    let tree = now.tree.as_ref().ok_or("git does not say what the work tree holds")?;
    let repo = &tree.repo;
    let here = |path: &str| now.files.binary_search_by(|f| f.as_str().cmp(path)).ok();
    let held = held(repo, commit)?;

    let links = blobs(repo, held.values().filter(|h| h.mode == LINK).map(|h| h.id.clone()).collect())?;
    let pinned: HashMap<&str, &str> = tree.tracked.iter().filter_map(|t| Some((t.path.as_str(), t.repository.as_deref()?))).collect();
    let mut found: BTreeMap<String, Source> = BTreeMap::new();
    for (path, h) in &held {
        match h.mode.as_str() {
            REPOSITORY => {
                if pinned.get(path.as_str()) != Some(&h.id.as_str()) {
                    return Err(format!("`{path}` is another repository, at another commit than here"));
                }
                let below = format!("{path}/");
                found.extend(now.files.iter().filter(|f| f.starts_with(&below)).map(|f| (f.clone(), Source::Disk)));
            }
            LINK => match target(&held, &links, path) {
                Some(end) => {
                    found.insert(path.clone(), Source::Git { id: held[&end].id.clone(), path: end });
                }
                None if here(path).is_some() => {
                    found.insert(path.clone(), Source::Disk);
                }
                None => {}
            },
            _ if tree.clean.get(path) == Some(&h.id) && here(path).is_some() => {
                found.insert(path.clone(), Source::Disk);
            }
            _ => {
                found.insert(path.clone(), Source::Git { id: h.id.clone(), path: path.clone() });
            }
        }
    }

    let ignoring: BTreeSet<&str> = held.keys().map(String::as_str).filter(|f| is_ignore_file(f)).collect();
    let ignoring_now: BTreeSet<&str> = now.files.iter().chain(tree.tracked.iter().map(|t| &t.path)).map(String::as_str).filter(|f| is_ignore_file(f)).collect();
    let same_rules = ignoring == ignoring_now && ignoring.iter().all(|f| tree.clean.get(*f) == Some(&held[*f].id));
    // Every other file is put in the folder, empty, for the walk to say whether it counts.
    let counts = |path: &str| (same_rules && here(path).is_some()) || !held.contains_key(path);
    let id_of = |path: &str| match &found[path] {
        Source::Git { id, .. } => id.clone(),
        Source::Disk => held[path].id.clone(),
    };
    let placed: Vec<&String> = found.keys().filter(|p| held.contains_key(*p) && (!counts(p) || is_ignore_file(p) || p.starts_with("extensions/"))).collect();
    let texts = blobs(repo, placed.iter().filter(|p| is_read_there(p)).map(|p| id_of(p)).collect())?;
    std::fs::create_dir_all(scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    for path in placed {
        let to = scratch.join(path);
        let text = if is_read_there(path) { texts[&id_of(path)].as_slice() } else { &[] };
        std::fs::create_dir_all(to.parent().unwrap()).and_then(|()| std::fs::write(&to, text)).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let walked: HashSet<String> = folder::files(scratch)?.into_iter().collect();
    let found: Vec<(String, Source)> = found.into_iter().filter(|(path, _)| counts(path) || walked.contains(path)).collect();

    let known = Annotations::load(repo);
    let kept = |file: &str, id: &str| known.kept.get(&format!("{}{id}", reading(file))).cloned();
    let unread: Vec<(&str, &str)> = found.iter().filter_map(|(file, source)| match source {
        Source::Git { id, path } if kept(file, id).is_none() => Some((id.as_str(), path.as_str())),
        _ => None,
    }).collect();
    let converted = converted(repo, &unread.iter().map(|(_, path)| *path).collect())?;
    let contents = blobs(repo, unread.iter().filter(|(_, path)| !converted.contains(*path)).map(|(id, _)| id.to_string()).collect())?;
    let top = root.join("../".repeat(repo.prefix.matches('/').count()));
    let reads = crate::parallel::map(&found, |(file, source)| -> Result<Read, String> {
        let (id, path) = match source {
            Source::Disk => {
                let read = &now.reads[here(file).ok_or("a file of the work tree is gone")?];
                return Ok(Read { id: read.id.clone(), clean: false, facts: read.facts.clone(), fresh: false });
            }
            Source::Git { id, path } => (id, path),
        };
        if !converted.contains(path) {
            if let Some(facts) = kept(file, id) {
                return Ok(Read { id: id.clone(), clean: false, facts, fresh: false });
            }
        }
        let bytes = if converted.contains(path) {
            changes::git(&top, &["cat-file", "--filters", &format!("--path={}{path}", repo.prefix), id], None)?
        } else {
            contents[id].clone()
        };
        // The cache holds what `examine` reads whole.
        let fresh = bytes.len() <= 2 * MARKABLE && !folder::is_binary(&bytes);
        Ok(Read { id: blob::id(&bytes), clean: false, facts: Arc::new(Facts::of(file, bytes)), fresh })
    }).into_iter().collect::<Result<Vec<_>, _>>()?;

    let on_disk = found.iter().filter(|(_, source)| matches!(source, Source::Disk)).map(|(file, _)| file.clone()).collect();
    let files: Vec<String> = found.into_iter().map(|(file, _)| file).collect();
    known.keep(repo, &files, &reads);
    Ok(Past { survey: Survey { files, reads, tree: None }, root: root.to_path_buf(), on_disk })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verify::tests::{repo, stage};

    fn commit(root: &Path) -> String {
        stage(root, &["add", "-A"]);
        stage(root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "files"]);
        String::from_utf8(changes::git(root, &["rev-parse", "HEAD"], None).unwrap()).unwrap().trim().into()
    }

    /// Every file with its hash and marks.
    fn seen(files: &[String], hash: impl Fn(&str) -> Option<String>, reads: &[Read]) -> Vec<(String, String, Vec<Noted>)> {
        files.iter().zip(reads).map(|(f, r)| (f.clone(), hash(f).unwrap(), r.facts.notes.marks.clone())).collect()
    }

    // spec: runtime/a-merge-is-validated-before-it-happens/what-two-branches-cross-is-pending-in-their-merge
    #[test]
    fn a_commit_is_read_as_it_was_on_disk_without_touching_the_work_tree() {
        for below in ["", "apps/shop"] {
            let code = concat!("// ", "implements: shop\nfn code() {}\n");
            let files = [
                ("src/same.rs", code), ("src/edited.rs", code), ("src/gone.rs", code), ("src/ignored-later.rs", code),
                (".gitignore", "*.log\n"), ("kept.log", "tracked, and ignored\n"), ("data/same.bin", "\0a"), ("data/edited.bin", "\0b"),
                ("extensions/tool/extension.json", "{}\n"), ("extensions/tool/run", "#!/bin/sh\n"),
            ].map(|(path, text)| (if below.is_empty() { path.to_string() } else { format!("{below}/{path}") }, text));
            let top = repo(&format!("survey-commit-{}", below.len()), &files.iter().map(|(p, t)| (p.as_str(), *t)).collect::<Vec<_>>());
            let root = top.join(below);
            std::os::unix::fs::symlink("edited.rs", root.join("src/link.rs")).unwrap();
            stage(&top, &["add", "-f", "-A", "."]);
            let before = commit(&top);
            let was = super::super::of(&root).unwrap();
            let was = seen(&was.files, |f| Some(verify::file_hash(&root, f)), &was.reads);
            assert!(was.iter().any(|(f, _, marks)| f == "src/link.rs" && marks.len() == 1), "{was:?}");

            for (path, text) in [("src/edited.rs", "fn other() {}\n"), ("data/edited.bin", "\0c"), (".gitignore", "src/ignored-later.rs\n"), ("src/new.rs", code)] {
                std::fs::write(root.join(path), text).unwrap();
            }
            std::fs::remove_file(root.join("src/gone.rs")).unwrap();
            commit(&top);
            std::fs::write(root.join("src/new.rs"), "fn unsaved() {}\n").unwrap();
            let now = folder::files(&root).unwrap();
            let counts = |files: &[String], file: &str| files.iter().any(|f| f == file);
            let before_files: Vec<String> = was.iter().map(|(f, _, _)| f.clone()).collect();
            // Each set of ignore files leaves out a file the other counts.
            assert_eq!((counts(&before_files, "kept.log"), counts(&now, "kept.log")), (false, true));
            assert_eq!((counts(&before_files, "src/ignored-later.rs"), counts(&now, "src/ignored-later.rs")), (true, false));
            let status = changes::git(&top, &["status", "--porcelain"], None).unwrap();

            // From git the first time, and what it reads from the cache the second.
            for _ in 0..2 {
                let scratch = top.join(".git/scratch");
                let past = at(&root, &before, &scratch).unwrap();
                assert_eq!(seen(&past.survey.files, |f| past.hash(f), &past.survey.reads), was);
                assert!(scratch.join("extensions/tool/run").is_file());
                std::fs::remove_dir_all(&scratch).unwrap();
            }
            assert_eq!(changes::git(&top, &["status", "--porcelain"], None).unwrap(), status);
            let _ = std::fs::remove_dir_all(&top);
        }
    }
}
