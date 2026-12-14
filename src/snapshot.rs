//! A project as a commit holds it: specs, files, marks, packages and ledger, all from git's
//! objects, so no working tree is needed. Nothing runs and no file of the project is written.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

use crate::diag::{Diagnostic, Severity};
use crate::tree::{Commit, Tree};
use crate::{Workspace, coverage, verify};

pub struct Snapshot {
    /// The commit's specs, named as reading the folder `root` would name them.
    pub workspace: Workspace,
    root: PathBuf,
    tree: Arc<Tree>,
    files: Vec<String>,
    marks: Vec<coverage::Mark>,
}

/// One result the ledger of a commit holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    /// `component/rule` or `component/Machine/event`.
    pub subject: String,
    /// test, judgment, adequate or composition.
    pub kind: &'static str,
    pub method: Option<String>,
    pub fingerprint: String,
    pub verdict: String,
    /// The ledger file, relative to the root.
    pub path: String,
}

/// Opens `rev` of the project at `root`, a folder of a repository or a bare repository. Its specs
/// are those under `specs/` when the commit has it, else every spec, as the command line reads.
pub fn open_at(root: &Path, rev: &str) -> Result<Snapshot, String> {
    let commit = Commit::open(root, rev)?;
    let (under, names) = match commit.folder("specs") {
        Some(names) => (root.join("specs"), names),
        None => (root.to_path_buf(), commit.files()),
    };
    let tree = Arc::new(Tree::Commit(commit));
    let (mut texts, mut diags, mut spec_files) = (vec![], vec![], vec![]);
    let mut names: Vec<(PathBuf, String)> = names.into_iter().map(|n| (root.join(&n), n)).collect();
    names.sort();
    for (path, rel) in names {
        if !crate::selects(std::slice::from_ref(&under), &path) {
            continue;
        }
        let name = path.display().to_string();
        match tree.read(&rel).and_then(|b| String::from_utf8(b.ok_or("no such file")?).map_err(|e| e.to_string())) {
            Ok(text) => texts.push((name, text)),
            Err(e) => {
                let mut d = Diagnostic::error(Default::default(), "P000", format!("cannot read: {e}"));
                d.file = name;
                diags.push(d);
            }
        }
        spec_files.push(path);
    }
    let (model, more) = crate::analyze_in(&texts, &tree);
    diags.extend(more);
    diags.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
    let source_hashes = texts.iter().map(|(_, text)| blake3::hash(text.as_bytes())).collect();
    let workspace = Workspace { model, diags, files: spec_files, spec_roots: vec![under], source_hashes };
    let (files, marks) = coverage::commit_marks(&tree);
    Ok(Snapshot { workspace, root: root.to_path_buf(), tree, files, marks })
}

/// Every item of `rev` that is not valid, as `Workspace::validate` lists them for its folder.
pub fn validate_at(root: &Path, rev: &str) -> Result<Vec<verify::Item>, String> {
    open_at(root, rev)?.validate()
}

/// Every result the ledger of `rev` holds.
pub fn ledger_at(root: &Path, rev: &str) -> Result<Vec<Record>, String> {
    open_at(root, rev)?.ledger()
}

impl Snapshot {
    /// The full id of the commit opened.
    pub fn commit(&self) -> &str {
        match &*self.tree {
            Tree::Commit(c) => c.id(),
            Tree::Folder(_) => "",
        }
    }

    /// Specs with errors give a partial model, whose list would pass for complete.
    fn context(&self) -> Result<verify::Context<'_>, String> {
        let errors: Vec<_> = self.workspace.diags.iter().filter(|d| d.severity == Severity::Error).map(|d| d.to_string()).collect();
        if !errors.is_empty() {
            return Err(format!("the specs of {} have errors:\n{}", self.commit(), errors.join("\n")));
        }
        let cx = verify::context_from(&self.workspace.model, &self.root, self.tree.clone(), self.files.clone(), &self.marks)?;
        cx.memoize_hashes();
        Ok(cx)
    }

    /// Every item not valid, as `validate` lists them.
    pub fn validate(&self) -> Result<Vec<verify::Item>, String> {
        verify::validate(&self.context()?)
    }

    /// The current fingerprint of one result: see `verify::fingerprint`.
    pub fn fingerprint(&self, subject: &str, kind: &str, method: Option<&str>) -> Result<String, String> {
        verify::fingerprint(&self.context()?, subject, kind, method)
    }

    /// Every result the ledger holds, by file, newest first within each.
    pub fn ledger(&self) -> Result<Vec<Record>, String> {
        let mut out = vec![];
        for path in &self.files {
            let Some((component, section, unit)) = path.strip_prefix(".probata/ledger/")
                .and_then(|p| p.strip_suffix(".json"))
                .and_then(|p| {
                    let (component, rest) = p.split_once('/')?;
                    let (section, unit) = rest.split_once('/')?;
                    Some((component, section, unit))
                })
            else {
                continue;
            };
            let (unit, kind, method) = match section {
                "adequate" => (unit, "adequate", None),
                "composition" => (unit, "composition", None),
                "methods" => {
                    let Some((unit, method)) = unit.rsplit_once('/') else { continue };
                    let kind = if self.workspace.model.judged.contains_key(method) { "judgment" } else { "test" };
                    (unit, kind, Some(method.to_string()))
                }
                _ => continue,
            };
            let Some(bytes) = self.tree.read(path)? else { continue };
            let entry = crate::methods::parse_entry(Path::new(path), &bytes)?;
            out.extend(entry.entries.into_iter().map(|j| Record {
                subject: format!("{component}/{unit}"),
                kind,
                method: method.clone(),
                fingerprint: j.fingerprint,
                verdict: j.verdict,
                path: path.clone(),
            }));
        }
        Ok(out)
    }
}
