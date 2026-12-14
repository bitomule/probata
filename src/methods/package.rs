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
}

#[derive(Debug)]
pub struct Package {
    pub uses: String,
    pub manifest: String,
    pub resolve: String,
    pub run: String,
    pub evidence: String,
    pub selectors: Vec<String>,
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
    Ok(Some(Package {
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
