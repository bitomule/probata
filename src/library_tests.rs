// implements: library
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::verify::tests::{repo, stage};
use crate::{Source, Workspace, baseline, format, lint, merge_ledger, read};

const BILLING: &str = "# Refunds, in plain words: «reembolso» is a refund.\ncomponent billing;\n\nmethod unit;\nmethod manual;\n\nrunner unit \"tools/marker.sh\";\n\nrule \"Reembolso rápido\" {\n  when: \"un comprador pide el reembolso\"\n  then: \"se paga en 48 horas — sin excepciones\"\n  verify: [unit]\n}\n";

const ORDERS: &str = "component orders;\n\n# A lost order cannot be reached: W104 on purpose.\nmachine Order {\n  verify: [unit];\n  states placed*, paid, lost;\n  pay: placed -> paid;\n}\n";

const MARKER: &str = "#!/bin/sh\ntouch \"$(dirname \"$0\")/../ran\"\n";

fn project(name: &str) -> PathBuf {
    let root = repo(name, &[
        ("specs/billing.probata", BILLING),
        ("specs/orders.probata", ORDERS),
        ("src/refund.rs", "fn refund() {}\n"),
        ("tools/marker.sh", MARKER),
    ]);
    stage(&root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "specs"]);
    root
}

/// What a reader sees of a workspace: the model, the diagnostics and the files, in order.
fn seen(ws: &Workspace) -> (Value, Vec<String>, Vec<PathBuf>) {
    (serde_json::to_value(&ws.model).unwrap(), ws.diags.iter().map(|d| format!("{d}")).collect(), ws.files.clone())
}

/// Every file under `root` but git's own, with its bytes.
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(p: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                if e.file_name() != ".git" {
                    walk(&path, out);
                }
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, &mut out);
    out
}

