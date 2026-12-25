// implements: library
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::verify::tests::{repo, stage};
use crate::{Source, Workspace, baseline, read};

const BILLING: &str = "# Refunds, in plain words: «reembolso» is a refund.\nFeature: Billing\n\n  @unit\n  Scenario: Reembolso rápido\n    When un comprador pide el reembolso\n    Then se paga en 48 horas — sin excepciones\n";

const ORDERS: &str = "Feature: Orders\n";

/// A machine with a state nobody reaches: W104 on purpose.
const ORDERS_MACHINE: &str = "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid\", \"lost\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n";

const METHODS: &str = "[method.unit]\n\n[method.manual]\n\n[runner.unit]\npath = \"tools/marker.sh\"\n";

const MARKER: &str = "#!/bin/sh\ntouch \"$(dirname \"$0\")/../ran\"\n";

fn project(name: &str) -> PathBuf {
    let root = repo(name, &[
        ("specs/probata.toml", METHODS),
        ("specs/billing.feature", BILLING),
        ("specs/orders.feature", ORDERS),
        ("specs/orders.toml", ORDERS_MACHINE),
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

    let billing = root.join("specs/billing.feature").display().to_string();
    let orders = root.join("specs/orders.feature").display().to_string();
    let machine = root.join("specs/orders.toml").display().to_string();
    let retitled = BILLING.replace("Reembolso rápido", "Reembolso en dos días");
    let proposal = [(billing.clone(), Some(retitled.clone())), (orders.clone(), None), (machine.clone(), None)];
    let over_commit = read(&Source::Proposed { base: &Source::Commit("HEAD"), files: &proposal }, &specs, &root).unwrap();
    let over_folder = read(&Source::Proposed { base: &Source::Folder, files: &proposal }, &specs, &root).unwrap();
    std::fs::write(&billing, &retitled).unwrap();
    std::fs::remove_file(&orders).unwrap();
    std::fs::remove_file(&machine).unwrap();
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
    let stray = ["examples/demo.feature", "specs/target/tmp.feature", "specs/.drafts/x.feature", "specs/notes.txt"];
    let mut proposal: Vec<(String, Option<String>)> = stray.iter().map(|n| (at(*n), Some("Feature: Stray\n".to_string()))).collect();
    proposal.push((at("specs/orders.feature"), None));
    proposal.push((at("archive/orders.feature"), Some(ORDERS.to_string())));
    proposal.push((at("specs/lonely.toml"), Some("depends = [\"billing\"]\n".to_string())));
    proposal.push((at("specs/extra/shipping.feature"), Some("Feature: Shipping\n".to_string())));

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
    assert_eq!(files, [root.join("specs/billing.feature"), root.join("specs/extra/shipping.feature"), root.join("specs/probata.toml")]);
    assert!(!over.model.components.contains_key("orders") && !over.model.components.contains_key("stray"));
    let warned: Vec<&str> = over.diags.iter().filter(|d| d.code == "W114").map(|d| d.file.as_str()).collect();
    let mut expected: Vec<String> = stray.iter().chain(["archive/orders.feature"].iter()).map(|n| at(*n)).collect();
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
    let proposal = [(root.join("specs/new.feature").display().to_string(), Some("Feature: New\n".to_string()))];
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

/// Passes every check but those of `shipping`, and writes the ones it was asked for.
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

/// Leaves the runner of a fixture executable and reads its specs.
fn with_runner(root: &Path) -> Workspace {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.join("tools/runner.py"), std::fs::Permissions::from_mode(0o755)).unwrap();
    read(&Source::Folder, &[root.join("specs")], root).unwrap()
}

// spec: library/programs-can-use-probata-as-a-library/run-the-checks-of-one-component [unit]
#[test]
fn running_one_component_runs_only_its_checks() {
    let root = repo("one-component", &[
        ("specs/probata.toml", "[method.unit]\n\n[runner.unit]\npath = \"tools/runner.py\"\ninputs = [\"state.txt\"]\n"),
        ("specs/billing.feature", "Feature: Billing\n\n  @unit\n  Scenario: Refund\n    When a buyer asks\n    Then it is paid\n"),
        ("specs/shipping.feature", "Feature: Shipping\n\n  @unit\n  Scenario: Label\n    When a parcel leaves\n    Then its label carries the address\n"),
        ("src/refund_test.rs", concat!("// ", "spec: billing/refund [unit]\n")),
        ("src/label_test.rs", concat!("// ", "spec: shipping/label [unit]\n")),
        ("state.txt", "ok\n"),
        ("tools/runner.py", RUNNER),
    ]);
    let ws = with_runner(&root);

    let refused = ws.validate(&root, crate::Validation::Run { all: false, component: Some("returns"), report: None });
    assert!(refused.is_err_and(|e| e.contains("returns")));
    assert!(!root.join("asked.txt").exists(), "a check ran for a component the specs do not declare");

    let validated = ws.validate(&root, crate::Validation::Run { all: false, component: Some("billing"), report: None }).unwrap();
    assert!(!validated.runs.is_empty() && validated.runs.iter().all(|r| r.passed), "{:?}", validated.runs.iter().map(|r| (&r.file, r.passed, &r.detail)).collect::<Vec<_>>());
    let asked = std::fs::read_to_string(root.join("asked.txt")).unwrap();
    assert!(asked.lines().all(|id| id.starts_with("billing/")), "{asked}");
    let ledger = crate::ledger::store::open(&root).unwrap();
    let states = |component: &str| crate::ledger::lines::states(&ledger, component).unwrap().len();
    assert_eq!((states("billing"), states("shipping")), (1, 0), "shipping's check reached the ledger");
    let left: Vec<_> = validated.items.iter().filter(|i| i.method.as_deref() == Some("unit")).map(|i| i.subject.as_str()).collect();
    assert_eq!(left, ["shipping/label"]);

    let whole = ws.validate(&root, crate::Validation::Run { all: false, component: None, report: None }).unwrap();
    assert!(whole.runs.iter().any(|r| !r.passed), "the whole project runs shipping's failing check");
    assert_eq!((states("billing"), states("shipping")), (1, 0), "a component with a failing check has no state in the ledger");
    let _ = std::fs::remove_dir_all(&root);
}

const SHOP_METHODS: &str = "[method.unit]\n\n[method.lint]\n\n[method.manual]\n\n[method.look]\njudged = \"capture\"\nby = \"person\"\n\n[runner.unit]\npath = \"tools/runner.py\"\ninputs = [\"state.txt\"]\n";

const SHOP: &str = "Feature: Shop

  @unit
  Scenario: Charge
    When an order is paid
    Then the card is charged once

  @unit
  Scenario: Receipt
    When an order is paid
    Then a receipt is sent

  @unit
  Scenario: Refund
    When a buyer asks
    Then it is paid

  @lint
  Scenario: Wording
    When a label is written
    Then it has no jargon

  @manual
  Scenario: Packing
    When a parcel is packed
    Then it looks tidy

  @look
  Scenario: Badge
    Evidence: shots/badge*.png
    When an order ships
    Then the badge says shipped

  @look
  Scenario: Banner
    Evidence: shots/banner*.png
    When a sale starts
    Then the banner shows it

  Rule: Parcels arrive

    @unit
    Scenario: Label
      When a parcel leaves
      Then its label carries the address
";

const SHOP_MACHINE: &str = "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n";

/// A shop with a check of every kind: run, judged, then one test edited.
fn shop(name: &str) -> (PathBuf, Workspace) {
    let root = repo(name, &[
        ("specs/probata.toml", SHOP_METHODS),
        ("specs/shop.feature", SHOP),
        ("specs/shop.toml", SHOP_MACHINE),
        ("src/charge_test.rs", concat!("// ", "spec: shop/charge [unit]\n")),
        ("src/receipt_test.rs", concat!("// ", "spec: shop/receipt [unit]\n")),
        ("src/wording_test.rs", concat!("// ", "spec: shop/wording [lint]\n")),
        ("src/label_test.rs", concat!("// ", "spec: shop/parcels-arrive/label [unit]\n")),
        ("src/pay_test.rs", concat!("// ", "spec: shop/Order/pay [unit]\n")),
        ("shots/badge.png", "shipped"),
        ("state.txt", "ok\n"),
        ("tools/runner.py", RUNNER),
    ]);
    let ws = with_runner(&root);
    let ran = ws.validate(&root, crate::Validation::Run { all: false, component: None, report: None }).unwrap().runs;
    assert!(ran.iter().all(|r| r.passed), "{ran:?}");
    ws.judge(&root, &by_hand("shop/badge", "judgment")).unwrap();
    ws.judge(&root, &by_hand("shop/parcels-arrive", "composition")).unwrap();
    std::fs::write(root.join("src/receipt_test.rs"), concat!("// ", "spec: shop/receipt [unit]\n// edited\n")).unwrap();
    (root, ws)
}

fn by_hand(reference: &str, kind: &str) -> crate::verify::JudgeArgs {
    let look = kind == "judgment";
    crate::verify::JudgeArgs {
        reference: reference.into(),
        kind: kind.into(),
        verdict: "met".into(),
        reasoning: "read it".into(),
        nearest_wrong: Some("a parcel without an address".into()),
        method: look.then(|| "look".into()),
        by: look.then(|| "person".into()),
        on: None,
        model: None,
    }
}

/// The ledger file of a check, as the ledger lays them out.
fn ledger_key(check: &crate::verify::Check) -> String {
    let (component, unit) = check.subject.split_once('/').unwrap();
    match &check.method {
        Some(method) => format!("{component}/methods/{unit}/{method}.json"),
        None => format!("{component}/composition/{unit}.json"),
    }
}

// spec: library/programs-can-use-probata-as-a-library/list-every-check-with-its-fingerprint [unit]
#[test]
fn every_check_is_listed_with_the_fingerprint_the_ledger_records() {
    let (root, ws) = shop("every-check");
    std::fs::remove_file(root.join("asked.txt")).unwrap();
    let before = tree(&root);
    let checks = ws.checks(&root).unwrap();
    assert_eq!(tree(&root), before, "listing wrote a file or ran a check");

    let seen: Vec<_> = checks.iter().map(|c| (c.subject.as_str(), c.method.as_deref(), c.kind, c.state, c.fingerprint.is_some())).collect();
    assert_eq!(seen, [
        ("shop/charge", Some("unit"), "test", "stale", true),
        ("shop/receipt", Some("unit"), "test", "stale", true),
        ("shop/refund", Some("unit"), "untested", "missing", false),
        ("shop/wording", Some("lint"), "unrun", "missing", false),
        ("shop/packing", Some("manual"), "manual", "advice", false),
        ("shop/badge", Some("look"), "judgment", "valid", true),
        ("shop/banner", Some("look"), "judgment", "missing", false),
        ("shop/parcels-arrive", None, "composition", "valid", true),
        ("shop/parcels-arrive/label", Some("unit"), "test", "stale", true),
        ("shop/Order/pay", Some("unit"), "test", "stale", true),
    ]);
    for c in &checks {
        assert_eq!(c.by.as_deref(), (c.method.as_deref() == Some("look")).then_some("person"), "{c:?}");
        assert_eq!(c.evidence, if c.subject == "shop/badge" { vec!["shots/badge.png"] } else { vec![] }, "{c:?}");
    }
    assert_eq!(checks[0].read, ["src/charge_test.rs:1"]);
    let rests_on = |at: usize| checks[at].inputs.iter().map(|i| (i.role.as_str(), i.id.as_str())).collect::<Vec<_>>();
    assert_eq!(rests_on(0), [
        ("check", "shop/Order/pay[unit]"), ("check", "shop/charge[unit]"), ("check", "shop/parcels-arrive/label[unit]"), ("check", "shop/receipt[unit]"), ("check", "shop/wording[lint]"),
        ("meaning", "shop/Order/pay"), ("meaning", "shop/badge"), ("meaning", "shop/banner"), ("meaning", "shop/charge"), ("meaning", "shop/packing"),
        ("meaning", "shop/parcels-arrive"), ("meaning", "shop/parcels-arrive/label"), ("meaning", "shop/receipt"), ("meaning", "shop/refund"), ("meaning", "shop/wording"),
        ("method", "unit"), ("runner", "tools/runner.py"), ("runner-input", "state.txt"),
        ("test", "src/charge_test.rs"), ("test", "src/label_test.rs"), ("test", "src/pay_test.rs"), ("test", "src/receipt_test.rs"), ("test", "src/wording_test.rs"),
    ]);
    assert_eq!(rests_on(5), [("criteria", "rule"), ("evidence", "shots/badge.png"), ("meaning", "rule"), ("method", "look")]);
    assert_eq!(checks[1].changed, ["changed test src/receipt_test.rs"]);

    let ledger = crate::ledger::store::open(&root).unwrap();
    for c in checks.iter().filter(|c| c.fingerprint.is_some()) {
        let recorded = match c.kind {
            "test" => crate::ledger::lines::states(&ledger, "shop").unwrap().remove(0),
            _ => match ledger.read(&ledger_key(c)).unwrap() {
                Some(text) => serde_json::from_str::<crate::ledger::JudgedEntry>(&text).unwrap().entries.remove(0).fingerprint,
                None => continue,
            },
        };
        assert_eq!(c.fingerprint.as_ref() == Some(&recorded), c.state == "valid", "{c:?}");
    }

    let left = ws.validate(&root, crate::Validation::List).unwrap().items;
    let left: Vec<_> = left.iter().map(|i| (i.subject.as_str(), i.method.as_deref(), i.kind, i.state, &i.read, &i.changed)).collect();
    let pending: Vec<_> = checks.iter().filter(|c| c.state != "valid").map(|c| (c.subject.as_str(), c.method.as_deref(), c.kind, c.state, &c.read, &c.changed)).collect();
    assert_eq!(pending, left);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/say-which-results-the-remote-holds [unit]
#[test]
fn each_check_says_whether_the_remote_holds_its_result() {
    use crate::ledger::{self, store};
    let (root, ws) = shop("shared-checks");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&root).args(args).output().unwrap().status.success(), "{args:?}");
    let shared = || ws.checks(&root).unwrap().into_iter().filter(|c| c.fingerprint.is_some()).map(|c| (c.subject, c.state, c.shared)).collect::<Vec<_>>();
    assert!(shared().iter().all(|(_, _, shared)| shared.is_none()), "there is no remote");

    let remote = root.join(".git/remote.git");
    git(&["init", "-q", "--bare", remote.to_str().unwrap()]);
    git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    store::close(&root);
    assert!(shared().iter().all(|(_, _, shared)| *shared == Some(false)), "nothing was pushed yet");

    ledger::finish(&root).unwrap();
    let seen = shared();
    assert!(seen.iter().any(|(_, state, _)| *state == "stale"));
    for (subject, state, shared) in seen {
        assert_eq!(shared, Some(state == "valid"), "{subject} {state}");
    }
    assert!(ws.checks(&root).unwrap().iter().all(|c| c.fingerprint.is_some() || c.shared.is_none()));
    store::close(&root);
    let _ = std::fs::remove_dir_all(&root);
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

    assert!(crate::ledger::sharing(&root).unwrap().is_empty(), "a clone without a remote has nothing to share");
    assert!(!root.join("ran").exists(), "nothing ran but what was asked");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/every-operation-without-the-command-line [unit]
#[test]
fn a_verdict_is_not_recorded_over_specs_that_are_not_the_ones_on_disk() {
    let root = project("judge-old-specs");
    let specs = [root.join("specs")];
    let billing = root.join("specs/billing.feature").display().to_string();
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
        on: None,
        model: None,
    };
    let proposed = read(&Source::Proposed { base: &Source::Folder, files: &proposal }, &specs, &root).unwrap();
    std::fs::write(root.join("specs/billing.feature"), BILLING.replace("sin excepciones", "con excepciones")).unwrap();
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
    std::fs::write(root.join("specs/billing.feature"), b"Feature: \xff\n").unwrap();
    let ws = read(&Source::Folder, &specs, &root).unwrap();
    assert!(ws.diags.iter().any(|d| d.code == "P000"), "{:?}", ws.diags);
    let _ = std::fs::remove_dir_all(&root);
}

/// Three folders' worth of the same specs, one per source, each holding the spec `billing` written with CRLF.
fn crlf_project(name: &str, extra: &[(&str, &str)]) -> PathBuf {
    let crlf = BILLING.replace('\n', "\r\n");
    let mut files = vec![("specs/billing.feature", crlf.as_str())];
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
    let name = root.join("specs/billing.feature").display().to_string();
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
    let root = repo("encoding-commit", &[("specs/ok.feature", "Feature: Ok\n")]);
    std::fs::write(root.join("specs/bad.feature"), b"Feature: \xff\n").unwrap();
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
        ("specs/keep.feature", "Feature: Keep\n"),
        ("specs/draft/skip.feature", "Feature: Skip\n"),
        ("specs/draft/back.feature", "Feature: Back\n"),
        ("specs/.probataignore", "draft/\n!draft/back.feature\n"),
        ("specs/plain.feature", "Feature: Plain\n"),
        ("specs/.gitignore", "plain.feature\n"),
    ]);
    stage(&root, &["add", "-f", "-A"]);
    stage(&root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "specs"]);
    let specs = [root.join("specs")];
    let names = |source: &Source| crate::sources(source, &specs).unwrap().0.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    let proposal = [
        (root.join("specs/draft/new.feature").display().to_string(), Some("Feature: New\n".to_string())),
        (root.join("specs/plain.feature").display().to_string(), Some("Feature: Plain\n".to_string())),
    ];
    let path = |name: &str| root.join(name).display().to_string();
    assert_eq!(names(&Source::Folder), [path("specs/keep.feature")]);
    assert_eq!(crate::spec_files(&specs), [root.join("specs/keep.feature")]);
    let tracked = ["specs/draft/back.feature", "specs/draft/skip.feature", "specs/keep.feature", "specs/plain.feature"].map(path);
    assert_eq!(names(&Source::Commit("HEAD")), tracked);
    let proposed = Source::Proposed { base: &Source::Folder, files: &proposal };
    assert_eq!(names(&proposed), ["specs/draft/new.feature", "specs/keep.feature", "specs/plain.feature"].map(path));
    let _ = std::fs::remove_dir_all(&root);
}

