//! Repo-local, versioned capabilities. Loading descriptors never starts a tool.
use super::*;
use crate::diag::{Diagnostic, Pos};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Descriptor {
    name: String,
    version: String,
    protocol: String,
    capabilities: BTreeMap<String, Commands>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Commands {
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

fn read(root: &Path, uses: &str) -> Result<Option<Package>, String> {
    let (name, cap) = uses.split_once('/').ok_or("expected package/capability")?;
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
    let c = pkg
        .capabilities
        .remove(cap)
        .ok_or_else(|| format!("unknown capability {uses}"))?;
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
        uses: uses.into(),
        manifest,
        resolve: command(c.resolve)?,
        run: command(c.run)?,
        evidence: command(c.evidence)?,
        selectors: c.selectors,
    }))
}

pub fn load(model: &mut Model, root: &Path) -> Vec<Diagnostic> {
    let mut out = vec![];
    for (method, uses) in &model.bindings {
        let loc = &model.methods[method];
        let loaded = if model.runners.contains_key(method) {
            Err(format!("method {method} already uses {uses}"))
        } else {
            read(root, uses)
        };
        match loaded {
            Ok(Some(pkg)) => {
                model.runners.insert(
                    method.clone(),
                    RunnerDecl {
                        name: method.clone(),
                        path: pkg.run.clone(),
                        settings: vec![],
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

    // spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/cut-a-hung-build [unit]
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
