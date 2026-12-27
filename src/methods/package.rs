// implements: adapters
//! Repo-local capabilities. Loading descriptors never starts a tool.
use super::*;
use crate::diag::{Diagnostic, Pos};
use crate::model::Loc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Descriptor {
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    protocol: String,
    capabilities: BTreeMap<String, Commands>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Commands {
    #[serde(default)]
    description: String,
    resolve: String,
    run: String,
    evidence: String,
    #[serde(default)]
    selectors: Vec<String>,
    /// `execution`: the extension takes the run's `timeout` as a limit on execution alone.
    #[serde(default)]
    limits: Vec<String>,
}

#[derive(Debug)]
pub struct Package {
    pub uses: String,
    pub manifest: String,
    pub resolve: String,
    pub run: String,
    pub evidence: String,
    pub selectors: Vec<String>,
    pub measures_execution: bool,
}

impl Package {
    pub fn files(&self) -> [&String; 4] {
        [&self.manifest, &self.resolve, &self.run, &self.evidence]
    }
}

/// The capability `uses` names, in the form before 0.11.
fn read(root: &Path, uses: &str) -> Result<Option<Package>, String> {
    let (name, cap) = uses.split_once('/').ok_or("expected package/capability")?;
    package(root, name, |d| {
        d.capabilities.remove(cap).map(|c| (cap.to_string(), c)).ok_or_else(|| format!("unknown capability {uses}"))
    })
}

/// The one capability of the extension `name`.
fn only(root: &Path, name: &str) -> Result<Option<Package>, String> {
    package(root, name, |d| {
        let offers = d.capabilities.len();
        let mut all = std::mem::take(&mut d.capabilities).into_iter();
        all.next().filter(|_| offers == 1).ok_or_else(|| format!("extension `{name}` offers {offers} capabilities: an extension offers one, so what runs a rule's tests is said by its name"))
    })
}

fn package(root: &Path, name: &str, choose: impl FnOnce(&mut Descriptor) -> Result<(String, Commands), String>) -> Result<Option<Package>, String> {
    let dir = format!("extensions/{name}");
    let manifest = format!("{dir}/extension.json");
    let path = root.join(&manifest);
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let mut pkg: Descriptor =
        serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{manifest}: {e}"))?;
    if pkg.name != name || pkg.protocol != PROTOCOL || pkg.version.trim().is_empty() {
        return Err(format!("invalid name, protocol or version in {manifest}"));
    }
    let (cap, c) = choose(&mut pkg)?;
    let command = |cmd: String| -> Result<String, String> {
        if !relative(&cmd) || cmd.contains('\\') {
            return Err(format!("invalid command {cmd}"));
        }
        let path = format!("{dir}/{cmd}");
        if !root.join(&path).is_file() {
            return Err(format!("missing command {path}"));
        }
        Ok(path)
    };
    if let Some(bad) = c.limits.iter().find(|l| *l != "execution") {
        return Err(format!("{manifest}: unknown limit `{bad}`: only `execution`"));
    }
    Ok(Some(Package {
        measures_execution: c.limits.iter().any(|l| l == "execution"),
        uses: format!("{name}/{cap}"),
        manifest,
        resolve: command(c.resolve)?,
        run: command(c.run)?,
        evidence: command(c.evidence)?,
        selectors: c.selectors,
    }))
}

/// A diagnostic about the extension in `extensions/<name>`.
fn problem(name: &str, message: String) -> Diagnostic {
    let mut d = Diagnostic::error(Pos { line: 1, col: 1 }, "P119", message);
    d.file = format!("extensions/{name}/extension.json");
    d
}

/// The folders of `extensions/` that hold a descriptor, by name.
pub(crate) fn folders(root: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(root.join("extensions")).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries.filter(|e| e.path().join("extension.json").is_file())
        .filter_map(|e| e.file_name().into_string().ok()).filter(|name| crate::model::is_kebab(name)).collect();
    names.sort();
    names
}

/// The extensions installed under `root`, each a name a rule's tag may give, before the specs are read.
pub fn load(model: &mut Model, root: &Path) -> Vec<Diagnostic> {
    let mut out = vec![];
    for name in folders(root) {
        match only(root, &name) {
            Ok(Some(pkg)) => {
                model.packages.insert(name.clone(), pkg);
            }
            Ok(None) => continue,
            Err(e) => out.push(problem(&name, e)),
        }
        model.methods.insert(name.clone(), Loc { file: format!("extensions/{name}/extension.json"), line: 1 });
    }
    out
}

/// Makes each installed extension a runner, with the settings the project gives it.
pub fn bind(model: &mut Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    for (name, pkg) in &model.packages {
        let declared = model.declared.get(name);
        let loc = model.runners.get(name).map(|r| r.loc.clone()).unwrap_or_else(|| model.methods[name].clone());
        if let Some(path) = declared.and_then(|d| d.path.as_ref()).filter(|path| **path != pkg.run) {
            let mut d = Diagnostic::error(Pos { line: loc.line, col: 1 }, "P119", format!("`{name}` is an installed extension and `[runner.{name}]` runs `{path}`: leave `path` out, or give the runner another name"));
            d.file = loc.file.clone();
            out.push(d);
        }
        let settings = declared.map(|d| d.settings.clone()).unwrap_or_default();
        model.runners.insert(name.clone(), RunnerDecl { name: name.clone(), path: pkg.run.clone(), settings, loc });
    }
    out
}

/// The packages the methods of the form before 0.11 use.
pub fn load_before(model: &mut Model, root: &Path) -> Vec<Diagnostic> {
    let mut out = vec![];
    for (method, uses) in &model.bindings {
        let loc = &model.methods[method];
        // A runner naming the package's own run command is that package's settings.
        let loaded = read(root, uses).and_then(|pkg| match (pkg, model.runners.get(method)) {
            (Some(pkg), Some(r)) if r.path != pkg.run => {
                Err(format!("method {method} uses {uses}: its runner must be \"{}\", or give none", pkg.run))
            }
            (None, Some(_)) => Err(format!("method {method} uses {uses}, which is not installed: install it or drop the runner")),
            (pkg, _) => Ok(pkg),
        });
        match loaded {
            Ok(Some(pkg)) => {
                let settings = model.runners.get(method).map(|r| r.settings.clone()).unwrap_or_default();
                model.runners.insert(
                    method.clone(),
                    RunnerDecl {
                        name: method.clone(),
                        path: pkg.run.clone(),
                        settings,
                        loc: loc.clone(),
                    },
                );
                model.packages.insert(method.clone(), pkg);
            }
            Ok(None) => {} // Specs can precede installation.
            Err(e) => {
                let mut d = Diagnostic::error(
                    Pos {
                        line: loc.line,
                        col: 1,
                    },
                    "P119",
                    e,
                );
                d.file = loc.file.clone();
                out.push(d);
            }
        }
    }
    out
}

/// An installed extension as `probata extensions` lists it.
#[derive(Serialize, Debug)]
pub struct Installed {
    /// The folder under `extensions/`.
    pub folder: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub capabilities: Vec<Capability>,
    /// Why the host cannot use it, when it cannot.
    pub problem: Option<String>,
}

#[derive(Serialize, Debug)]
pub struct Capability {
    /// `package/capability`.
    pub uses: String,
    pub description: String,
    pub limits: Vec<String>,
    /// How many rules and events have their tests run by it.
    pub rules: usize,
}

fn descriptor(dir: &Path) -> Result<Descriptor, String> {
    let path = dir.join("extension.json");
    let d: Descriptor = serde_json::from_slice(&std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !crate::model::is_kebab(&d.name) || d.protocol != PROTOCOL || d.version.trim().is_empty() || d.capabilities.is_empty() {
        return Err(format!("{}: needs a kebab-case name, protocol {PROTOCOL}, a version and a capability", path.display()));
    }
    for (cap, c) in &d.capabilities {
        if !crate::model::is_kebab(cap) {
            return Err(format!("capability `{cap}` is not kebab-case"));
        }
        for cmd in [&c.resolve, &c.run, &c.evidence] {
            if !relative(cmd) || cmd.contains('\\') || !dir.join(cmd).is_file() {
                return Err(format!("capability `{cap}`: missing command {cmd}"));
            }
            if !executable(&dir.join(cmd)) {
                return Err(format!("capability `{cap}`: command {cmd} is not executable"));
            }
        }
        if let Some(bad) = c.limits.iter().find(|l| *l != "execution") {
            return Err(format!("capability `{cap}`: unknown limit `{bad}`: only `execution`"));
        }
    }
    Ok(d)
}

/// Every folder of `extensions/` with a descriptor, and how many rules each extension runs. Reads descriptors only: nothing runs.
pub fn installed(model: &Model, root: &Path) -> Vec<Installed> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join("extensions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("extension.json").is_file())
        .collect();
    dirs.sort();
    dirs.iter()
        .map(|dir| {
            let folder = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
            match descriptor(dir) {
                Ok(d) => {
                    let problem = (d.name != folder).then(|| format!("installed in extensions/{folder}, but named `{}`", d.name));
                    let rules = verify::units(model).iter().filter(|(_, r)| verify::unit_runner(model, r) == Some(d.name.as_str())).count();
                    let capabilities = d.capabilities.iter().map(|(cap, c)| {
                        let uses = format!("{}/{cap}", d.name);
                        Capability {
                            rules,
                            uses,
                            description: c.description.clone(),
                            limits: c.limits.clone(),
                        }
                    }).collect();
                    Installed { folder, name: d.name, version: d.version, description: d.description, capabilities, problem }
                }
                Err(e) => Installed { name: folder.clone(), folder, version: String::new(), description: String::new(), capabilities: vec![], problem: Some(e) },
            }
        })
        .collect()
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    path.is_file()
}

/// Whether a file of a package cites rules: such a file is a test of the package's own project, and
/// its marks would name components the installing project does not have.
fn cites_rules(path: &Path) -> bool {
    std::fs::read(path).ok().and_then(|bytes| String::from_utf8(bytes).ok()).is_some_and(|text| {
        let (marks, bad) = crate::coverage::scan_marks(&path.display().to_string(), &text);
        !marks.is_empty() || !bad.is_empty()
    })
}

/// Copies plain files and folders, hidden entries, Python caches (`__pycache__/`, `*.pyc`) and the
/// package's own tests (files with marks, except its commands) left out; a link is refused, so what is checked is what is copied.
fn copy_tree(from: &Path, to: &Path, commands: &BTreeSet<PathBuf>) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "__pycache__" || (name.ends_with(".pyc") && !commands.contains(&src)) {
            continue;
        }
        if kind.is_symlink() {
            return Err(format!("{} is a link: install copies only plain files, so put the file itself there", src.display()));
        }
        if kind.is_dir() {
            copy_tree(&src, &dst, commands)?;
        } else if cites_rules(&src) && !commands.contains(&src) {
            continue;
        } else {
            // Keeps the executable bit of each command.
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// Copies `from` to `staged` and checks the copy, not the original: a command the copy leaves out
/// fails here, before anything installed changes.
fn stage(from: &Path, staged: &Path, d: &Descriptor) -> Result<Descriptor, String> {
    let commands = d.capabilities.values().flat_map(|c| [&c.resolve, &c.run, &c.evidence]).map(|c| from.join(c)).collect();
    copy_tree(from, staged, &commands)?;
    descriptor(staged).map_err(|e| format!("the copy would be incomplete ({e}); install copies no hidden files"))
}

/// Puts `staged` at `to`. An installation already there is set aside first and put back if the
/// staged one cannot take its place.
fn swap(staged: &Path, to: &Path, aside: &Path) -> Result<(), String> {
    let previous = to.symlink_metadata().is_ok();
    if previous {
        let _ = std::fs::remove_dir_all(aside);
        std::fs::rename(to, aside).map_err(|e| format!("cannot set aside {}: {e}", to.display()))?;
    }
    if let Err(e) = std::fs::rename(staged, to) {
        if previous {
            std::fs::rename(aside, to).map_err(|r| format!("cannot install in {}: {e}; the previous installation is in {}: {r}", to.display(), aside.display()))?;
        }
        return Err(format!("cannot install in {}: {e}", to.display()));
    }
    if previous {
        let _ = std::fs::remove_dir_all(aside);
    }
    Ok(())
}

/// Copies the extension in `from` to `extensions/<name>` of `root`, after checking its
/// descriptor; refuses to replace an installed one unless `replace`. Runs none of its commands.
/// The copy is staged beside its place and checked there, so a failed install changes nothing.
pub fn install(root: &Path, from: &Path, replace: bool) -> Result<String, String> {
    let d = descriptor(from)?;
    let extensions = root.join("extensions");
    let to = extensions.join(&d.name);
    if from.canonicalize().ok() == to.canonicalize().ok() {
        return Err(format!("{} is already where it would be installed", from.display()));
    }
    if to.exists() && !replace {
        let current = descriptor(&to).map(|c| c.version).unwrap_or_else(|_| "unreadable".into());
        return Err(format!("extensions/{} is installed (version {current}): pass --replace to install version {}", d.name, d.version));
    }
    let created = !extensions.exists();
    std::fs::create_dir_all(&extensions).map_err(|e| e.to_string())?;
    let staged = extensions.join(format!(".{}.installing-{}", d.name, std::process::id()));
    let aside = extensions.join(format!(".{}.replaced-{}", d.name, std::process::id()));
    let _ = std::fs::remove_dir_all(&staged);
    let done = stage(from, &staged, &d).and_then(|d| swap(&staged, &to, &aside).map(|()| d));
    let _ = std::fs::remove_dir_all(&staged);
    if done.is_err() && created {
        let _ = std::fs::remove_dir(&extensions);
    }
    let d = done?;
    let others: Vec<String> = folders(root).into_iter().filter(|name| *name != d.name).collect();
    let tag = format!("tag each rule or feature with what runs its tests, such as `@{}`", d.name);
    let how = match others.as_slice() {
        [] => format!("it runs the tests of every rule; if `probata.toml` has a runner of its own too, {tag}"),
        others => format!("with {} installed too, {tag}", others.join(", ")),
    };
    Ok(format!("installed {} {} in extensions/{}: {how}", d.name, d.version, d.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str, limits: &str) -> Result<Option<Package>, String> {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-limits-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("extensions/tool")).unwrap();
        std::fs::write(root.join("extensions/tool/run"), "#!/bin/sh\n").unwrap();
        let manifest = format!(r#"{{"name":"tool","version":"1","protocol":"{PROTOCOL}","capabilities":{{"test":{{"resolve":"run","run":"run","evidence":"run"{limits}}}}}}}"#);
        std::fs::write(root.join("extensions/tool/extension.json"), manifest).unwrap();
        let pkg = read(&root, "tool/test");
        let _ = std::fs::remove_dir_all(&root);
        pkg
    }

    // spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/cut-a-hung-build
    #[test]
    fn an_extension_that_measures_execution_is_bounded_by_hang() {
        let limits = Limits { timeout: std::time::Duration::from_secs(600), hang: std::time::Duration::from_secs(14400) };
        let measuring = package("measuring", r#","limits":["execution"]"#).unwrap().unwrap();
        assert!(measuring.measures_execution);
        assert_eq!(wait_limit(Some(&measuring), &limits).as_secs(), 14400, "the queue may take longer than the tests");
        let plain = package("plain", "").unwrap().unwrap();
        assert!(!plain.measures_execution);
        assert_eq!(wait_limit(Some(&plain), &limits).as_secs(), 600);
        assert_eq!(wait_limit(None, &limits).as_secs(), 600, "a runner without a package is stopped at its timeout");
        let err = package("unknown", r#","limits":["wall"]"#).unwrap_err();
        assert!(err.contains("unknown limit `wall`"), "{err}");
    }
}