// spec: library/programs-can-use-probata-as-a-library/read-from-a-folder-a-commit-or-proposed-files [unit]
#[test]
fn a_folder_a_commit_and_proposed_files_read_the_same() {
    let root = project("three-sources");
    let specs = [root.join("specs")];
    let folder = read(&Source::Folder, &specs, &root).unwrap();
    assert!(folder.diags.iter().any(|d| d.code == "W104"), "{:?}", folder.diags);
    assert!(folder.errors().next().is_none());
    assert_eq!(seen(&folder), seen(&read(&Source::Commit("HEAD"), &specs, &root).unwrap()));

    let billing = root.join("specs/billing.probata").display().to_string();
    let orders = root.join("specs/orders.probata").display().to_string();
    let retitled = BILLING.replace("Reembolso rápido", "Reembolso en dos días");
    let proposal = [(billing.clone(), Some(retitled.clone())), (orders.clone(), None)];
    let over_commit = read(&Source::Proposed { base: &Source::Commit("HEAD"), files: &proposal }, &specs, &root).unwrap();
    let over_folder = read(&Source::Proposed { base: &Source::Folder, files: &proposal }, &specs, &root).unwrap();
    std::fs::write(&billing, &retitled).unwrap();
    std::fs::remove_file(&orders).unwrap();
    let edited = read(&Source::Folder, &specs, &root).unwrap();
    assert!(edited.model.components.contains_key("billing") && !edited.model.components.contains_key("orders"));
    assert_eq!(seen(&over_commit), seen(&edited));
    assert_eq!(seen(&over_folder), seen(&read(&Source::Proposed { base: &Source::Folder, files: &[] }, &specs, &root).unwrap()));
    assert_eq!(seen(&over_folder), seen(&edited));
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/a-proposal-reads-only-what-the-folder-would [unit]
#[test]
fn a_proposal_reads_what_the_folder_reads_once_written() {
    let root = project("proposal-scope");
    let specs = [root.join("specs")];
    let at = |name: &str| root.join(name).display().to_string();
    let stray = ["examples/demo.probata", "specs/target/tmp.probata", "specs/.drafts/x.probata", "specs/notes.txt"];
    let mut proposal: Vec<(String, Option<String>)> = stray.iter().map(|n| (at(*n), Some("component stray;\n".to_string()))).collect();
    proposal.push((at("specs/orders.probata"), None));
    proposal.push((at("archive/orders.probata"), Some(ORDERS.to_string())));
    proposal.push((at("specs/extra/shipping.probata"), Some("component shipping;\n".to_string())));

    let over = read(&Source::Proposed { base: &Source::Folder, files: &proposal }, &specs, &root).unwrap();
    for (name, text) in &proposal {
        match text {
            Some(t) => {
                std::fs::create_dir_all(Path::new(name).parent().unwrap()).unwrap();
                std::fs::write(name, t).unwrap();
            }
            None => std::fs::remove_file(name).unwrap(),
        }
    }
    let written = read(&Source::Folder, &specs, &root).unwrap();

    let (model, _, files) = seen(&over);
    let (on_disk, disk_diags, disk_files) = seen(&written);
    assert_eq!(files, disk_files);
    assert_eq!(model, on_disk);
    let others: Vec<String> = over.diags.iter().filter(|d| d.code != "W114").map(|d| format!("{d}")).collect();
    assert_eq!(others, disk_diags);
    assert_eq!(files, [root.join("specs/billing.probata"), root.join("specs/extra/shipping.probata")]);
    assert!(!over.model.components.contains_key("orders") && !over.model.components.contains_key("stray"));
    let warned: Vec<&str> = over.diags.iter().filter(|d| d.code == "W114").map(|d| d.file.as_str()).collect();
    let mut expected: Vec<String> = stray.iter().chain(["archive/orders.probata"].iter()).map(|n| at(*n)).collect();
    expected.sort();
    assert_eq!(warned, expected, "{:?}", over.diags);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/reading-runs-and-writes-nothing [unit]
#[test]
fn reading_runs_nothing_and_writes_nothing() {
    let root = project("read-only");
    let specs = [root.join("specs")];
    let before = tree(&root);
    let proposal = [(root.join("specs/new.probata").display().to_string(), Some("component new;\n".to_string()))];
    for source in [Source::Folder, Source::Commit("HEAD"), Source::Proposed { base: &Source::Commit("HEAD"), files: &proposal }] {
        let ws = read(&source, &specs, &root).unwrap();
        assert!(ws.model.runners.contains_key("unit"));
        let _ = baseline(&source, &specs, "HEAD").unwrap();
    }
    assert!(!root.join("ran").exists(), "a runner ran while reading");
    assert_eq!(tree(&root), before, "reading wrote a file");
    let status = std::process::Command::new("git").arg("-C").arg(&root).args(["status", "--porcelain"]).output().unwrap();
    assert!(status.stdout.is_empty(), "{}", String::from_utf8_lossy(&status.stdout));
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/run-the-checks-of-one-component [unit]
#[test]
fn running_one_component_runs_only_its_checks() {
    use std::os::unix::fs::PermissionsExt;
    const RUNNER: &str = r#"#!/usr/bin/env python3
import json, sys
req = json.load(sys.stdin)
ids = sorted(c["id"] for c in req["checks"])
with open("asked.txt", "a") as f:
    f.write("".join(i + "\n" for i in ids))
reply = {"protocol": "probata.methods/1"}
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "all", "satisfies": ids, "inputs": ["state.txt"], "payload": {}}]
else:
    reply["results"] = [{"id": i, "passed": not i.startswith("shipping/"), "detail": i} for i in ids]
print(json.dumps(reply))
"#;
    let root = repo("one-component", &[
        ("specs/billing.probata", "component billing;\n\nmethod unit;\n\nrunner unit \"tools/runner.py\" {\n  inputs: [\"state.txt\"]\n}\n\nrule \"Refund\" {\n  when: \"a buyer asks\"\n  then: \"it is paid\"\n  verify: [unit]\n}\n"),
        ("specs/shipping.probata", "component shipping;\n\nrule \"Label\" {\n  when: \"a parcel leaves\"\n  then: \"its label carries the address\"\n  verify: [unit]\n}\n"),
        ("src/refund_test.rs", "// spec: billing/refund [unit]\n"),
        ("src/label_test.rs", "// spec: shipping/label [unit]\n"),
        ("state.txt", "ok\n"),
        ("tools/runner.py", RUNNER),
    ]);
    std::fs::set_permissions(root.join("tools/runner.py"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();

    let refused = ws.validate(&root, crate::Validation::Run { all: false, component: Some("returns"), report: None });
    assert!(refused.is_err_and(|e| e.contains("returns")));
    assert!(!root.join("asked.txt").exists(), "a check ran for a component the specs do not declare");

    let validated = ws.validate(&root, crate::Validation::Run { all: false, component: Some("billing"), report: None }).unwrap();
    assert!(!validated.runs.is_empty() && validated.runs.iter().all(|r| r.passed), "{:?}", validated.runs.iter().map(|r| (&r.file, r.passed, &r.detail)).collect::<Vec<_>>());
    let asked = std::fs::read_to_string(root.join("asked.txt")).unwrap();
    assert!(asked.lines().all(|id| id.starts_with("billing/")), "{asked}");
    assert!(root.join(".probata/ledger/billing").exists());
    assert!(!root.join(".probata/ledger/shipping").exists(), "shipping's check reached the ledger");
    let left: Vec<_> = validated.items.iter().filter(|i| i.method.as_deref() == Some("unit")).map(|i| i.subject.as_str()).collect();
    assert_eq!(left, ["shipping/label"]);

    let whole = ws.validate(&root, crate::Validation::Run { all: false, component: None, report: None }).unwrap();
    assert!(whole.runs.iter().any(|r| !r.passed), "the whole project runs shipping's failing check");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/write-what-it-read [unit]
#[test]
fn writing_back_keeps_comments_unicode_and_meaning() {
    let messy = BILLING.replace("rule \"Reembolso rápido\" {\n  when:", "rule \"Reembolso rápido\"   {\n\n\n  when:").replace("component billing", "component   billing")
        + "\n\n\n# The end, with «comillas» and ñ.\n";
    let once = format(&messy).unwrap();
    assert_ne!(once, messy);
    for kept in ["# Refunds, in plain words: «reembolso» is a refund.", "Reembolso rápido", "48 horas — sin excepciones", "# The end, with «comillas» and ñ."] {
        assert!(once.contains(kept), "lost `{kept}`:\n{once}");
    }
    assert_eq!(format(&once).unwrap(), once, "the canonical text is a fixed point");
    let (before, _) = crate::analyze(&[("b.probata".into(), messy)]);
    let base = crate::changes::Baseline { rev: "read".into(), model: before, errors: 0 };
    let (after, diags) = crate::analyze(&[("b.probata".into(), once)]);
    assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
    let counts = &crate::changes::summary(&base, &after, None)["counts"];
    assert_eq!(counts["rules"]["unchanged"], json!(1), "{counts}");
    assert_eq!(counts["components"]["unchanged"], json!(1), "{counts}");
    assert!(format("component x {\n").is_err(), "a text that does not parse is not rewritten");
}

// spec: library/programs-can-use-probata-as-a-library/every-operation-without-the-command-line [unit]
#[test]
fn every_operation_runs_from_the_library() {
    let root = project("operations");
    let specs = [root.join("specs")];
    let ws = read(&Source::Folder, &specs, &root).unwrap();
    let checked = ws.check();
    assert!(checked.iter().any(|d| d.code == "W104"), "{checked:?}");

    let items = ws.validate(&root, crate::Validation::List).unwrap().items;
    assert!(items.iter().any(|i| i.subject.starts_with("billing/reembolso-rapido")), "{:?}", items.iter().map(|i| &i.subject).collect::<Vec<_>>());
    assert!(!ws.status(&root).unwrap().is_empty());
    let graph = ws.graph(&root, None).unwrap();
    assert_eq!(graph["schema"], json!("probata.graph/0"));
    assert!(!ws.views(&root, None, None)["views"].as_array().unwrap().is_empty());

    let base = baseline(&Source::Commit("HEAD"), &specs, "HEAD").unwrap();
    let diff = ws.diff(&root, &base);
    assert_eq!(diff["counts"]["rules"]["unchanged"], json!(1), "{diff}");
    let context = ws.context(&root, &crate::context::Scope::Component("billing".into())).unwrap();
    assert_eq!(context["schema"], json!("probata.context/0"));

    let entry = |fingerprint: &str| json!({ "format": 1, "entries": [ { "fingerprint": fingerprint, "verdict": "met" } ] }).to_string();
    let joined: Value = serde_json::from_str(&merge_ledger(&entry("a"), &entry("b")).unwrap()).unwrap();
    assert_eq!(joined["entries"].as_array().unwrap().len(), 2, "{joined}");
    assert!(merge_ledger("{", &entry("b")).unwrap_err().starts_with("invalid_ledger"));
    assert!(!root.join("ran").exists(), "nothing ran but what was asked");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/every-operation-without-the-command-line [unit]
#[test]
fn a_verdict_is_not_recorded_over_specs_that_are_not_the_ones_on_disk() {
    let root = project("judge-old-specs");
    let specs = [root.join("specs")];
    let billing = root.join("specs/billing.probata").display().to_string();
    let retitled = BILLING.replace("Reembolso rápido", "Reembolso en dos días");
    let proposal = [(billing, Some(retitled))];
    let args = crate::verify::JudgeArgs {
        reference: "billing/reembolso-rapido".into(),
        kind: "adequate".into(),
        verdict: "met".into(),
        reasoning: "the tests check it".into(),
        nearest_wrong: Some("a test that checks nothing".into()),
        method: None,
        by: None,
    };
    let proposed = read(&Source::Proposed { base: &Source::Folder, files: &proposal }, &specs, &root).unwrap();
    std::fs::write(root.join("specs/billing.probata"), BILLING.replace("sin excepciones", "con excepciones")).unwrap();
    let committed = read(&Source::Commit("HEAD"), &specs, &root).unwrap();
    for ws in [proposed, committed] {
        let before = tree(&root);
        let error = ws.judge(&root, &args).unwrap_err();
        assert_eq!(error, "specs changed during verification, run probata validate again");
        assert_eq!(before, tree(&root), "nothing was written");
    }
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/leaves-the-json-of-the-program-alone [unit]
#[test]
fn objects_of_a_program_keep_their_key_order() {
    let mut object = json!({"b": 1, "a": 2, "c": 3});
    object.as_object_mut().unwrap().remove("b");
    assert_eq!(object.to_string(), r#"{"a":2,"c":3}"#);
}

// spec: library/programs-can-use-probata-as-a-library/read-from-a-folder-a-commit-or-proposed-files [unit]
#[test]
fn a_spec_that_is_not_utf8_is_p000() {
    let root = project("encoding");
    let specs = [root.join("specs")];
    std::fs::write(root.join("specs/billing.probata"), b"component \xff;\n").unwrap();
    let ws = read(&Source::Folder, &specs, &root).unwrap();
    assert!(ws.diags.iter().any(|d| d.code == "P000"), "{:?}", ws.diags);
    let _ = std::fs::remove_dir_all(&root);
}

/// Three folders' worth of the same specs, one per source, each holding the spec `billing` written with CRLF.
fn crlf_project(name: &str, extra: &[(&str, &str)]) -> PathBuf {
    let crlf = BILLING.replace('\n', "\r\n");
    let mut files = vec![("specs/billing.probata", crlf.as_str())];
    files.extend_from_slice(extra);
    let root = repo(name, &files);
    stage(&root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "specs"]);
    root
}

// spec: library/programs-can-use-probata-as-a-library/read-from-a-folder-a-commit-or-proposed-files [unit]
#[test]
fn the_three_sources_read_crlf_as_lf() {
    let root = crlf_project("crlf-sources", &[]);
    let specs = [root.join("specs")];
    let name = root.join("specs/billing.probata").display().to_string();
    let proposal = [(name.clone(), Some(BILLING.replace('\n', "\r\n")))];
    for source in [Source::Folder, Source::Commit("HEAD"), Source::Proposed { base: &Source::Folder, files: &proposal }] {
        let (texts, diags) = crate::sources(&source, &specs).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(texts, [(name.clone(), BILLING.to_string())]);
    }
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/read-from-a-folder-a-commit-or-proposed-files [unit]
#[test]
fn a_spec_of_a_commit_that_is_not_utf8_is_p000_as_in_a_folder() {
    let root = repo("encoding-commit", &[("specs/ok.probata", "component ok;\n")]);
    std::fs::write(root.join("specs/bad.probata"), b"component \xff;\n").unwrap();
    stage(&root, &["add", "-A"]);
    stage(&root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "specs"]);
    let specs = [root.join("specs")];
    let from_folder = crate::sources(&Source::Folder, &specs).unwrap();
    let from_commit = crate::sources(&Source::Commit("HEAD"), &specs).unwrap();
    assert_eq!(from_commit.0, from_folder.0);
    let codes = |(_, diags): &(Vec<(String, String)>, Vec<crate::diag::Diagnostic>)| diags.iter().map(|d| (d.code.to_string(), d.file.clone())).collect::<Vec<_>>();
    assert_eq!(codes(&from_commit), codes(&from_folder));
    assert_eq!(codes(&from_folder).len(), 1, "{:?}", codes(&from_folder));
    let base = baseline(&Source::Commit("HEAD"), &specs, "HEAD").unwrap();
    assert_eq!(base.errors, 1);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/read-from-a-folder-a-commit-or-proposed-files [unit]
#[test]
fn only_the_walk_of_a_folder_applies_ignore_files() {
    let root = repo("ignored-specs", &[
        ("specs/keep.probata", "component keep;\n"),
        ("specs/draft/skip.probata", "component skip;\n"),
        ("specs/draft/back.probata", "component back;\n"),
        ("specs/.probataignore", "draft/\n!draft/back.probata\n"),
        ("specs/plain.probata", "component plain;\n"),
        ("specs/.gitignore", "plain.probata\n"),
    ]);
    stage(&root, &["add", "-f", "-A"]);
    stage(&root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "specs"]);
    let specs = [root.join("specs")];
    let names = |source: &Source| crate::sources(source, &specs).unwrap().0.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    let proposal = [
        (root.join("specs/draft/new.probata").display().to_string(), Some("component new;\n".to_string())),
        (root.join("specs/plain.probata").display().to_string(), Some("component plain;\n".to_string())),
    ];
    let path = |name: &str| root.join(name).display().to_string();
    assert_eq!(names(&Source::Folder), [path("specs/keep.probata")]);
    assert_eq!(crate::spec_files(&specs), [root.join("specs/keep.probata")]);
    let tracked = ["specs/draft/back.probata", "specs/draft/skip.probata", "specs/keep.probata", "specs/plain.probata"].map(path);
    assert_eq!(names(&Source::Commit("HEAD")), tracked);
    let proposed = Source::Proposed { base: &Source::Folder, files: &proposal };
    assert_eq!(names(&proposed), ["specs/draft/new.probata", "specs/keep.probata", "specs/plain.probata"].map(path));
    let _ = std::fs::remove_dir_all(&root);
}
