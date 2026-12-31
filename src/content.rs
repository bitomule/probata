// implements: ledger
//! The content a complete run passes at. In a git work tree it is the tree git would give the project's folder
//! if everything in it were committed now, so the commit made of it, on any branch, has the same. Elsewhere
//! it is a digest of the files that count.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::folder;
use crate::survey::Repo;

/// The content of the folder `root` as it is on disk. Writes nothing in the project nor in its git folder.
pub(crate) fn of(root: &Path) -> Result<String, String> {
    match Repo::open(root) {
        Some(repo) => of_work_tree(root, &repo),
        None => digest(root, &folder::files(root)?),
    }
}

/// The content of the project at `prefix` of the work tree (`""` or ending in `/`) in a commit.
pub(crate) fn at(root: &Path, commit: &str, prefix: &str) -> Result<String, String> {
    said(root, &["rev-parse", "--verify", "--quiet", &format!("{commit}:{}", prefix.trim_end_matches('/'))], &[])
}

fn said(root: &Path, args: &[&str], env: &[(&str, &Path)]) -> Result<String, String> {
    let mut git = Command::new("git");
    git.arg("-C").arg(root).args(args).env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C").stdin(Stdio::null());
    env.iter().for_each(|(name, value)| {
        git.env(name, value);
    });
    let out = git.output().map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn of_work_tree(root: &Path, repo: &Repo) -> Result<String, String> {
    // Each is a process of its own, so they run at once.
    let (status, head, objects) = std::thread::scope(|s| {
        let head = s.spawn(|| at(root, "HEAD", &repo.prefix));
        let objects = s.spawn(|| said(root, &["rev-parse", "--path-format=absolute", "--git-path", "objects"], &[]));
        let status = said(root, &["status", "--porcelain=v2", "-z", "--untracked-files=normal", "--ignore-submodules=none", "--no-renames", "--", "."], &[]);
        (status, head.join().expect("git was asked"), objects.join().expect("git was asked"))
    });
    let status = status?;
    let (tree, unborn) = match head {
        Ok(tree) if status.is_empty() => (tree, vec![]),
        _ => written(root, repo, &objects?)?,
    };
    // A tree names the commit of another repository inside, not what changed there since.
    let mut edited: Vec<&str> = status.split_terminator('\0').filter_map(|record| {
        let fields: Vec<&str> = record.splitn(9, ' ').collect();
        let sub = fields.get(2).filter(|_| fields[0] == "1")?;
        (sub.starts_with('S') && sub.contains(['M', 'U'])).then(|| fields.get(8).copied()).flatten()
    }).filter_map(|path| path.strip_prefix(&repo.prefix)).collect();
    edited.extend(unborn.iter().map(String::as_str));
    if edited.is_empty() {
        return Ok(tree);
    }
    let inside: Vec<String> = folder::files(root)?.into_iter().filter(|f| edited.iter().any(|e| f.strip_prefix(e).is_some_and(|rest| rest.starts_with('/')))).collect();
    if inside.is_empty() { Ok(tree) } else { Ok(hash(&[tree, digest(root, &inside)?])) }
}

/// A folder removed when it goes out of scope.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The tree of the folder with everything added, made with an index and objects of its own, and the
/// repositories inside without a commit, which no tree can name.
fn written(root: &Path, repo: &Repo, shared: &str) -> Result<(String, Vec<String>), String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let scratch = Scratch(repo.dir.join(format!("probata-content-{}-{next}", std::process::id())));
    let failed = |e: std::io::Error| format!("{}: {e}", scratch.0.display());
    let (index, objects) = (scratch.0.join("index"), scratch.0.join("objects"));
    std::fs::create_dir_all(&objects).map_err(failed)?;
    if repo.index.exists() {
        std::fs::copy(&repo.index, &index).map_err(failed)?;
    }
    let env = [("GIT_INDEX_FILE", index.as_path()), ("GIT_OBJECT_DIRECTORY", objects.as_path()), ("GIT_ALTERNATE_OBJECT_DIRECTORIES", Path::new(shared))];
    let mut unborn = vec![];
    if let Err(error) = said(root, &["-c", "advice.addEmbeddedRepo=false", "add", "-A", "--ignore-errors", "--", "."], &env) {
        let left = said(root, &["ls-files", "--others", "--exclude-standard", "-z", "--", "."], &env)?;
        unborn = left.split_terminator('\0').map(|path| path.strip_suffix('/').map(str::to_string)).collect::<Option<Vec<_>>>().unwrap_or_default();
        if unborn.is_empty() {
            return Err(error);
        }
    }
    let prefix = format!("--prefix={}", repo.prefix);
    let mut args = vec!["write-tree"];
    if !repo.prefix.is_empty() {
        args.push(&prefix);
    }
    Ok((said(root, &args, &env)?, unborn))
}

