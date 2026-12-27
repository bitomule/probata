// implements: library
//! Probata as a library: read specs from a folder, a git revision or proposed files, check them,
//! say what is left to validate, run and record it.
//! Reading never runs a method nor writes a file of the project; what a validation read is kept in
//! the git folder, for the next one. The command line and the language server are the `cli`
//! feature's binary.

pub mod canonical;
pub mod changes;
pub mod context;
pub mod conventions;
pub mod coverage;
pub mod folder;
pub mod diag;
pub mod editor;
pub mod process;
pub mod feature;
pub mod graph;
pub mod model;
pub mod methods;
pub mod boundaries;
pub mod rename;
pub mod ledger;
mod parallel;
mod blob;
mod mainline;
pub mod merge;
pub mod migrate;
mod snapshot;
mod split;
mod survey;
pub mod timing;
pub mod rules;
pub mod sidecar;
pub mod links;
pub mod verify;
pub mod reviews;
pub mod impact;
pub mod sections;
pub mod view;
pub mod lint;
pub mod limits;
pub mod api;

#[cfg(test)]
mod library_tests;

#[cfg(test)]
mod conformance;

#[cfg(test)]
mod convention_tests;

#[cfg(test)]
mod component_tests;
#[cfg(test)]
mod judgment_tests;

#[cfg(test)]
mod map_tests;


use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use diag::Diagnostic;
use model::{Builder, Model};

pub use api::*;
pub use snapshot::pending;

/// A folder no reader enters: hidden ones, and build or package output.
pub(crate) fn skipped_dir(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with('.') || name == "target" || name == "node_modules"
}

fn lexical(path: &Path) -> PathBuf {
    path.components().filter(|c| *c != std::path::Component::CurDir).collect()
}

/// What a spec file is, by its name: a `.feature` file, the project's `probata.toml`, the
/// `<name>.toml` beside a `<name>.feature`, or the `adr/<id>.md` of a folder of features.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Feature,
    Project,
    Sidecar,
    Adr,
    /// Not a spec: a name no reader reads.
    Other,
}

impl Kind {
    pub fn of(name: &str) -> Kind {
        let path = Path::new(name);
        let file = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        match path.extension().and_then(OsStr::to_str) {
            Some("feature") => Kind::Feature,
            Some("toml") if file == sidecar::PROJECT => Kind::Project,
            Some("toml") => Kind::Sidecar,
            Some("md") => Kind::Adr,
            _ => Kind::Other,
        }
    }
}

/// Whether a name is a `.feature` file: a spec by its name alone, never code a spec answers for.
pub(crate) fn is_spec_name(name: &str) -> bool {
    name.ends_with(".feature")
}

/// Whether a file name may be a spec: by its extension, and for an ADR, its folder.
pub(crate) fn candidate(name: &Path) -> bool {
    match name.extension().and_then(OsStr::to_str) {
        Some("feature" | "toml") => true,
        Some("md") => name.parent().and_then(Path::file_name).is_some_and(|d| d == "adr"),
        _ => false,
    }
}

/// Which of the candidate files among `names` are specs: a `<name>.toml` needs the `<name>.feature`
/// beside it, and an ADR a feature in the folder above its `adr` folder. Others are not specs.
pub(crate) fn specs_among(names: &[PathBuf]) -> Vec<bool> {
    let all: std::collections::BTreeSet<PathBuf> = names.iter().map(|n| lexical(n)).collect();
    let with_features: std::collections::BTreeSet<&Path> = all.iter().filter(|n| n.extension().is_some_and(|e| e == "feature")).filter_map(|n| n.parent()).collect();
    let features_in = |dir: &Path| with_features.contains(dir);
    names
        .iter()
        .map(|n| {
            let n = lexical(n);
            match Kind::of(&n.to_string_lossy()) {
                Kind::Sidecar => all.contains(&n.with_extension("feature")),
                Kind::Adr => n.parent().and_then(Path::parent).is_some_and(features_in),
                _ => true,
            }
        })
        .collect()
}

/// Whether reading the folder under `paths` reads the file named `name`, were it on disk: a spec
/// outside the folders `skipped_dir` names. Ignore files decide only what the walk of a folder on
/// disk counts. A `<name>.toml` or an ADR is read only beside the features it belongs to.
pub fn selects(paths: &[PathBuf], name: &Path) -> bool {
    let name = lexical(name);
    candidate(&name)
        && paths.iter().any(|p| {
            let p = lexical(p);
            name.strip_prefix(&p).is_ok_and(|below| {
                below.parent().into_iter().flat_map(Path::components).all(|c| !skipped_dir(c.as_os_str()))
            })
        })
}

/// Every spec file under the given paths, sorted: the files the walk of a root counts
/// (`folder::files`), less the folders `skipped_dir` names. A path that is a file is itself.
pub fn spec_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in paths {
        if p.is_file() {
            if candidate(&lexical(p)) {
                out.push(p.clone());
            }
            continue;
        }
        let walked = folder::walk(p, |name| !skipped_dir(name));
        out.extend(walked.into_iter().flatten().filter(|rel| candidate(rel)).map(|rel| p.join(rel)));
    }
    out.sort();
    out.dedup();
    let keep = specs_among(&out);
    let mut keep = keep.into_iter();
    out.retain(|_| keep.next().unwrap_or(true));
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
    let keep = specs_among(&texts.iter().map(|(n, _)| PathBuf::from(n)).collect::<Vec<_>>());
    let mut keep = keep.into_iter();
    texts.retain(|_| keep.next().unwrap_or(true));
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

