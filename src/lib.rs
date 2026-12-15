//! Probata as a library: read specs from a folder, a git commit or proposed files, check them,
//! say what is left to validate, run and record it, and write them back canonically.
//! Reading never runs a method nor writes a file. The command line and the language server are
//! the `cli` feature's binary.

pub mod canonical;
pub mod changes;
pub mod context;
pub mod coverage;
pub mod diag;
pub mod process;
pub mod fmt;
pub mod graph;
pub mod lexer;
pub mod model;
pub mod methods;
pub mod render;
pub mod boundaries;
pub mod functions;
pub mod rename;
pub mod ledger;
pub mod syntax;
pub mod timing;
pub mod tree;
pub mod snapshot;
pub mod rules;
pub mod links;
pub mod verify;
pub mod reviews;
pub mod impact;
pub mod view;
pub mod lint;
pub mod api;

#[cfg(test)]
mod library_tests;

#[cfg(test)]
pub(crate) fn analyze(sources: &[(String, String)]) -> (Model, Vec<Diagnostic>) {
    analyze_at(sources, Path::new("."))
}

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use diag::Diagnostic;
use model::{Builder, Model};

pub use api::*;
pub use snapshot::{Snapshot, ledger_at, open_at, validate_at};

/// A folder no reader enters: hidden ones, and build or package output.
pub(crate) fn skipped_dir(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with('.') || name == "target" || name == "node_modules"
}

fn lexical(path: &Path) -> PathBuf {
    path.components().filter(|c| *c != std::path::Component::CurDir).collect()
}

/// Whether reading the folder under `paths` reads the file named `name`, were it on disk.
pub fn selects(paths: &[PathBuf], name: &Path) -> bool {
    let name = lexical(name);
    name.extension().is_some_and(|e| e == "probata")
        && paths.iter().any(|p| {
            name.strip_prefix(lexical(p))
                .is_ok_and(|below| below.parent().into_iter().flat_map(Path::components).all(|c| !skipped_dir(c.as_os_str())))
        })
}

/// Every `.probata` file under the given paths, sorted, skipping the folders `skipped_dir` names.
pub fn spec_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(root: &PathBuf, p: &Path, out: &mut Vec<PathBuf>) {
        if p.is_file() {
            if selects(std::slice::from_ref(root), p) {
                out.push(p.to_path_buf());
            }
            return;
        }
        let Ok(rd) = std::fs::read_dir(p) else { return };
        for e in rd.flatten() {
            let path = e.path();
            // The entry's type comes with the folder listing: a plain file costs no `stat`.
            match e.file_type() {
                // A linked folder inside a project is another view of files found elsewhere (Bazel's
                // `bazel-*` links into its output tree): following it would read each spec twice.
                Ok(t) if t.is_symlink() && path.is_dir() => continue,
                Ok(t) if t.is_dir() => {
                    if skipped_dir(&e.file_name()) {
                        continue;
                    }
                }
                Ok(t) if t.is_file() => {
                    if selects(std::slice::from_ref(root), &path) {
                        out.push(path);
                    }
                    continue;
                }
                _ => {}
            }
            walk(root, &path, out);
        }
    }
    let mut out = vec![];
    for p in paths {
        walk(p, p, &mut out);
    }
    out.sort();
    out.dedup();
    tree::not_ignored(out)
}

pub struct Workspace {
    pub model: Model,
    pub diags: Vec<Diagnostic>,
    pub files: Vec<PathBuf>,
    pub spec_roots: Vec<PathBuf>,
    pub source_hashes: Vec<blake3::Hash>,
}

