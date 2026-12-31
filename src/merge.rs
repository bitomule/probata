// implements: runtime
//! What a merge leaves to validate, before anyone merges. Two branches can each hold every pass and
//! their merge none: the tree git would give is validated, never the work tree nor a branch.
//!
//! Listing reads that tree from git. Running needs its files on disk, so they are checked out in a
//! folder outside the project, removed at the end. It is the same folder each time for a work tree:
//! a tool that keeps its cache by path, as Bazel does, finds it again.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::changes::{self, git};
use crate::survey::Repo;
use crate::verify::{self, Context, FileRun, Item};
use crate::methods::runs::{COMPLETE, RUN, how};
use crate::{content, ledger, mainline};

/// What git tells a hook of the repository it works on. Inherited by the checkout and by what runs in it,
/// it would make them write the index of the project: `Merge::run` refuses to start with one set.
pub const OF_A_HOOK: [&str; 5] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX"];

/// The result of merging a revision into what the work tree has checked out.
pub struct Merge {
    root: PathBuf,
    with: String,
    repo: Repo,
    /// A commit of the merge no branch has.
    commit: String,
    ours: String,
    theirs: String,
    crosses: OnceCell<bool>,
}

impl Merge {
    /// Merges `with` into HEAD without touching the work tree, the index or a branch. A conflict is an error.
    pub fn of(root: &Path, with: &str) -> Result<Merge, String> {
        let repo = Repo::open(root).ok_or_else(|| format!("{} is not in a git work tree: there is nothing to merge", root.display()))?;
        let commit_of = |rev: &str| {
            let found = git(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{rev}^{{commit}}")], None);
            found.map(|id| text(&id)).map_err(|_| format!("`{rev}` is not a revision git knows"))
        };
        let (ours, theirs) = (commit_of("HEAD")?, commit_of(with)?);
        let tree = tree(root, with, &ours, &theirs)?;
        let message = format!("Merge {with}, to validate it");
        let commit = git(root, &["-c", "user.name=Probata", "-c", "user.email=probata@localhost", "commit-tree", "-p", &ours, "-p", &theirs, "-m", &message, &tree], None)?;
        Ok(Merge { root: root.to_path_buf(), with: with.into(), repo, commit: text(&commit), ours, theirs, crosses: OnceCell::new() })
    }

    /// Whether the work tree has changes to tracked files, which are in no commit and so not in the merge.
    pub fn leaves_out_changes(&self) -> Result<bool, String> {
        Ok(!git(&self.root, &["status", "--porcelain", "--untracked-files=no"], None)?.is_empty())
    }

    /// Every item not valid in the merge, without the complete run when its sides do not cross. Runs nothing and
    /// checks nothing out.
    pub fn pending(&self, specs: &[PathBuf]) -> Result<Vec<Item>, String> {
        let store = ledger::store::open(&self.root)?;
        let content = self.content(&self.commit)?;
        let mut items = self.at(&self.commit, specs, |cx| {
            if cx.model.components.is_empty() {
                return Err("it has no specs".into());
            }
            verify::validate(&cx.with_ledger(store).with_content(content))
        })
        .map_err(|e| format!("the merge with {}: {e}", self.with))?;
        let asks = |i: &Item| i.kind == RUN && i.subject == COMPLETE && i.state == "missing";
        if items.iter().any(asks) && !self.crosses(specs) {
            items.retain(|i| !asks(i));
        }
        Ok(items)
    }

    fn content(&self, commit: &str) -> Result<String, String> {
        content::at(&self.root, commit, &self.repo.prefix)
    }

    /// What `read` finds in the project as `commit` holds it.
    fn at<T>(&self, commit: &str, specs: &[PathBuf], read: impl for<'a> FnOnce(Context<'a>) -> Result<T, String>) -> Result<T, String> {
        let scratch = self.repo.cache.with_file_name(format!("merge-{}", std::process::id()));
        mainline::at(&self.root, Some(specs), commit, &scratch, read)
    }

    /// Whether what one side changed can break the tests of the other, so that the green run of the branch checked
    /// out says nothing of the merge. When it cannot be told, they cross.
    fn crosses(&self, specs: &[PathBuf]) -> bool {
        *self.crosses.get_or_init(|| self.cross(specs).unwrap_or(true))
    }

    fn cross(&self, specs: &[PathBuf]) -> Result<bool, String> {
        if !ledger::runs::passed(&*ledger::store::open(&self.root)?, None, &self.content(&self.ours)?)? {
            return Ok(true);
        }
        let base = text(&git(&self.root, &["merge-base", &self.ours, &self.theirs], None)?);
        let side = |commit: &str| self.at(commit, specs, |cx| {
            let components: BTreeMap<String, String> = cx.model.components.values().map(|c| (c.id.clone(), crate::methods::component::state(&cx, c))).collect();
            Ok((how(&cx)?, components))
        });
        let (before, ours, theirs) = (side(&base)?, side(&self.ours)?, side(&self.theirs)?);
        let changed = |after: &BTreeMap<String, String>, id: &String| before.1.get(id) != after.get(id);
        Ok(ours.0 != before.0 || theirs.0 != before.0 || ours.1.keys().chain(before.1.keys()).any(|id| changed(&ours.1, id) && changed(&theirs.1, id)))
    }

