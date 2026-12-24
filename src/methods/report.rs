// implements: protocol
//! Portable results contain no blobs or judgements. Trust is established by the caller.
use super::*;

const VERSION: &str = "probata.results/1";

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Artifact {
    path: String,
    digest: String,
}

fn path_ok(path: &str) -> bool {
    relative(path) && !path.contains(['\\', ':']) && !path.chars().any(char::is_control)
}

// Stream large recordings and never copy them into the ledger or the run cache.
fn artifact(root: &Path, path: &str) -> Result<Artifact, String> {
    let invalid = || format!("invalid artifact {path}");
    if !path_ok(path) {
        return Err(invalid());
    }
    let file = root.join(path).canonicalize().map_err(|_| invalid())?;
    if !file.starts_with(root.canonicalize().map_err(|_| invalid())?) || !file.is_file() {
        return Err(invalid());
    }
    let mut hash = blake3::Hasher::new();
    let mut input = std::fs::File::open(file).map_err(|_| invalid())?;
    std::io::copy(&mut input, &mut hash).map_err(|_| invalid())?;
    Ok(Artifact {
        path: path.into(),
        digest: format!("blake3:{}", &hash.finalize().to_hex()[..32]),
    })
}

fn index(root: &Path, fingerprint: &str) -> PathBuf {
    root.join(".probata/runs/artifacts")
        .join(format!("{fingerprint}.json"))
}

fn save(cx: &Context, now: &Context, c: &Check, passed: bool, files: &[Artifact], list: &[String]) -> Result<(), String> {
    let fingerprint = match &c.reads {
        Some(r) => reads::with(now, &r.base, list).fingerprint(),
        None => c.fp.clone(),
    };
    let path = index(&cx.root, &fingerprint);
    if !files.is_empty() || path.exists() {
        let ignore = cx.root.join(".probata/.gitignore");
        std::fs::create_dir_all(ignore.parent().unwrap()).map_err(|e| e.to_string())?;
        if !ignore.exists() {
            std::fs::write(ignore, "*\n").map_err(|e| e.to_string())?;
        }
        let local = cx.root.join(".probata/runs/.gitignore");
        std::fs::create_dir_all(local.parent().unwrap()).map_err(|e| e.to_string())?;
        if !local.exists() {
            std::fs::write(local, "*\n").map_err(|e| e.to_string())?;
        }
        ledger::write_file(&path, &files)?;
    }
    record(
        cx,
        now,
        c,
        if passed { "met" } else { "unmet" },
        files.iter().map(|a| a.digest.clone()).collect(),
        list,
    )
}

pub(super) fn prepare<'a>(
    cx: &'a Context,
    reports: &[Report],
) -> Result<impl Fn(&Context, &Check, &Report, &[String]) -> Result<(), String> + use<'a>, String> {
    let mut cache = BTreeMap::new();
    for r in reports {
        for p in &r.artifacts {
            if !cache.contains_key(p) {
                cache.insert(p.clone(), artifact(&cx.root, p)?);
            }
        }
    }
    Ok(move |now: &Context, c: &Check, r: &Report, list: &[String]| {
        let files: Vec<_> = r.artifacts.iter().map(|p| cache[p].clone()).collect();
        save(cx, now, c, r.passed, &files, list)
    })
}

fn lookup(root: &Path, j: &Judgement) -> Vec<Artifact> {
    let files: Vec<Artifact> = ledger::read_file(&index(root, &j.fingerprint)).unwrap_or_default();
    if files.iter().all(|a| path_ok(&a.path))
        && files.iter().map(|a| &a.digest).eq(j.evidence.iter())
    {
        files
    } else {
        vec![]
    }
}

impl Evaluation {
    pub fn artifacts(
        &self,
        cx: &Context,
        method: &str,
        cache: &mut BTreeMap<String, Option<String>>,
    ) -> Result<Vec<Value>, String> {
        let Some((_, c, _)) = self.checks.iter().find(|(m, _, _)| m == method) else {
            return Ok(vec![]);
        };
        let entry = read_entry(cx, &c.path)?;
        let Some(j) = entry.entries.iter().find(|j| j.fingerprint == c.recorded().0) else {
            return Ok(vec![]);
        };
        let files = lookup(&cx.root, j);
        Ok(j.evidence
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let path = files.get(i).map(|a| &a.path);
                let available = path.is_some_and(|p| {
                    cache
                        .entry(p.clone())
                        .or_insert_with(|| artifact(&cx.root, p).ok().map(|a| a.digest))
                        .as_ref()
                        == Some(d)
                });
                json!({"path":path,"digest":d,"available":available})
            })
            .collect())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    protocol: String,
    results: Vec<Outcome>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Outcome {
    id: String,
    fingerprint: String,
    passed: bool,
    artifacts: Vec<Artifact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reads: Vec<String>,
}

