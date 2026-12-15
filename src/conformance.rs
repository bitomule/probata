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
        "marks.json" => include_str!("../docs/contracts/conformance/marks.json"),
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

/// What a client reads from a file of marks: the marks of `spec:`, those of `implements:` and the file
/// as its digest takes it. A reference no reference can be is left out, as C008 and C011 report it.
fn marks_read(case: &Value) -> Vec<(&'static str, Value)> {
    let text = case["text"].as_str().unwrap();
    let (marks, _) = crate::coverage::scan_marks("f", text);
    let marks: Vec<Value> = marks.into_iter().map(|m| json!({ "line": m.line, "reference": m.reference, "method": m.method })).collect();
    let implements: Vec<Value> = crate::impact::scan("f", text).into_iter().filter(|m| !m.reference.starts_with('!')).map(|m| json!({ "line": m.line, "reference": m.reference })).collect();
    let stripped = verify::hashed_text_of(text.as_bytes().to_vec()).unwrap();
    vec![("marks", Value::Array(marks)), ("implements", Value::Array(implements)), ("stripped", json!(stripped))]
}

// spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/trace-the-exact-citation [unit]
#[test]
fn every_text_of_marks_of_the_corpus_is_read_as_it_says() {
    for case in &load("marks.json") {
        for (key, read) in marks_read(case) {
            assert_eq!(read, case[key], "{} {key}", case["name"]);
        }
    }
}

// spec: ledger/every-program-that-links-probata-reads-the-same-ledger [unit]
#[test]
fn a_reference_in_a_text_is_not_part_of_the_meaning_of_the_rule_that_holds_it() {
    let case = load("projects.json").into_iter().find(|c| c["name"] == "given-references").unwrap();
    let mut other = case.clone();
    for file in other["project"].as_object_mut().unwrap().values_mut() {
        *file = json!(file.as_str().unwrap().replace("[[refs/parent/child]]", "[[refs/parent]]").replace("See [[refs/parent]]", "See [[refs/parent/child]]"));
    }
    assert_ne!(case["project"], other["project"]);
    assert_eq!(entries(&case), entries(&other));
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
    for language in crate::functions::BRACED.iter().chain(crate::functions::INDENTED) {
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

// spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/account-for-text-that-counts [unit]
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
        let ignores = crate::folder::Ignores::new(|folder, name| files.get(&format!("{}/{name}", folder.display()).trim_start_matches('/').to_string()).cloned());
        for path in case["counted"].as_array().unwrap() {
            assert!(!ignores.skips(Path::new(path.as_str().unwrap())), "{}: a file of a commit or a proposal that counts on disk is skipped: {path}", case["name"]);
        }
    }
}

/// What the code tells apart and the corpus holds no case of, as one line each.
fn lacking(kind: &str, wanted: impl IntoIterator<Item = String>, held: &std::collections::BTreeSet<String>) -> Vec<String> {
    wanted.into_iter().filter(|w| !held.contains(w)).map(|w| format!("no case of {kind} `{w}` in docs/contracts/conformance")).collect()
}

