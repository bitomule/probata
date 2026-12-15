//! The conformance corpus (`docs/contracts/conformance/`): inputs and the fingerprints every
//! client must compute for them. Probata runs the corpus here; any other client that recomputes
//! fingerprints must pass it as well. A corpus file holds the inputs and what they must give;
//! `regenerate_the_corpus` (ignored) fills in what the code computes, and the other tests read it back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::folder::tests::Tree;
use crate::ledger::{self, JudgedEntry, Judgement};
use crate::verify;

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/contracts/conformance").join(name)
}

fn load(name: &str) -> Vec<Value> {
    let text = match name {
        "projects.json" => include_str!("../docs/contracts/conformance/projects.json"),
        "functions.json" => include_str!("../docs/contracts/conformance/functions.json"),
        "canonical-json.json" => include_str!("../docs/contracts/conformance/canonical-json.json"),
        "folders.json" => include_str!("../docs/contracts/conformance/folders.json"),
        other => panic!("{other} is not a corpus file"),
    };
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A corpus file as written: indented, and with the marks of the samples spelled so that the
/// project's own scan of its files finds none.
fn save(name: &str, cases: &[Value]) {
    let text = serde_json::to_string_pretty(cases).unwrap().replace("spec:", "spe\\u0063:").replace("implements:", "implement\\u0073:");
    std::fs::write(path(name), text + "\n").unwrap();
}

fn files_of(case: &Value) -> BTreeMap<String, String> {
    serde_json::from_value(case["project"].clone()).unwrap()
}

/// Every ledger entry of the units of a project, as `{ledger, fingerprint, inputs}` in the order of
/// the ledger path, once each check has passed so that the reviews it holds back are open.
fn entries(case: &Value) -> Vec<Value> {
    let files = files_of(case);
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let root = crate::verify::tests::repo(case["name"].as_str().unwrap(), &files);
    let ws = crate::load(&[root.join("specs")], &root);
    let errors: Vec<_> = ws.diags.iter().filter(|d| d.severity == crate::diag::Severity::Error).map(|d| d.to_string()).collect();
    assert!(errors.is_empty(), "{}: {errors:?}", case["name"]);
    let cx = verify::context(&ws.model, &root).unwrap();
    let units = verify::units(&ws.model);
    for (c, reference) in &units {
        if let Some(evaluation) = verify::evaluation(&cx, c, reference).unwrap() {
            for (file, fingerprint) in evaluation.fingerprints() {
                let passed = JudgedEntry { format: ledger::FORMAT, entries: vec![Judgement { fingerprint: fingerprint.to_string(), verdict: "met".into(), evidence: vec![], inputs: vec![] }] };
                ledger::write(file, &passed).unwrap();
            }
        }
    }
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    let mut put = |file: &Path, fingerprint: &str, inputs: &[ledger::Input]| {
        let shown = file.strip_prefix(root.join(".probata/ledger")).unwrap().display().to_string();
        out.insert(shown.clone(), json!({ "ledger": shown, "fingerprint": fingerprint, "inputs": inputs }));
    };
    for (c, reference) in &units {
        let ledger_id = &reference[c.id.len() + 1..];
        if let Some(evaluation) = verify::evaluation(&cx, c, reference).unwrap() {
            for ((file, fingerprint), inputs) in evaluation.fingerprints().zip(evaluation.inputs()) {
                put(file, fingerprint, inputs);
            }
            if let Some((fingerprint, _)) = &evaluation.review {
                put(&ledger::adequate_path(&root, &c.id, ledger_id), fingerprint, &evaluation.review_inputs);
            }
            for j in &evaluation.judgments {
                put(&j.path, &j.fingerprint, &j.inputs);
            }
        }
        if let Some(parent) = verify::find_rule(&ws.model, reference).filter(|r| r.has_children) {
            let review = crate::reviews::composition(&cx, c, parent).unwrap();
            put(&review.path, &review.fingerprint, &review.inputs);
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    out.into_values().collect()
}

fn slices(case: &Value) -> Vec<Value> {
    let path = case["path"].as_str().unwrap();
    let text = crate::verify::hashed_text_of(crate::folder::normalized(case["text"].as_str().unwrap().as_bytes().to_vec())).unwrap();
    case["marks"].as_array().unwrap().iter().map(|line| {
        let line = line.as_u64().unwrap() as u32;
        match crate::functions::slice(path, &text, line) {
            Some((function, part)) => json!({ "mark": line, "function": function, "part": part, "digest": crate::methods::digest(json!(part)) }),
            None => json!({ "mark": line, "function": null }),
        }
    }).collect()
}

// spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
#[test]
fn every_project_of_the_corpus_gives_its_entries() {
    let cases = load("projects.json");
    assert!(cases.len() >= 5, "the corpus holds a project per role");
    for case in &cases {
        assert_eq!(Value::Array(entries(case)), case["entries"], "{}", case["name"]);
    }
}

// spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
#[test]
fn every_test_file_of_the_corpus_gives_its_slices() {
    let cases = load("functions.json");
    let languages: std::collections::BTreeSet<&str> = cases.iter().filter_map(|c| c["path"].as_str()?.rsplit_once('.').map(|x| x.1)).collect();
    for language in ["rs", "swift", "go", "js", "ts", "py", "java", "c", "kt", "rb"] {
        assert!(languages.contains(language), "the corpus has no {language} file");
    }
    for case in &cases {
        assert_eq!(Value::Array(slices(case)), case["slices"], "{}", case["name"]);
    }
}

// spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
#[test]
fn every_value_of_the_corpus_has_its_canonical_text_and_digest() {
    let cases = load("canonical-json.json");
    assert!(cases.len() >= 8);
    for case in &cases {
        assert_eq!(json!(crate::canonical::json(&case["value"])), case["j"], "{}", case["name"]);
        assert_eq!(json!(crate::methods::digest(case["value"].clone())), case["h"], "{}", case["name"]);
    }
}

// spec: discovery/the-files-that-count-are-the-same-everywhere [unit]
#[test]
fn every_folder_of_the_corpus_counts_the_files_it_lists() {
    let cases = load("folders.json");
    assert!(cases.len() >= 6);
    for case in &cases {
        let files: BTreeMap<String, String> = serde_json::from_value(case["files"].clone()).unwrap();
        let tree = Tree::new(case["name"].as_str().unwrap(), &[]);
        for (path, text) in &files {
            tree.put(path, text.as_bytes());
        }
        assert_eq!(json!(crate::folder::files(&tree.0).unwrap()), case["counted"], "{}", case["name"]);
    }
}

#[test]
#[ignore = "rewrites docs/contracts/conformance with what the code computes: run it by hand, then read the diff"]
fn regenerate_the_corpus() {
    let fill = |name: &str, with: &dyn Fn(&Value) -> Vec<(&'static str, Value)>| {
        let cases: Vec<Value> = load(name).into_iter().map(|mut case| {
            for (key, value) in with(&case) {
                case[key] = value;
            }
            case
        }).collect();
        save(name, &cases);
    };
    fill("projects.json", &|case| vec![("entries", Value::Array(entries(case)))]);
    fill("functions.json", &|case| vec![("slices", Value::Array(slices(case)))]);
    fill("canonical-json.json", &|case| vec![("h", json!(crate::methods::digest(case["value"].clone())))]);
}