/// Reads the specs on disk under `paths` in the form before 0.11, for `probata migrate`.
pub(crate) fn load_before(paths: &[PathBuf], root: &Path) -> Workspace {
    let (texts, mut diags) = sources(&Source::Folder, paths).expect("reading a folder cannot fail");
    let (model, more) = checked(Model { before: true, ..Model::default() }, &texts, |model| methods::package::load_before(model, root));
    diags.extend(more);
    let source_hashes = texts.iter().map(|(_, text)| blake3::hash(text.as_bytes())).collect();
    Workspace { model, diags, files: texts.iter().map(|(n, _)| PathBuf::from(n)).collect(), spec_roots: paths.to_vec(), source_hashes }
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

/// Parses and checks a set of (name, source) pairs as one workspace, of a project with no extension
/// installed.
pub fn analyze(sources: &[(String, String)]) -> (Model, Vec<Diagnostic>) {
    checked(Model::new(), sources, |_| vec![])
}

/// Parses and checks a set of (name, source) pairs as one workspace; the extensions are those
/// installed under `root`.
pub fn analyze_at(sources: &[(String, String)], root: &Path) -> (Model, Vec<Diagnostic>) {
    let mut model = Model::new();
    let mut diags = methods::package::load(&mut model, root);
    let (model, more) = checked(model, sources, methods::package::bind);
    diags.extend(more);
    (model, diags)
}

/// Reads `sources` into `model` and checks it; `packages` gives each runner its extension.
fn checked(mut model: Model, sources: &[(String, String)], packages: impl Fn(&mut Model) -> Vec<Diagnostic>) -> (Model, Vec<Diagnostic>) {
    let mut diags = declare(&mut model, sources);
    timing::mark("parse specs");
    diags.extend(rules::assign(&mut model));
    diags.extend(links::resolve_adrs(&mut model));
    diags.extend(model::check_components(&model));
    diags.extend(links::check(&model));
    diags.extend(packages(&mut model));
    diags.extend(rules::check(&model));
    diags.extend(boundaries::check(&model));
    timing::mark("check specs");
    (model, diags)
}

/// What the files declare, read into a model and checked file by file: nothing is resolved between
/// them, no package is read and nothing can run. What a comparison with an old revision reads.
pub fn declarations(sources: &[(String, String)]) -> (Model, Vec<Diagnostic>) {
    let mut model = Model::new();
    let diags = declare(&mut model, sources);
    (model, diags)
}

/// The model of some of the files of a project whose specs were checked whole, ready to run what it
/// holds. None when how the project runs its tests is not what it was.
pub(crate) fn part_of(sources: &[(String, String)], root: &Path) -> Option<Model> {
    let mut model = Model::new();
    let mut wrong = methods::package::load(&mut model, root);
    declare(&mut model, sources);
    wrong.extend(rules::assign(&mut model));
    links::resolve_adrs(&mut model);
    wrong.extend(methods::package::bind(&mut model));
    wrong.is_empty().then_some(model)
}

fn declare(model: &mut Model, sources: &[(String, String)]) -> Vec<Diagnostic> {
    let mut diags = vec![];
    // `probata.toml` first: it declares runners the tags of a `.feature` name. Then the
    // features, then what hangs from them: `<name>.toml` and the ADRs.
    let mut features: std::collections::BTreeMap<PathBuf, String> = Default::default();
    let mut of_folder: std::collections::BTreeMap<PathBuf, std::collections::BTreeSet<String>> = Default::default();
    for pass in 0..3 {
        for (name, src) in sources {
            let kind = Kind::of(name);
            if pass != match kind { Kind::Project | Kind::Other => 0, Kind::Feature => 1, Kind::Sidecar | Kind::Adr => 2 } {
                continue;
            }
            let mut b = Builder::new(model, name);
            let at = lexical(Path::new(name));
            match kind {
                Kind::Other => continue,
                Kind::Project => sidecar::project(&mut b, src),
                Kind::Feature => {
                    if let Some(id) = feature::read(&mut b, src) {
                        of_folder.entry(at.parent().unwrap_or(Path::new("")).to_path_buf()).or_default().insert(id.clone());
                        features.insert(at.with_extension(""), id);
                    }
                }
                Kind::Sidecar => match features.get(&at.with_extension("")) {
                    Some(id) => sidecar::component(&mut b, &id.clone(), src),
                    None => b.err(diag::Pos { line: 1, col: 1 }, "G014", "a component's TOML file sits beside the `.feature` file of the same name"),
                },
                Kind::Adr => {
                    if let Some(adr) = sidecar::read_adr(&mut b, src) {
                        let beside: Vec<&String> = at.parent().and_then(Path::parent).and_then(|d| of_folder.get(d)).into_iter().flatten().collect();
                        let id = at.file_stem().and_then(OsStr::to_str).unwrap_or_default().to_string();
                        match (adr.component.clone(), beside.as_slice()) {
                            (Some(c), _) => sidecar::decision(&mut b, &c.clone(), &id, adr),
                            (None, [only]) => sidecar::decision(&mut b, &only.to_string(), &id, adr),
                            _ => b.err(diag::Pos { line: 1, col: 1 }, "G012", "an ADR belongs to the one feature beside its `adr` folder, or names its component in the front matter: `component: <id>`"),
                        }
                    }
                }
            }
            diags.extend(b.diags);
        }
    }
    diags
}

/// Select the project's own specs without loading nested sample projects.
/// Explicit paths always win. Test discovery still uses the entire project root.
pub fn default_specs(root: &Path) -> PathBuf {
    let dir = root.join("specs");
    if dir.is_dir() { dir } else { root.to_path_buf() }
}