/// Passes every check. In a worktree with `.probata/hold`, `lint` waits in the request `hold` names
/// until `.probata/go` exists, then fails when it was resolving, and `unit` is always cut short.
const HELD_RUNNER: &str = r#"#!/usr/bin/env python3
import json, sys, time
from pathlib import Path
req = json.load(sys.stdin)
hold, held, go = (Path(".probata") / n for n in ("hold", "held", "go"))
if hold.exists():
    if req["method"] == "unit":
        Path(".probata/asked-unit").touch()
        sys.exit("cut short")
    if hold.read_text() == req["request"]:
        held.touch()
        end = time.monotonic() + 30
        while not go.exists():
            if time.monotonic() > end:
                sys.exit("nobody let the held pass go")
            time.sleep(0.01)
        if req["request"] == "resolve":
            sys.exit("cannot resolve")
ids = [c["id"] for c in req["checks"]]
reply = {"protocol": "probata.methods/1"}
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "all", "satisfies": ids, "payload": {}}]
else:
    reply["results"] = [{"id": i, "passed": True, "detail": i} for i in ids]
print(json.dumps(reply))
"#;

const PENDING: crate::Validation = crate::Validation::Run { all: false, component: None, report: None };

/// Two worktrees of one repository, so one ledger. Removed when dropped, a failed test included.
struct Worktrees {
    slow: PathBuf,
    fast: PathBuf,
}