fn strings<'a>(values: impl IntoIterator<Item = &'a Value>) -> std::collections::BTreeSet<String> {
    values.into_iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

/// The longest of `openers` that `before` (the text before a mark) ends with, or starts with.
fn opener_of(openers: &[&str], before: &str, ends: bool) -> Option<String> {
    openers.iter().filter(|o| if ends { before.ends_with(**o) } else { before.starts_with(**o) }).max_by_key(|o| o.len()).map(|o| o.to_string())
}

// spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/follow-edits-to-tests [unit]
#[test]
fn the_corpus_holds_a_case_of_everything_the_code_tells_apart() {
    use std::collections::BTreeSet;
    let (projects, functions, marks, folders) = (load("projects.json"), load("functions.json"), load("marks.json"), load("folders.json"));
    let mut missing: Vec<String> = vec![];

    let roles = strings(projects.iter().flat_map(|c| c["entries"].as_array().unwrap()).flat_map(|e| e["inputs"].as_array().unwrap()).map(|i| &i["role"]));
    missing.extend(lacking("input role", ledger::ROLES.iter().map(|r| r.to_string()), &roles));

    let extensions: BTreeSet<String> = functions.iter().filter_map(|c| c["path"].as_str()?.rsplit_once('.').map(|x| x.1.to_string())).collect();
    let supported = crate::functions::BRACED.iter().chain(crate::functions::INDENTED).map(|e| e.to_string());
    missing.extend(lacking("test file extension", supported, &extensions));
    let unknown_whole = functions.iter().any(|c| c["path"].as_str().is_some_and(|p| !extensions.iter().any(|e| e != "txt" && p.ends_with(&format!(".{e}"))) || p.ends_with(".txt")) || c["slices"].as_array().is_some_and(|s| s.iter().any(|x| x["function"].is_null())));
    assert!(unknown_whole, "no case of a test file whose function cannot be sliced");

    let spec_lines: Vec<(String, Value)> = marks.iter().flat_map(|c| {
        let text = c["text"].as_str().unwrap().to_string();
        c["marks"].as_array().unwrap().iter().map(move |m| (text.lines().nth(m["line"].as_u64().unwrap() as usize - 1).unwrap().to_string(), m.clone()))
    }).collect();
    let openers: BTreeSet<String> = spec_lines.iter().flat_map(|(line, _)| line.match_indices("spec:").filter_map(|(at, _)| opener_of(crate::coverage::COMMENT_OPENERS, line[..at].trim_end(), true))).collect();
    missing.extend(lacking("comment opener of a `spec:` mark", crate::coverage::COMMENT_OPENERS.iter().map(|o| o.to_string()), &openers));
    let closers: BTreeSet<String> = crate::coverage::MARK_CLOSERS.iter().filter(|c| spec_lines.iter().any(|(line, _)| line.trim_end().ends_with(**c))).map(|c| c.to_string()).collect();
    missing.extend(lacking("closer of a `spec:` mark", crate::coverage::MARK_CLOSERS.iter().map(|c| c.to_string()), &closers));
    let punctuation: BTreeSet<String> = crate::coverage::MARK_PUNCTUATION.iter().chain(&['/']).filter(|p| spec_lines.iter().any(|(line, m)| line.contains(&format!("{}{p}", m["reference"].as_str().unwrap())))).map(|p| p.to_string()).collect();
    missing.extend(lacking("trailing character of a `spec:` reference", crate::coverage::MARK_PUNCTUATION.iter().chain(&['/']).map(|p| p.to_string()), &punctuation));
    let several = |key: &str, same: &dyn Fn(&Value, &Value) -> bool| marks.iter().any(|c| { let m = c[key].as_array().unwrap(); m.iter().enumerate().any(|(i, a)| m[i + 1..].iter().any(|b| a["line"] == b["line"] && same(a, b))) });
    assert!(several("marks", &|a, b| a["reference"] != b["reference"]), "no case of several `spec:` marks on a line");
    assert!(several("marks", &|a, b| a["reference"] == b["reference"] && a["method"] != b["method"]), "no case of a list of methods in a mark");
    assert!(several("implements", &|_, _| true), "no case of several references in an `implements:` mark");

    let implements_openers: BTreeSet<String> = marks.iter().flat_map(|c| {
        let text = c["text"].as_str().unwrap();
        c["implements"].as_array().unwrap().iter().filter_map(|m| opener_of(crate::impact::OPENERS, text.lines().nth(m["line"].as_u64().unwrap() as usize - 1)?.trim_start(), false)).collect::<Vec<_>>()
    }).collect();
    missing.extend(lacking("comment opener of an `implements:` mark", crate::impact::OPENERS.iter().map(|o| o.to_string()), &implements_openers));
    for closer in crate::coverage::MARK_CLOSERS {
        let held = marks.iter().any(|c| c["implements"].as_array().unwrap().iter().any(|m| c["text"].as_str().unwrap().lines().nth(m["line"].as_u64().unwrap() as usize - 1).is_some_and(|l| l.trim_end().ends_with(closer))));
        assert!(held, "no case of an `implements:` mark closed by `{closer}`");
    }

    let files: Vec<(&str, &str)> = folders.iter().flat_map(|c| c["files"].as_object().unwrap().iter().map(|(p, t)| (p.as_str(), t.as_str().unwrap()))).collect();
    let ignore_files: BTreeSet<String> = [crate::folder::IGNORE_FILE, ".gitignore"].iter().flat_map(|name| {
        let at_root = files.iter().any(|(p, _)| p == name);
        let nested = files.iter().any(|(p, _)| p.ends_with(&format!("/{name}")));
        [at_root.then(|| format!("{name}")), nested.then(|| format!("{name} below the root"))].into_iter().flatten().collect::<Vec<_>>()
    }).collect();
    for name in [crate::folder::IGNORE_FILE, ".gitignore"] {
        missing.extend(lacking("ignore file", [name.to_string(), format!("{name} below the root")], &ignore_files));
    }
    for pattern in crate::folder::DEFAULT_EXCLUSIONS {
        let mut builder = ignore::gitignore::GitignoreBuilder::new("/");
        builder.add_line(None, pattern).unwrap();
        let matcher = builder.build().unwrap();
        let left_out = folders.iter().any(|c| {
            let counted = strings(c["counted"].as_array().unwrap());
            c["files"].as_object().unwrap().keys().any(|p| !counted.contains(p) && matcher.matched_path_or_any_parents(format!("/{p}"), false).is_ignore())
        });
        assert!(left_out, "no case of a file left out by the default exclusion `{pattern}`");
    }
    for folder in [true, false] {
        let brought_back = |(p, t): &(&str, &str)| p.ends_with(".probataignore") && t.lines().any(|l| l.strip_prefix('!').is_some_and(|x| crate::folder::DEFAULT_EXCLUSIONS.contains(&x) && x.ends_with('/') == folder));
        assert!(files.iter().any(brought_back), "no case of a `.probataignore` that brings back a default exclusion that is {}", if folder { "a folder" } else { "a file" });
    }
    for state in [crate::folder::STATE_DIR, ".git"] {
        assert!(folders.iter().any(|c| c["files"].as_object().unwrap().keys().any(|p| p.starts_with(&format!("{state}/")))), "no case of a file in `{state}/` at the root");
        assert!(folders.iter().any(|c| c["files"].as_object().unwrap().keys().any(|p| p.contains(&format!("/{state}/")))), "no case of a file in `{state}/` below the root");
    }

    let specs: Vec<&str> = projects.iter().flat_map(|c| c["project"].as_object().unwrap().iter().filter(|(p, _)| p.ends_with(".probata")).map(|(_, t)| t.as_str().unwrap())).collect();
    for setting in crate::methods::RUNNER_SETTINGS {
        assert!(specs.iter().any(|t| t.contains(&format!("{setting}:"))), "no case of the runner setting `{setting}`");
    }
    assert!(specs.iter().any(|t| t.contains(" uses ")), "no case of a method of a package");
    assert!(missing.is_empty(), "{}", missing.join("\n"));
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
    fill("marks.json", &|case| marks_read(case));
    fill("canonical-json.json", &|case| vec![("h", json!(crate::methods::digest(case["value"].clone())))]);
}