/// Where the specs are read from. The three give the same model and diagnostics for the same
/// texts: files are named as the working tree names them, relative to the current folder.
pub enum Source<'a> {
    /// The files on disk.
    Folder,
    /// The files at a git revision, read through git without touching the working tree.
    Commit(&'a str),
    /// Proposed texts over another source: `Some(text)` replaces or adds the file of that name,
    /// `None` removes it. Nothing is written. A file the folder reader would not read once written
    /// is left out, with a `W114` warning.
    Proposed { base: &'a Source<'a>, files: &'a [(String, Option<String>)] },
}

/// The spec files under `paths` from `source`, as (name, text), ordered as `spec_files` orders
/// them, with a `P000` diagnostic for each file on disk that cannot be read.
pub fn sources(source: &Source, paths: &[PathBuf]) -> Result<(Vec<(String, String)>, Vec<Diagnostic>), String> {
    let (mut texts, diags) = match source {
        Source::Folder => {
            let (mut texts, mut diags) = (vec![], vec![]);
            let files = spec_files(paths);
            let stored = tree::stored(&files);
            for f in files {
                let name = f.display().to_string();
                match stored(&f).and_then(|b| String::from_utf8(b).map_err(std::io::Error::other)) {
                    Ok(s) => texts.push((name, s)),
                    Err(e) => diags.push(unreadable(name, e)),
                }
            }
            (texts, diags)
        }
        Source::Commit(rev) => changes::read_at(rev, paths)?,
        Source::Proposed { base, files } => {
            let (mut texts, mut diags) = sources(base, paths)?;
            for (name, text) in files.iter() {
                texts.retain(|(n, _)| lexical(Path::new(n)) != lexical(Path::new(name)));
                match text {
                    Some(t) if selects(paths, Path::new(name)) => texts.push((name.clone(), t.clone())),
                    Some(_) => {
                        let message = format!("proposed file `{name}` is not a spec under the paths read: it is not read");
                        let mut d = Diagnostic::warning(Default::default(), "W114", message);
                        d.file = name.clone();
                        diags.push(d);
                    }
                    None => {}
                }
            }
            (texts, diags)
        }
    };
    texts.sort_by(|a, b| Path::new(&a.0).cmp(Path::new(&b.0)));
    Ok((texts, diags))
}

pub(crate) fn unreadable(file: String, why: impl std::fmt::Display) -> Diagnostic {
    let mut d = Diagnostic::error(Default::default(), "P000", format!("cannot read: {why}"));
    d.file = file;
    d
}

/// Reads the specs under `paths` from `source`; runner packages are read from `root`.
pub fn read(source: &Source, paths: &[PathBuf], root: &Path) -> Result<Workspace, String> {
    let (texts, mut diags) = sources(source, paths)?;
    // A folder's runner packages are those git would commit, as its other files.
    let project = matches!(source, Source::Folder) && texts.iter().any(|(_, text)| text.contains("uses"));
    let project = project.then(|| tree::Git::working(root).ok()).flatten().map_or_else(|| tree::Tree::Folder(root.to_path_buf()), tree::Tree::Git);
    let (model, more) = analyze_in(&texts, &project);
    diags.extend(more);
    diags.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
    let files = texts.iter().map(|(n, _)| PathBuf::from(n)).collect();
    // What `ensure_current` compares with later: the bytes on disk when the folder was read.
    let source_hashes = texts.iter().map(|(name, text)| match source {
        Source::Folder => std::fs::read(name).map_or_else(|_| blake3::hash(text.as_bytes()), |b| blake3::hash(&b)),
        _ => blake3::hash(text.as_bytes()),
    }).collect();
    Ok(Workspace { model, diags, files, spec_roots: paths.to_vec(), source_hashes })
}

/// Reads the specs on disk under `paths`; runner packages are read from `root`.
pub fn load(paths: &[PathBuf], root: &Path) -> Workspace {
    let mut ws = read(&Source::Folder, paths, root).expect("reading a folder cannot fail");
    ws.files = spec_files(paths);
    ws
}

impl Workspace {
    pub fn ensure_current(&self) -> Result<(), String> {
        if spec_files(&self.spec_roots) != self.files || self.files.iter().zip(&self.source_hashes).any(|(file, expected)| {
            std::fs::read(file).map_or(true, |s| blake3::hash(&s) != *expected)
        }) {
            return Err("specs changed during verification, run probata validate again".into());
        }
        Ok(())
    }
}

/// Parses and checks a set of (name, source) pairs as one workspace; the runner packages it
/// names are read from `root`.
pub fn analyze_at(sources: &[(String, String)], root: &Path) -> (Model, Vec<Diagnostic>) {
    analyze_in(sources, &tree::Tree::Folder(root.to_path_buf()))
}

pub(crate) fn analyze_in(sources: &[(String, String)], project: &tree::Tree) -> (Model, Vec<Diagnostic>) {
    let mut model = Model::default();
    let mut diags = vec![];
    for (name, src) in sources {
        let parsed = syntax::parse(src);
        for mut d in parsed.errors.clone() {
            d.file = name.clone();
            diags.push(d);
        }
        let mut b = Builder::new(&mut model, name);
        b.file(&parsed);
        diags.extend(b.diags);
    }
    diags.extend(links::resolve_adrs(&mut model));
    diags.extend(model::check_components(&model));
    diags.extend(links::check(&model));
    diags.extend(methods::package::load(&mut model, project));
    diags.extend(rules::check(&model));
    diags.extend(boundaries::check(&model));
    timing::mark("parse and check specs");
    (model, diags)
}

/// Select the project's own specs without loading nested sample projects.
/// Explicit paths always win. Test discovery still uses the entire project root.
pub fn default_specs(root: &Path) -> PathBuf {
    let dir = root.join("specs");
    if dir.is_dir() { dir } else { root.to_path_buf() }
}