fn digest(root: &Path, files: &[String]) -> Result<String, String> {
    let parts = crate::parallel::map(files, |f| {
        folder::read(root, f).map(|bytes| format!("{f}\0{}", blake3::hash(&bytes).to_hex())).map_err(|e| format!("{f}: {e}"))
    }).into_iter().collect::<Result<Vec<_>, _>>()?;
    Ok(hash(&parts))
}

fn hash(parts: &[String]) -> String {
    blake3::hash(parts.join("\n").as_bytes()).to_hex()[..40].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verify::tests::{repo, stage};

    fn commit(root: &Path, message: &str) {
        stage(root, &["add", "-A"]);
        stage(root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "--allow-empty", "-m", message]);
    }

    // spec: ledger/a-complete-run-keeps-one-line
    #[test]
    fn the_content_is_the_tree_the_commit_of_it_has_whatever_the_branch_or_the_message() {
        for below in ["", "apps/shop"] {
            let file = |name: &str| if below.is_empty() { name.to_string() } else { format!("{below}/{name}") };
            let top = repo(&format!("content-{}", below.len()), &[(&file("a.txt"), "a\n"), (&file(".gitignore"), "*.log\n")]);
            let root = top.join(below);
            let unborn = of(&root).unwrap();
            commit(&top, "one");
            assert_eq!(of(&root).unwrap(), unborn, "nothing changed but a commit");
            std::fs::write(root.join("a.txt"), "b\n").unwrap();
            std::fs::write(root.join("new.txt"), "new\n").unwrap();
            std::fs::write(root.join("run.log"), "left out\n").unwrap();
            let before = said(&top, &["status", "--porcelain"], &[]).unwrap();
            let edited = of(&root).unwrap();
            assert_ne!(edited, unborn);
            assert_eq!(said(&top, &["status", "--porcelain"], &[]).unwrap(), before, "the index is as it was");
            assert!(said(&top, &["cat-file", "-e", &edited], &[]).is_err(), "no object is left in the repository");
            stage(&top, &["checkout", "-q", "-b", "other"]);
            commit(&top, "two");
            assert_eq!(of(&root).unwrap(), edited);
            commit(&top, "the same again");
            assert_eq!(of(&root).unwrap(), edited);
            assert_eq!(at(&root, "HEAD", &Repo::open(&root).unwrap().prefix).unwrap(), edited);
            if !below.is_empty() {
                std::fs::write(top.join("elsewhere.txt"), "x\n").unwrap();
                assert_eq!(of(&root).unwrap(), edited, "a file outside the project's folder is not in it");
            }
            let _ = std::fs::remove_dir_all(&top);
        }
    }

    // spec: ledger/a-complete-run-keeps-one-line
    #[test]
    fn a_change_inside_another_repository_is_another_content() {
        let top = repo("content-inside", &[("a.txt", "a\n")]);
        let inner = top.join("lib");
        std::fs::create_dir_all(&inner).unwrap();
        stage(&inner, &["init", "-q"]);
        std::fs::write(inner.join("b.txt"), "b\n").unwrap();
        commit(&inner, "inner");
        commit(&top, "outer");
        let before = of(&top).unwrap();
        std::fs::write(inner.join("b.txt"), "c\n").unwrap();
        assert_ne!(of(&top).unwrap(), before);
        std::fs::write(inner.join("b.txt"), "b\n").unwrap();
        assert_eq!(of(&top).unwrap(), before);

        let unborn = top.join("vendor/new");
        std::fs::create_dir_all(&unborn).unwrap();
        stage(&unborn, &["init", "-q"]);
        std::fs::write(unborn.join("c.txt"), "c\n").unwrap();
        let without_commit = of(&top).unwrap();
        assert_ne!(without_commit, before);
        std::fs::write(unborn.join("c.txt"), "d\n").unwrap();
        assert_ne!(of(&top).unwrap(), without_commit);
        let _ = std::fs::remove_dir_all(&top);
    }

    // spec: ledger/a-complete-run-keeps-one-line
    #[test]
    fn outside_git_the_content_is_a_digest_of_the_files_that_count() {
        let tree = folder::tests::Tree::new("content-folder", &[]);
        let put = |name: &str, text: &str| tree.put(name, text.as_bytes());
        put("a.txt", "a\n");
        put(".gitignore", "*.log\n");
        // The test's own folder may be in a git work tree.
        let content = || digest(&tree.0, &folder::files(&tree.0).unwrap()).unwrap();
        let before = content();
        put("run.log", "x\n");
        assert_eq!(content(), before);
        put("a.txt", "b\n");
        assert_ne!(content(), before);
    }
}
