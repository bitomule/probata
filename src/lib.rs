//! Probata as a library: read specs from a folder, a git revision or proposed files, check them,
//! say what is left to validate, run and record it, and write them back canonically.
//! Reading never runs a method nor writes a file. The command line and the language server are
//! the `cli` feature's binary.

pub mod canonical;
pub mod changes;
pub mod context;
pub mod coverage;
pub mod folder;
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
mod conformance;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use diag::Diagnostic;
use model::{Builder, Model};

pub use api::*;

/// A folder no reader enters: hidden ones, and build or package output.
pub(crate) fn skipped_dir(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with('.') || name == "target" || name == "node_modules"
}

fn lexical(path: &Path) -> PathBuf {
    path.components().filter(|c| *c != std::path::Component::CurDir).collect()
}

/// Whether reading the folder under `paths` reads the file named `name`, were it on disk: a spec
/// outside the folders `skipped_dir` names, and that no `.gitignore` or `.probataignore` of the
/// walk ignores.
pub fn selects(paths: &[PathBuf], name: &Path) -> bool {
    let name = lexical(name);
    name.extension().is_some_and(|e| e == "probata")
        && paths.iter().any(|p| {
            let p = lexical(p);
            name.strip_prefix(&p).is_ok_and(|below| {
                below.parent().into_iter().flat_map(Path::components).all(|c| !skipped_dir(c.as_os_str()))
                    && !folder::Ignores::new(|dir, file| std::fs::read_to_string(p.join(dir).join(file)).ok()).skips(below)
            })
        })
}

/// Every `.probata` file under the given paths, sorted: the files the walk of a root counts
/// (`folder::files`), less the folders `skipped_dir` names. A path that is a file is itself.
pub fn spec_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in paths {
        if p.is_file() {
            if lexical(p).extension().is_some_and(|e| e == "probata") {
                out.push(p.clone());
            }
            continue;
        }
        let walked = folder::walk(p, |name| !skipped_dir(name));
        out.extend(walked.into_iter().flatten().filter(|rel| rel.extension().is_some_and(|e| e == "probata")).map(|rel| p.join(rel)));
    }
    out.sort();
    out.dedup();
    out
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
            for f in spec_files(paths) {
                let name = f.display().to_string();
                match std::fs::read(&f).map_err(|e| e.to_string()).and_then(folder::spec_text) {
                    Ok(s) => texts.push((name, s)),
                    Err(e) => {
                        let mut d = Diagnostic::error(Default::default(), "P000", format!("cannot read: {e}"));
                        d.file = name;
                        diags.push(d);
                    }
                }
            }
            (texts, diags)
        }
        Source::Commit(rev) => changes::sources_at(rev, paths)?,
        Source::Proposed { base, files } => {
            let (mut texts, mut diags) = sources(base, paths)?;
            for (name, text) in files.iter() {
                texts.retain(|(n, _)| lexical(Path::new(n)) != lexical(Path::new(name)));
                match text {
                    Some(t) if selects(paths, Path::new(name)) => texts.push((name.clone(), folder::proposed_text(t))),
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

/// Reads the specs under `paths` from `source`; runner packages are read from `root`.
pub fn read(source: &Source, paths: &[PathBuf], root: &Path) -> Result<Workspace, String> {
    let (texts, mut diags) = sources(source, paths)?;
    let (model, more) = analyze_at(&texts, root);
    diags.extend(more);
    diags.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
    let files = texts.iter().map(|(n, _)| PathBuf::from(n)).collect();
    let source_hashes = texts.iter().map(|(_, text)| blake3::hash(text.as_bytes())).collect();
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
            std::fs::read(file).map_or(true, |s| blake3::hash(&folder::normalized(s)) != *expected)
        }) {
            return Err("specs changed during verification, run probata validate again".into());
        }
        Ok(())
    }
}

/// Parses and checks a set of (name, source) pairs as one workspace.
pub fn analyze(sources: &[(String, String)]) -> (Model, Vec<Diagnostic>) {
    analyze_at(sources, Path::new("."))
}

/// Parses and checks a set of (name, source) pairs as one workspace; the runner packages it
/// names are read from `root`.
pub fn analyze_at(sources: &[(String, String)], root: &Path) -> (Model, Vec<Diagnostic>) {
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
    diags.extend(methods::package::load(&mut model, root));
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