impl Drop for Worktrees {
    fn drop(&mut self) {
        for root in [&self.slow, &self.fast] {
            crate::ledger::store::close(root);
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// A rule that `lint` and `unit` check, in two worktrees.
fn two_worktrees(name: &str) -> Worktrees {
    let root = repo(name, &[
        (".gitignore", ".probata/\n"),
        ("specs/probata.toml", "[method.lint]\n\n[method.unit]\n\n[runner.lint]\npath = \"tools/runner.py\"\n\n[runner.unit]\npath = \"tools/runner.py\"\n"),
        ("specs/billing.feature", "Feature: Billing\n\n  @lint @unit\n  Scenario: Refund\n    When a buyer asks\n    Then it is paid\n"),
        ("src/refund_test.rs", concat!("// ", "spec: billing/refund [lint]\n// ", "spec: billing/refund [unit]\n")),
        ("tools/runner.py", HELD_RUNNER),
    ]);
    let trees = Worktrees { fast: root.with_extension("other"), slow: root };
    let (root, other) = (&trees.slow, &trees.fast);
    std::fs::create_dir_all(root.join(".probata")).unwrap();
    with_runner(root);
    stage(root, &["add", "-A"]);
    stage(root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "specs"]);
    let _ = std::fs::remove_dir_all(other);
    stage(root, &["worktree", "add", "-q", "--detach", other.to_str().unwrap()]);
    trees
}

/// Fails both checks of `billing/refund`, whatever was recorded of them.
fn fail_both(root: &Path) {
    let ws = with_runner(root);
    let cx = crate::verify::context(&ws.model, root).unwrap();
    let billing = &ws.model.components["billing"];
    crate::verify::evaluation(&cx, billing, "billing/refund").unwrap().unwrap().fail(&cx);
    cx.ledger().unwrap().save().unwrap();
    assert_eq!(unit_state(root), "unmet");
}

/// The state of `billing/refund [unit]`, as a new process reads it.
fn unit_state(root: &Path) -> &'static str {
    crate::ledger::store::close(root);
    let checks = with_runner(root).checks(root).unwrap();
    checks.iter().find(|c| c.method.as_deref() == Some("unit")).unwrap().state
}

/// Starts a pass in `slow`, held in the `request` of `lint`, runs a whole pass in `fast` meanwhile,
/// and lets the first one go on to its end.
fn overlap(slow: &Path, fast: &Path, request: &str) {
    let folder = slow.join(".probata");
    std::fs::write(folder.join("hold"), request).unwrap();
    std::thread::scope(|s| {
        let held = s.spawn(|| with_runner(slow).validate(slow, PENDING).unwrap());
        while !folder.join("held").exists() {
            assert!(!held.is_finished(), "the slow pass ended before it was held");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let runs = with_runner(fast).validate(fast, PENDING).unwrap().runs;
        assert!(!runs.is_empty() && runs.iter().all(|r| r.passed));
        std::fs::write(folder.join("go"), "").unwrap();
        held.join().unwrap();
    });
}

// spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/overlapping-runs-keep-each-other-s-passes [unit]
#[test]
fn a_pass_leaves_alone_what_another_passed_since_it_began() {
    let trees = two_worktrees("overlapping-passes");
    overlap(&trees.slow, &trees.fast, "run");
    assert_eq!(unit_state(&trees.slow), "valid", "the slow pass undid what the fast one passed");
    assert!(!trees.slow.join(".probata/asked-unit").exists(), "a check already passed ran again");
}

// spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/overlapping-runs-keep-each-other-s-passes [unit]
#[test]
fn a_pass_reads_the_ledger_again_before_it_retries_a_failure() {
    let trees = two_worktrees("overlapping-retry");
    with_runner(&trees.fast).validate(&trees.fast, PENDING).unwrap();
    fail_both(&trees.fast);
    overlap(&trees.slow, &trees.fast, "resolve");
    assert_eq!(unit_state(&trees.slow), "valid", "the slow pass undid what the fast one passed");
}

// spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/overlapping-runs-keep-each-other-s-passes [unit]
#[test]
fn a_check_started_over_and_cut_short_is_incomplete() {
    let trees = two_worktrees("recheck-cut-short");
    let root = &trees.slow;
    let ws = with_runner(root);
    let cut_short = |all| {
        std::fs::write(root.join(".probata/hold"), "").unwrap();
        ws.validate(root, crate::Validation::Run { all, component: None, report: None }).unwrap();
        std::fs::remove_file(root.join(".probata/hold")).unwrap();
        unit_state(root)
    };
    ws.validate(root, PENDING).unwrap();
    assert_eq!(unit_state(root), "valid");
    assert_eq!(cut_short(true), "incomplete", "a pass checked again");
    ws.validate(root, PENDING).unwrap();
    fail_both(root);
    assert_eq!(cut_short(false), "incomplete", "a failure retried");
}
