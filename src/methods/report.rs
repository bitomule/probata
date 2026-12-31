// implements: protocol
//! Portable results contain no blobs or judgements. Trust is established by the caller. They are the results
//! of the runs, green or red, at the content each ran at.
use super::*;
use crate::ledger::local::Artifact;

const VERSION: &str = "probata.results/1";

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

/// Each file the tests of a task say they left.
pub(super) fn artifacts(cx: &Context, reports: &[Report]) -> Result<BTreeMap<String, Artifact>, String> {
    let named: BTreeSet<&String> = reports.iter().flat_map(|r| &r.artifacts).collect();
    named.into_iter().map(|p| Ok((p.clone(), artifact(&cx.root, p)?))).collect()
}

impl Evaluation {
    pub fn artifacts(
        &self,
        cx: &Context,
        method: &str,
        cache: &mut BTreeMap<String, Option<String>>,
    ) -> Result<Vec<Value>, String> {
        let Some(check) = self.checks.iter().find(|c| c.method == method) else { return Ok(vec![]) };
        let tested = cx.runs()?.of_method(method).and_then(|run| run.outcome.as_ref()).and_then(|o| o.checks.get(&check.id));
        Ok(tested.into_iter().flat_map(|t| &t.artifacts).map(|a| {
            let now = cache.entry(a.path.clone()).or_insert_with(|| artifact(&cx.root, &a.path).ok().map(|a| a.digest));
            json!({"path": a.path, "digest": a.digest, "available": now.as_ref() == Some(&a.digest)})
        }).collect())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    protocol: String,
    results: Vec<Row>,
    /// The tests no check cites that failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    failed: Vec<Uncited>,
}

/// What a check gave, at the content of its run.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    id: String,
    fingerprint: String,
    passed: bool,
    artifacts: Vec<Artifact>,
}

/// Every check by its id, with its method.
fn current(cx: &Context) -> Result<BTreeMap<String, String>, String> {
    cx.memoize_hashes();
    let checks: BTreeMap<_, _> = evaluations(cx, None)?.into_iter().flat_map(|e| e.checks).map(|c| (c.id, c.method)).collect();
    if checks.is_empty() {
        return Err("no configured method checks".into());
    }
    Ok(checks)
}

fn run_of<'a>(cx: &'a Context, method: &str) -> Result<&'a runs::Run, String> {
    cx.runs()?.of_method(method).ok_or_else(|| format!("no run has the tests of {method}"))
}

pub fn publish(cx: &Context, export: Option<&Path>) -> Result<(), String> {
    let path = cx.root.join(".probata/runs/results.json");
    let checks = match current(cx) {
        Ok(c) => c,
        Err(e) if e == "no configured method checks" && export.is_none() => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut results = vec![];
    for (id, method) in checks {
        let run = run_of(cx, &method)?;
        let tested = run.outcome.as_ref().filter(|o| o.whole).and_then(|o| o.checks.get(&id));
        // What passed in another clone left its artifacts there.
        let (passed, artifacts) = match tested {
            Some(t) => (t.passed, t.artifacts.clone()),
            None if run.state == "valid" => (true, vec![]),
            None if export.is_some() => return Err(format!("no completed result for {id}")),
            None => return Ok(()),
        };
        results.push(Row { id, fingerprint: run.content.clone(), passed, artifacts });
    }
    let failed = cx.runs()?.0.iter().filter_map(|r| r.outcome.as_ref()).flat_map(|o| o.failed.clone()).collect();
    let report = Bundle { protocol: VERSION.into(), results, failed };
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
    let mut outcomes: BTreeMap<Option<String>, Outcome> = BTreeMap::new();
    let mut rows = vec![];
    for r in bundle.results {
        let method = checks.remove(&r.id).ok_or_else(|| format!("unknown or duplicate check {}", r.id))?;
        let run = run_of(cx, &method)?;
        if r.fingerprint != run.content {
            return Err(format!("stale result for {}", r.id));
        }
        for a in &r.artifacts {
            let hash = a.digest.strip_prefix("blake3:").unwrap_or("");
            if !path_ok(&a.path) || hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(format!("invalid artifact for {}", r.id));
            }
        }
        let outcome = outcomes.entry(run.runner.clone()).or_insert_with(|| Outcome { whole: true, ..Default::default() });
        rows.push(FileRun { file: r.id.clone(), passed: r.passed, detail: "imported".into() });
        let detail = if r.passed { "" } else { "failed in the imported run" };
        outcome.checks.insert(r.id, Tested { passed: r.passed, detail: detail.into(), artifacts: r.artifacts });
    }
    if !checks.is_empty() {
        return Err("incomplete report".into());
    }
    for failed in bundle.failed {
        let runner = cx.runs()?.of_method(&failed.runner).filter(|_| runs::is_run(cx.model, &failed.runner)).map(|r| r.runner.clone());
        let outcome = runner.and_then(|runner| outcomes.get_mut(&runner)).ok_or_else(|| format!("unknown runner {} of the failed test {}", failed.runner, failed.id))?;
        rows.push(FileRun { file: failed.id.clone(), passed: false, detail: "imported".into() });
        outcome.failed.push(failed);
    }
    ws.ensure_current()?;
    let fresh = verify::context(cx.model, &cx.root)?;
    fresh.memoize_hashes();
    let at = |cx: &Context| -> Result<Vec<_>, String> { Ok(cx.runs()?.0.iter().map(|r| (r.runner.clone(), r.content.clone())).collect()) };
    if at(cx)? != at(&fresh)? {
        return Err("inputs changed during import".into());
    }
    let local = cx.ledger()?.local()?;
    for run in &cx.runs()?.0 {
        let Some(outcome) = outcomes.get(&run.runner) else { continue };
        run.forget(cx)?;
        local.keep(run.runner.as_deref(), &run.content, outcome)?;
        if outcome.green() {
            run.pass(cx)?;
        }
    }
    Ok(rows)
}