fn current(cx: &Context) -> Result<BTreeMap<String, Check>, String> {
    cx.memoize_hashes();
    let checks: BTreeMap<_, _> = evaluations(cx, None)?
        .into_iter()
        .flat_map(|e| e.checks)
        .map(|(_, c, _)| (c.id.clone(), c))
        .collect();
    if checks.is_empty() {
        return Err("no configured method checks".into());
    }
    Ok(checks)
}

pub fn publish(cx: &Context, export: Option<&Path>) -> Result<(), String> {
    let path = cx.root.join(".probata/runs/results.json");
    let checks = match current(cx) {
        Ok(c) => c,
        Err(e) if e == "no configured method checks" && export.is_none() => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut results = vec![];
    for (id, c) in checks {
        let entry = read_entry(cx, &c.path)?;
        let Some(j) = entry
            .entries
            .iter()
            .find(|j| j.fingerprint == c.recorded().0 && j.verdict != "incomplete")
        else {
            if export.is_some() {
                return Err(format!("no completed result for {id}"));
            }
            return Ok(());
        };
        let artifacts = lookup(&cx.root, j);
        if artifacts.len() != j.evidence.len() && export.is_some() {
            return Err(format!("missing artifact index for {id}"));
        }
        results.push(Outcome {
            id,
            fingerprint: j.fingerprint.clone(),
            passed: j.verdict == "met",
            artifacts,
            reads: entry.read_list(j).to_vec(),
        });
    }
    let report = Bundle {
        protocol: VERSION.into(),
        results,
    };
    let bytes = serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?;
    if bytes.len() > 16 << 20 {
        return Err("report exceeds 16 MiB".into());
    }
    use std::io::Write;
    ledger::write_file(&path, &report)?;
    let Some(path) = export else {
        return Ok(());
    };
    std::fs::File::create_new(path)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub fn import(
    cx: &Context,
    path: &Path,
    ws: &crate::Workspace,
) -> Result<Vec<FileRun>, String> {
    use std::io::Read;
    let mut bytes = vec![];
    std::fs::File::open(path)
        .and_then(|f| f.take((16 << 20) + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > 16 << 20 {
        return Err("report exceeds 16 MiB".into());
    }
    let bundle: Bundle = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if bundle.protocol != VERSION {
        return Err("expected probata.results/1".into());
    }
    let mut checks = current(cx)?;
    let mut validated = vec![];
    for r in bundle.results {
        let c = checks
            .remove(&r.id)
            .ok_or_else(|| format!("unknown or duplicate check {}", r.id))?;
        let now = match &c.reads {
            Some(base) if !(r.reads.is_empty() && !r.passed) => {
                reads::verify(cx, &c.files, &r.reads).map_err(|e| format!("{}: {e}", r.id))?;
                reads::with(cx, &base.base, &r.reads).fingerprint()
            }
            _ => c.fp.clone(),
        };
        if r.fingerprint != now {
            return Err(format!("stale result for {}", r.id));
        }
        for a in &r.artifacts {
            let hash = a.digest.strip_prefix("blake3:").unwrap_or("");
            if !path_ok(&a.path) || hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(format!("invalid artifact for {}", r.id));
            }
        }
        validated.push((c, r));
    }
    if !checks.is_empty() {
        return Err("incomplete report".into());
    }
    ws.ensure_current()?;
    let fresh = current(&verify::context(cx.model, &cx.root)?)?;
    if fresh.len() != validated.len()
        || validated
            .iter()
            .any(|(c, _)| fresh.get(&c.id).is_none_or(|now| now.fp != c.fp))
    {
        return Err("inputs changed during import".into());
    }
    let mut rows = vec![];
    for (c, r) in validated {
        save(cx, cx, &c, r.passed, &r.artifacts, &r.reads)?;
        rows.push(FileRun {
            file: r.id,
            passed: r.passed,
            detail: "imported".into(),
        });
    }
    Ok(rows)
}