    /// Runs what `pending` lists that a runner can do, or every run with `all`, and records each pass as a
    /// validation of the merged branch would. What the run left in `.probata/runs` is moved to
    /// `.probata/runs/merge` of the project.
    pub fn run(&self, specs: &[PathBuf], all: bool) -> Result<Vec<FileRun>, String> {
        if let Some(name) = OF_A_HOOK.iter().find(|name| std::env::var_os(name).is_some()) {
            return Err(format!("{name} is set, and what runs in the checkout would write to the project's own repository: unset it"));
        }
        let top = PathBuf::from(text(&git(&self.root, &["rev-parse", "--show-toplevel"], None)?));
        let top = top.canonicalize().unwrap_or(top);
        let checkout = Checkout::new(self)?;
        let root = checkout.tree().join(&self.repo.prefix);
        let read = specs.iter().map(|p| {
            let inside = changes::resolved(p)?;
            let inside = inside.strip_prefix(&top).map_err(|_| format!("`{}` is outside the repository at {}", p.display(), top.display()))?;
            Ok(checkout.tree().join(inside))
        }).collect::<Result<Vec<_>, String>>()?;
        let ws = crate::load(&read, &root);
        if let Some(e) = ws.errors().next() {
            return Err(e.to_string());
        }
        let red = ledger::store::open(&self.root)?.local()?.outcome(None, &self.content(&self.commit)?).is_some();
        let ran = ws.validate_merge(&root, all, !all && !red && !self.crosses(specs));
        ledger::store::close(&root);
        self.keep_runs(&root.join(".probata/runs"))?;
        Ok(ran?.runs)
    }

    fn keep_runs(&self, from: &Path) -> Result<(), String> {
        let to = self.root.join(".probata/runs/merge");
        let failed = |e: std::io::Error| format!("{}: {e}", to.display());
        if to.exists() {
            std::fs::remove_dir_all(&to).map_err(failed)?;
        }
        if from.is_dir() {
            copy(from, &to).map_err(failed)?;
            std::fs::write(to.join(".gitignore"), "*\n").map_err(failed)?;
        }
        Ok(())
    }
}

fn text(said: &[u8]) -> String {
    String::from_utf8_lossy(said).trim().to_string()
}

/// The tree of the merge of two commits.
fn tree(root: &Path, with: &str, ours: &str, theirs: &str) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(root)
        .args(["merge-tree", "--write-tree", "--name-only", "--no-messages", "-z", ours, theirs])
        .env("LC_ALL", "C").stdin(Stdio::null()).output().map_err(|e| format!("cannot run git: {e}"))?;
    let said = String::from_utf8_lossy(&out.stdout);
    let mut parts = said.split_terminator('\0');
    match (out.status.code(), parts.next()) {
        (Some(0), Some(tree)) => Ok(tree.into()),
        (Some(1), Some(_)) => Err(format!("the merge with {with} has conflicts, so there is nothing to validate: {}", parts.collect::<Vec<_>>().join(", "))),
        _ => Err(format!("git cannot merge {with} (`git merge-tree --write-tree` needs git 2.38 and the history of both sides): {}", text(&out.stderr))),
    }
}

/// The files of a merge on disk, for as long as this lives.
struct Checkout<'a> {
    merge: &'a Merge,
    dir: PathBuf,
    /// Held while the folder is used: another run of the same work tree waits.
    _lock: std::fs::File,
}

impl Checkout<'_> {
    fn new(merge: &Merge) -> Result<Checkout<'_>, String> {
        let id = &blake3::hash(merge.repo.dir.as_os_str().as_encoded_bytes()).to_hex()[..16];
        let locks = merge.repo.cache.with_file_name("merge-locks");
        let lock = std::fs::create_dir_all(&locks)
            .and_then(|()| std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(locks.join(id)))
            .and_then(|file| file.lock().map(|()| file))
            .map_err(|e| format!("{}: {e}", locks.display()))?;
        let base = std::env::temp_dir();
        let dir = base.canonicalize().unwrap_or(base).join(format!("probata-merge-{id}"));
        let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
        // An interrupted run leaves it.
        if dir.exists() {
            remove(&dir).map_err(failed)?;
        }
        // Others share the temporary folder: only one made here, and closed to them, may hold code to run.
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(failed)?;
        let checkout = Checkout { merge, dir, _lock: lock };
        let tree = checkout.tree();
        let tree = tree.to_str().ok_or("the temporary folder is not valid UTF-8")?;
        git(&merge.root, &["-c", "core.hooksPath=/dev/null", "worktree", "add", "--quiet", "--force", "--detach", tree, &merge.commit], None)?;
        Ok(checkout)
    }

    fn tree(&self) -> PathBuf {
        self.dir.join("tree")
    }
}

impl Drop for Checkout<'_> {
    fn drop(&mut self) {
        // By its name: `worktree prune` would also forget the ones on a disk that is not mounted now.
        let _ = git(&self.merge.root, &["worktree", "remove", "--force", &self.tree().to_string_lossy()], None);
        if let Err(e) = remove(&self.dir) {
            eprintln!("could not remove {}: {e}", self.dir.display());
        }
    }
}

/// Removes a folder, with the ones in it a check left closed to writing.
fn remove(dir: &Path) -> std::io::Result<()> {
    std::fs::remove_dir_all(dir).or_else(|_| {
        open_folders(dir)?;
        std::fs::remove_dir_all(dir)
    })
}

fn open_folders(dir: &Path) -> std::io::Result<()> {
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            open_folders(&entry.path())?;
        }
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, target) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
