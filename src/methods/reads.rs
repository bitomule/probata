// implements: verification
//! What the tests of a check read, as an extension that declares `reads` says it: files, and
//! folders (`dir/`) that count by the names they hold. A pass rests on the rule, its decisions and
//! contracts, the runner, the extension and this list, never on the code that implements the rule,
//! and Probata compares it without calling the extension.
use super::*;

/// The path of the ledger file that keeps results with their reads, apart from the files a Probata
/// that knows nothing of them reads.
pub(super) fn ledger_file(path: PathBuf) -> PathBuf {
    path.with_extension("reads.json")
}

/// Refuses a list that cannot reopen the check when it has to.
pub(super) fn verify(cx: &Context, tests: &BTreeSet<String>, list: &[String]) -> Result<(), String> {
    if list.is_empty() {
        return Err("the extension did not say what the tests read".into());
    }
    let files: BTreeSet<&str> = cx.files.iter().map(String::as_str).collect();
    for path in list {
        let known = if path.ends_with('/') { cx.folders().contains_key(path.as_str()) } else { files.contains(path.as_str()) };
        if !known {
            return Err(format!("the extension says the tests read `{path}`, which is not a file or folder of the project"));
        }
    }
    match tests.iter().find(|t| !list.contains(t)) {
        Some(t) => Err(format!("the extension does not say the tests read `{t}`, which cites the rule")),
        None => Ok(()),
    }
}

/// `base` with what the tests read, as it is now.
pub(super) fn with(cx: &Context, base: &Inputs, list: &[String]) -> Inputs {
    let mut inputs = base.clone();
    for path in list {
        inputs.add("read", path.clone(), cx.read_digest(path));
    }
    inputs
}

/// The entry of a check that holds now.
#[derive(Clone)]
pub(super) struct Held {
    pub fingerprint: String,
    pub inputs: Vec<ledger::Input>,
    pub list: Vec<String>,
}

pub(super) struct Found {
    pub state: &'static str,
    pub changed: Vec<String>,
    pub held: Option<Held>,
}

/// The newest entry whose fingerprint is what `base` and its own list give now.
pub(super) fn find(cx: &Context, entry: &JudgedEntry, base: &Inputs) -> Found {
    let mut known: BTreeMap<Option<&String>, Inputs> = BTreeMap::new();
    for j in &entry.entries {
        let list = entry.read_list(j);
        if list.is_empty() && j.verdict == "met" {
            continue;
        }
        let inputs = known.entry(j.reads.as_ref()).or_insert_with(|| with(cx, base, list));
        if inputs.fingerprint() != j.fingerprint {
            continue;
        }
        let state = match j.verdict.as_str() {
            "met" => "valid",
            "unmet" => "unmet",
            _ => "incomplete",
        };
        let held = Held { fingerprint: j.fingerprint.clone(), inputs: inputs.list(), list: list.to_vec() };
        return Found { state, changed: vec![], held: Some(held) };
    }
    let Some(newest) = entry.entries.first() else {
        return Found { state: "missing", changed: vec![], held: None };
    };
    let now = with(cx, base, entry.read_list(newest));
    let changed = if newest.inputs.is_empty() {
        vec!["recorded before Probata kept its inputs".into()]
    } else {
        ledger::changes(&newest.inputs, &now.list())
    };
    Found { state: "stale", changed, held: None }
}

/// The files and folders as they were before a run, to withhold credit from a list that changed
/// while the tests ran.
pub(super) struct Before {
    files: BTreeMap<String, (std::time::SystemTime, u64)>,
    folders: BTreeMap<String, BTreeSet<String>>,
}

fn stat(root: &Path, file: &str) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(root.join(file)).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl Before {
    pub(super) fn new(cx: &Context) -> Before {
        Before {
            files: cx.files.iter().filter_map(|f| Some((f.clone(), stat(&cx.root, f)?))).collect(),
            folders: cx.folders().clone(),
        }
    }

    pub(super) fn unchanged(&self, after: &Context, list: &[String]) -> Result<(), String> {
        let changed = list.iter().find(|path| match path.ends_with('/') {
            true => self.folders.get(*path) != after.folders().get(*path),
            false => self.files.get(*path).copied() != stat(&after.root, path),
        });
        changed.map_or(Ok(()), |path| Err(format!("`{path}` changed while the tests ran")))
    }
}
