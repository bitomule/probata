// implements: ledger
//! A project as a commit holds it, worked out from git and what this clone read before (`survey::commit`),
//! without checking anything out.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::coverage::path_matches;
use crate::diag::Severity;
use crate::verify::Context;
use crate::{changes, snapshot, survey};

struct Scratch<'a>(&'a Path);

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0);
    }
}

/// What `read` finds in the project at `root` as it is at `commit`, with nothing checked out. `specs` are the
/// paths the specs are read from, the usual place without them. `scratch` is a folder to make and remove.
pub(crate) fn at<T>(root: &Path, specs: Option<&[PathBuf]>, commit: &str, scratch: &Path, read: impl for<'a> FnOnce(Context<'a>) -> Result<T, String>) -> Result<T, String> {
    let _scratch = Scratch(scratch);
    let past = Arc::new(survey::commit::at(root, commit, scratch)?);
    let files = &past.survey.files;
    let usual = || vec![if files.iter().any(|f| f.starts_with("specs/")) { root.join("specs") } else { root.to_path_buf() }];
    let (mut texts, unread) = changes::sources_at(commit, &specs.map_or_else(usual, <[PathBuf]>::to_vec))?;
    texts.retain(|(name, _)| snapshot::below(root, Path::new(name)).is_none_or(|path| files.binary_search(&path).is_ok()));
    let (model, diags) = crate::analyze_at(&texts, scratch);
    if let Some(d) = unread.iter().chain(&diags).find(|d| d.severity == Severity::Error) {
        return Err(format!("its specs have an error: {}: {}", d.file, d.message));
    }
    let exempt: Vec<_> = model.components.values().flat_map(|c| &c.exempt).collect();
    let marks = past.survey.marks().filter(|(file, _)| !exempt.iter().any(|e| path_matches(&e.path, file)));
    let hashes = past.clone();
    let cx = Context::of_marks(&model, scratch, files.clone(), marks, Arc::new(move |f: &str| hashes.hash(f)))?;
    cx.memoize_hashes();
    read(cx)
}
