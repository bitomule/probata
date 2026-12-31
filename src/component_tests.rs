// implements: verification
//! What a change reopens, end to end through the library: a shop that depends on the payments,
//! which depend on the bank, each with tests, a parent rule and code of its own.

use std::path::{Path, PathBuf};

use crate::ledger::local::{Outcome, Tested};
use crate::ledger::{runs, store};
use crate::verify::{JudgeArgs, State};
use crate::verify::tests::{repo, stage};
use crate::{Source, Validation, Workspace, read};

const METHODS: &str = "[runner.unit]\npath = \"tools/runner.py\"\n";

const RUNNER: &str = r#"#!/usr/bin/env python3
import json, pathlib, sys
q = json.load(sys.stdin)
ids = [c["id"] for c in q["checks"]]
reply = {"protocol": q["protocol"]}
if q["request"] == "resolve":
    reply["tasks"] = [{"id": "all", "satisfies": ids, "payload": None}]
else:
    failing = pathlib.Path("failing.txt")
    broken = failing.read_text().split() if failing.exists() else []
    reply["results"] = [{"id": i, "passed": i not in broken, "detail": "ran"} for i in ids]
print(json.dumps(reply))
"#;

const SHOP: &str = "Feature: Shop\n\n  @unit\n  Scenario: Hold\n    When a buyer pays\n    Then the payment is held\n\n  @unit\n  Scenario: Refund\n    When a buyer asks for a refund\n    Then it is paid\n\n  Rule: Checkout\n    Background:\n      Given a basket with one item\n\n    @unit\n    Scenario: Receipt\n      When an order is placed\n      Then a receipt is sent\n";

const PAY: &str = "Feature: Pay\n\n  Rule: Charge\n\n    @unit\n    Scenario: Once\n      When a card pays\n      Then it is charged once\n";

const BANK: &str = "Feature: Bank\n\n  @unit\n  Scenario: Transfer\n    When money moves\n    Then both sides agree\n";

fn project(name: &str, extra: &[(&str, &str)]) -> (PathBuf, Workspace) {
    use std::os::unix::fs::PermissionsExt;
    let mut files = vec![
        ("specs/probata.toml", METHODS),
        ("specs/shop.feature", SHOP),
        ("specs/shop.toml", "depends = [\"pay\"]\n"),
        ("specs/pay.feature", PAY),
        ("specs/pay.toml", "depends = [\"bank\"]\n"),
        ("specs/bank.feature", BANK),
        ("src/hold.rs", concat!("// ", "implements: shop/hold\nfn hold() {}\n")),
        ("src/refund.rs", concat!("// ", "implements: shop/refund\nfn refund() {}\n")),
        ("src/charge.rs", concat!("// ", "implements: pay\nfn charge() {}\n")),
        ("src/bank.rs", concat!("// ", "implements: bank/transfer\nfn transfer() {}\n")),
        ("src/loose.rs", "fn loose() {}\n"),
        ("tests/hold.rs", concat!("// ", "spec: shop/hold\nfn holds() {}\n")),
        ("tests/refund.rs", concat!("// ", "spec: shop/refund\nfn refunds() {}\n")),
        ("tests/receipt.rs", concat!("// ", "spec: shop/checkout/receipt\nfn sends() {}\n")),
        ("tests/once.rs", concat!("// ", "spec: pay/charge/once\nfn once() {}\n")),
        ("tests/bank.rs", concat!("// ", "spec: bank/transfer\nfn moves() {}\n")),
        ("tools/runner.py", RUNNER),
        (".gitignore", "failing.txt\n"),
    ];
    files.extend_from_slice(extra);
    let root = repo(name, &files);
    std::fs::set_permissions(root.join("tools/runner.py"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let ws = specs(&root);
    assert!(ws.errors().next().is_none(), "{:?}", ws.diags);
    (root, ws)
}

fn specs(root: &Path) -> Workspace {
    read(&Source::Folder, &[root.join("specs")], root).unwrap()
}

fn run(root: &Path) -> Vec<(String, bool)> {
    let how = Validation::Run { all: false, component: None, report: None };
    let mut ran: Vec<_> = specs(root).validate(root, how).unwrap().runs.into_iter().map(|r| (r.file, r.passed)).collect();
    ran.sort();
    ran
}

/// A project whose every test passed.
fn verified(name: &str) -> PathBuf {
    let (root, _) = project(name, &[]);
    assert_eq!(run(&root).len(), 5);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    root
}

/// What the last validation and what changed since say is left, when that is enough.
fn from_the_last(root: &Path) -> Option<serde_json::Value> {
    crate::pending(root, &[root.join("specs")]).map(|items| serde_json::json!(items))
}

/// What is left to do. Every test here also checks that what the last validation gives, when it gives
/// anything, is what validating the whole project gives.
fn items(root: &Path) -> Vec<crate::verify::Item> {
    let quick = from_the_last(root);
    let whole = specs(root).validate(root, Validation::List).unwrap().items;
    if let Some(quick) = quick {
        assert_eq!(quick, serde_json::json!(whole));
    }
    whole
}

/// `items`, given by the last validation.
fn items_at_once(root: &Path, after: &str) -> Vec<crate::verify::Item> {
    assert!(from_the_last(root).is_some(), "{after}: the whole project was validated");
    items(root)
}

/// What is left to do, with its state.
fn pending(root: &Path) -> Vec<(String, &'static str)> {
    items(root).into_iter().map(|i| (format!("{} {}", i.kind, i.subject), i.state)).collect()
}

fn why(root: &Path, subject: &str) -> Vec<String> {
    items(root).into_iter().find(|i| i.subject == subject).unwrap().changed
}

fn stale(items: &[&str]) -> Vec<(String, &'static str)> {
    items.iter().map(|i| (i.to_string(), "stale")).collect()
}

fn edit(root: &Path, file: &str, from: &str, to: &str) {
    let text = std::fs::read_to_string(root.join(file)).unwrap();
    assert!(text.contains(from), "{file} has no `{from}`");
    std::fs::write(root.join(file), text.replace(from, to)).unwrap();
}

/// The complete run, when it is what is left to do.
const RUN: (&str, &str) = ("run complete", "missing");

fn left(items: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
    items.iter().map(|(item, state)| (item.to_string(), *state)).collect()
}

/// Every line of runs in the ledger.
fn lines(root: &Path) -> Vec<String> {
    let store = store::open(root).unwrap();
    let keys = store.keys().unwrap();
    keys.iter().filter(|k| runs::is_key(k)).flat_map(|k| store.read(k).unwrap().unwrap().lines().map(str::to_string).collect::<Vec<_>>()).collect()
}

/// The state of each rule with a test, and why.
fn status(root: &Path) -> Vec<(String, State, String)> {
    let rows = specs(root).status(root).unwrap().into_iter();
    rows.filter(|r| r.by.iter().any(|m| m == "unit")).map(|r| (r.reference, r.state, r.why.unwrap_or_default())).collect()
}

fn drop(root: &Path) {
    store::close(root);
    let _ = std::fs::remove_dir_all(root);
}

const EVERY_CHECK: [&str; 5] = ["bank/transfer[unit]", "pay/charge/once[unit]", "shop/checkout/receipt[unit]", "shop/hold[unit]", "shop/refund[unit]"];

fn every_check(passed: bool) -> Vec<(String, bool)> {
    EVERY_CHECK.map(|id| (id.to_string(), passed)).to_vec()
}

fn again(root: &Path) {
    specs(root).validate(root, Validation::Run { all: true, component: None, report: None }).unwrap();
}

// spec: verification/results-say-what-they-rest-on/a-green-run-proves-every-rule-with-a-test
#[test]
fn a_green_run_proves_at_once_every_rule_a_test_cites_and_no_other() {
    let uncited = SHOP.replace("  @unit\n  Scenario: Refund\n", "  @unit\n  Scenario: Badge\n    When an order ships\n    Then the badge says so\n\n  @unit\n  Scenario: Refund\n");
    let (root, _) = project("run-proves", &[("specs/shop.feature", &uncited)]);
    assert!(status(&root).iter().all(|(_, state, _)| *state == State::NotVerified));
    assert_eq!(run(&root), every_check(true));
    for (reference, state, why) in status(&root) {
        assert_eq!(state == State::Passed, reference != "shop/badge", "{reference}: {why}");
    }
    let still: Vec<_> = pending(&root);
    assert_eq!(still, left(&[("untested shop/badge", "missing")]));
    drop(&root);
}

// spec: ledger/a-complete-run-keeps-one-line
#[test]
fn a_complete_run_leaves_one_line_that_every_commit_of_the_same_content_finds() {
    let root = verified("run-one-line");
    let [line] = &lines(&root)[..] else { panic!("{:?}", lines(&root)) };
    let text = store::open(&root).unwrap().read(&format!("_runs/{}.txt", &line[..2])).unwrap().unwrap();
    assert_eq!(text, format!("{line}\n"), "nothing but the content");
    let keys = store::open(&root).unwrap().keys().unwrap();
    assert!(keys.iter().all(|k| !k.contains("/methods/")), "{keys:?}");
    commit(&root);
    let tree = String::from_utf8(crate::changes::git(&root, &["rev-parse", "HEAD^{tree}"], None).unwrap()).unwrap();
    assert_eq!(tree.trim(), line);
    stage(&root, &["checkout", "-q", "-b", "other"]);
    commit(&root);
    assert!(run(&root).is_empty(), "the same content ran again");

    std::fs::write(root.join("failing.txt"), "shop/refund[unit]\n").unwrap();
    again(&root);
    assert!(lines(&root).is_empty(), "a red run at the same content takes the line out");
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/no-change-expires-a-rule-with-a-test
#[test]
fn any_change_leaves_one_run_pending_and_no_rule_stale() {
    let changes: [&[(&str, &str, &str)]; 5] = [
        &[("src/hold.rs", "hold() {}", "hold() { wait() }")],
        &[("tests/refund.rs", "refunds() {}", "refunds() { twice() }")],
        &[("specs/shop.feature", "Then it is paid", "Then it is paid at once")],
        &[("src/loose.rs", "loose() {}", "loose() { change() }")],
        &[("src/hold.rs", "hold() {}", "hold() { wait() }"), ("src/refund.rs", "refund() {}", "refund() { pay() }"), ("src/bank.rs", "transfer() {}", "transfer() { agree() }"), ("tests/once.rs", "once() {}", "once() { twice() }")],
    ];
    for edits in changes {
        let root = verified("run-changes");
        edits.iter().for_each(|(file, from, to)| edit(&root, file, from, to));
        let tests: Vec<_> = pending(&root);
        assert_eq!(tests, left(&[RUN]), "{edits:?}");
        for (reference, state, why) in status(&root) {
            assert_eq!((state, why.as_str()), (State::NotVerified, "waits for the complete run"), "{reference} after {edits:?}");
        }
        edits.iter().for_each(|(file, from, to)| edit(&root, file, to, from));
        assert!(pending(&root).is_empty(), "the content it had passed at is still there");
        drop(&root);
    }
}

// spec: verification/results-say-what-they-rest-on/a-project-without-bazel-runs-all-its-tests
#[test]
fn a_project_without_bazel_runs_every_check_at_each_content() {
    let root = verified("run-everything");
    edit(&root, "src/loose.rs", "{}", "{ change() }");
    assert_eq!(run(&root), every_check(true), "those that passed at another content too");
    assert!(run(&root).is_empty(), "nothing changed since");
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-red-test-validates-no-rule
#[test]
fn a_red_test_keeps_every_rule_of_the_run_unproved() {
    let (root, _) = project("run-red", &[]);
    std::fs::write(root.join("failing.txt"), "shop/refund[unit]\n").unwrap();
    let ran = run(&root);
    assert_eq!(ran.iter().filter(|(_, passed)| !passed).map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["shop/refund[unit]"]);
    assert!(lines(&root).is_empty(), "a red run records nothing");
    for (reference, state, why) in status(&root) {
        if reference == "shop/refund" {
            assert_eq!(state, State::Failed, "{why}");
        } else {
            assert_eq!((state, why.as_str()), (State::NotVerified, "waits for the complete run, where shop/refund[unit] failed"), "{reference}");
        }
    }
    let listed = items(&root);
    let tests: Vec<_> = listed.iter().map(|i| (i.subject.as_str(), i.state)).collect();
    assert_eq!(tests, [("complete", "unmet"), ("shop/refund", "unmet")]);
    assert_eq!(listed[0].read, ["failed shop/refund[unit]: ran"]);

    assert_eq!(run(&root), ran, "the same content runs whole again");
    std::fs::remove_file(root.join("failing.txt")).unwrap();
    assert_eq!(run(&root), every_check(true));
    assert!(status(&root).iter().all(|(_, state, _)| *state == State::Passed));
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/two-branches-on-one-component-reopen-nothing
#[test]
fn two_branches_that_change_one_component_ask_for_one_run_of_their_merge_and_reopen_no_rule() {
    let root = verified("run-branches");
    stage(&root, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    commit(&root);
    for (branch, file, body) in [("one", "src/hold.rs", "{ wait() }"), ("two", "src/refund.rs", "{ pay() }")] {
        stage(&root, &["checkout", "-q", "-b", branch, "main"]);
        edit(&root, file, "{}", body);
        assert_eq!(run(&root), every_check(true));
        commit(&root);
        assert!(pending(&root).is_empty(), "{branch}: {:?}", pending(&root));
    }
    let asked = crate::merge::Merge::of(&root, "one").unwrap().pending(&[root.join("specs")]).unwrap();
    assert_eq!(asked.iter().map(|i| (i.kind, i.subject.as_str())).collect::<Vec<_>>(), [("run", "complete")], "asked before the merge is made");

    stage(&root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "merge", "-q", "--no-edit", "one"]);
    assert_eq!(pending(&root), left(&[RUN]));
    assert!(status(&root).iter().all(|(_, state, _)| *state == State::NotVerified));
    run(&root);
    assert!(pending(&root).is_empty());
    for branch in ["one", "two", "main"] {
        stage(&root, &["checkout", "-q", branch]);
        assert!(pending(&root).is_empty(), "{branch} is still proved: {:?}", pending(&root));
    }
    drop(&root);
}

/// `tests/refund.rs` and `tests/bank.rs` apart, resting on `lab/`.
const APART: [(&str, &str); 4] = [
    ("specs/probata.toml", concat!("global = [\"MODULE.bazel\"]\n\n", "[runner.unit]\npath = \"tools/runner.py\"\n\n[runner.lab]\npath = \"tools/runner.py\"\ninputs = [\"lab/*.txt\"]\n")),
    ("specs/bank.feature", "Feature: Bank\n\n  @lab\n  Scenario: Transfer\n    When money moves\n    Then both sides agree\n"),
    ("lab/machine.txt", "arm\n"),
    ("MODULE.bazel", "module(name = \"shop\")\n"),
];

const LAB: (&str, &str) = ("run lab", "stale");

// spec: verification/results-say-what-they-rest-on/tests-outside-the-complete-run-say-what-they-rest-on
#[test]
fn the_tests_of_a_runner_with_inputs_are_a_run_of_their_own() {
    let (root, _) = project("apart", &APART);
    assert_eq!(pending(&root).into_iter().filter(|(i, _)| i.starts_with("run ")).collect::<Vec<_>>(), left(&[RUN, ("run lab", "missing")]));
    std::fs::write(root.join("failing.txt"), "bank/transfer[lab]\n").unwrap();
    run(&root);
    let state = |of: &str| {
        let rows = specs(&root).status(&root).unwrap();
        rows.into_iter().find(|r| r.reference == of).unwrap().state
    };
    assert_eq!((state("shop/hold"), state("bank/transfer")), (State::Passed, State::Failed), "a green complete run proves none of them");
    std::fs::remove_file(root.join("failing.txt")).unwrap();
    assert_eq!(run(&root), [("bank/transfer[lab]".to_string(), true)]);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));

    for (file, from, to, what) in [
        ("lab/machine.txt", "arm", "intel", "changed runner-input lab/machine.txt"),
        ("tests/bank.rs", "{}", "{ again() }", "changed test tests/bank.rs"),
        ("MODULE.bazel", "shop", "store", "changed global MODULE.bazel"),
    ] {
        edit(&root, file, from, to);
        let runs: Vec<_> = pending(&root).into_iter().filter(|(i, _)| i.starts_with("run ")).collect();
        assert_eq!(runs, left(&[RUN, LAB]), "{file}");
        assert_eq!(why(&root, "lab"), [what]);
        assert!(why(&root, "complete").is_empty(), "any change asks for it");
        edit(&root, file, to, from);
        assert!(pending(&root).is_empty(), "{file} is as it was");
    }
    edit(&root, "src/loose.rs", "{}", "{ change() }");
    assert_eq!(pending(&root), left(&[RUN]), "it rests on nothing else");
    drop(&root);
}

// spec: ledger/a-run-apart-keeps-one-line-of-its-own
#[test]
fn a_run_apart_leaves_a_line_with_the_name_of_its_runner() {
    let (root, _) = project("apart-line", &APART);
    run(&root);
    let mut all = lines(&root);
    all.sort_by_key(|line| line.contains(' '));
    let [complete, lab] = &all[..] else { panic!("{all:?}") };
    let (runner, content) = lab.split_once(' ').unwrap();
    assert_eq!((complete.contains(' '), runner, content.len()), (false, "lab", 32));

    edit(&root, "src/loose.rs", "{}", "{ change() }");
    assert_eq!(run(&root).len(), 4, "the run apart is still proved");
    assert_eq!(lines(&root).iter().filter(|l| l.starts_with("lab ")).collect::<Vec<_>>(), [lab]);
    edit(&root, "specs/probata.toml", "inputs = [\"lab/*.txt\"]", "inputs = [\"lab/*.txt\"]\ntimeout = \"20min\"");
    assert_eq!(why(&root, "lab"), ["changed method lab"], "its settings count");
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-file-nobody-claims-reopens-no-judgment
#[test]
fn a_file_nothing_names_reopens_no_review_and_no_run_apart() {
    let (root, _) = project("nobody-claims", &APART);
    run(&root);
    edit(&root, "src/loose.rs", "{}", "{ change() }");
    assert_eq!(pending(&root), left(&[RUN]));
    std::fs::write(root.join("src/new.rs"), "fn new() {}\n").unwrap();
    assert_eq!(pending(&root), left(&[RUN]));
    std::fs::remove_file(root.join("src/loose.rs")).unwrap();
    assert_eq!(pending(&root), left(&[RUN]));
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/other-components-count-through-their-contracts
#[test]
fn a_change_to_the_code_of_a_component_reopens_nothing_of_the_ones_that_depend_on_it() {
    let root = verified("component-depends");
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    assert_eq!(pending(&root), left(&[RUN]));
    run(&root);
    assert!(pending(&root).is_empty());
    drop(&root);
}

fn row(root: &Path, reference: &str) -> crate::verify::RuleStatus {
    specs(root).status(root).unwrap().into_iter().find(|r| r.reference == reference).unwrap()
}

// spec: verification/a-group-is-proved-by-the-tests-of-its-rules
#[test]
fn a_group_has_the_worst_state_of_its_own_tests_and_its_rules() {
    let promises = SHOP.replace("  Rule: Checkout\n", "  @unit\n  Rule: Checkout\n    When: a basket is paid\n    Then: the buyer has an order\n\n");
    let (root, _) = project("group-state", &[("specs/shop.feature", &promises)]);
    let items: Vec<_> = pending(&root).into_iter().filter(|(item, _)| item.ends_with("shop/checkout")).collect();
    assert_eq!(items, [("untested shop/checkout".to_string(), "missing")], "what a group promises itself has a test of its own");
    std::fs::write(root.join("tests/checkout.rs"), concat!("// ", "spec: shop/checkout\nfn orders() {}\n")).unwrap();
    assert_eq!(row(&root, "shop/checkout").state, State::NotVerified);
    run(&root);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    assert_eq!((row(&root, "shop/checkout").state, row(&root, "pay/charge").state), (State::Passed, State::Passed));
    assert_eq!(row(&root, "pay/charge").by, ["pay/charge/once"]);

    std::fs::write(root.join("failing.txt"), "shop/checkout/receipt[unit]\n").unwrap();
    specs(&root).validate(&root, Validation::Run { all: true, component: None, report: None }).unwrap();
    let group = row(&root, "shop/checkout");
    assert_eq!(group.state, State::Failed);
    assert!(group.why.unwrap().starts_with("shop/checkout/receipt: "));
    drop(&root);
}

// spec: verification/a-group-is-proved-by-the-tests-of-its-rules
#[test]
fn a_change_to_a_rule_of_a_group_asks_only_for_tests() {
    let root = verified("group-change");
    edit(&root, "specs/shop.feature", "Then a receipt is sent", "Then a receipt is sent at once");
    assert_eq!(pending(&root), left(&[RUN]));
    run(&root);
    assert!(pending(&root).is_empty());
    let judged = specs(&root).judge(&root, &JudgeArgs {
        reference: "shop/checkout".into(),
        kind: "composition".into(),
        verdict: "met".into(),
        reasoning: "read every child".into(),
        nearest_wrong: Some("a child nobody asked for".into()),
        ..Default::default()
    });
    assert!(judged.err().unwrap().contains("`composition` is not a kind of judgement"));
    assert!(!store::open(&root).unwrap().exists("shop/composition").unwrap());
    drop(&root);
}

const GLOBAL: [(&str, &str); 4] = [
    ("specs/probata.toml", concat!("global = [\"MODULE.bazel\", \".bazelversion\", \"**/*.bzl\"]\n\n", "[runner.unit]\npath = \"tools/runner.py\"\ninputs = [\"tools/runner.py\"]\n")),
    ("MODULE.bazel", "module(name = \"shop\")\n"),
    (".bazelversion", "8.0.0\n"),
    ("tools/rules.bzl", "def rule(): pass\n"),
];

// spec: verification/results-say-what-they-rest-on/a-global-file-reopens-every-run-apart
#[test]
fn a_global_file_reopens_every_run_apart() {
    let (root, _) = project("global", &GLOBAL);
    run(&root);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    commit(&root);
    items(&root);
    let apart = stale(&["run unit"]);
    for (file, from, to, what) in [
        ("MODULE.bazel", "shop", "store", "changed global MODULE.bazel"),
        (".bazelversion", "8.0.0", "8.1.0", "changed global .bazelversion"),
        ("tools/rules.bzl", "pass", "return", "changed global tools/rules.bzl"),
    ] {
        edit(&root, file, from, to);
        assert_eq!(pending(&root), apart, "{file}");
        assert_eq!(why(&root, "unit"), [what]);
        edit(&root, file, to, from);
        assert!(pending(&root).is_empty(), "{file} is as it was");
    }
    std::fs::write(root.join("tools/more.bzl"), "def more(): pass\n").unwrap();
    assert_eq!(why(&root, "unit"), ["added global tools/more.bzl"], "a new file one of the patterns matches");
    std::fs::remove_file(root.join("tools/more.bzl")).unwrap();
    edit(&root, "specs/probata.toml", "\"MODULE.bazel\", ", "");
    assert_eq!(why(&root, "unit"), ["removed global MODULE.bazel"], "the list counts");
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-global-file-reopens-every-run-apart
#[test]
fn a_global_pattern_that_matches_nothing_stops_the_validation() {
    let (root, _) = project("global-missing", &[("specs/probata.toml", GLOBAL[0].1), GLOBAL[1], GLOBAL[2]]);
    let error = specs(&root).validate(&root, Validation::List).err().unwrap();
    assert!(error.contains("global file `**/*.bzl` matches no file"), "{error}");
    drop(&root);
}

/// The reviews of groups that versions before 0.13 recorded: one met, one unmet and one nobody can read.
const GROUP_REVIEWS: [(&str, &str); 3] = [
    ("shop/composition/checkout.json", r#"{"format":1,"entries":[{"fingerprint":"a1","verdict":"met","evidence":[]}]}"#),
    ("pay/composition/charge.json", r#"{"format":1,"entries":[{"fingerprint":"b2","verdict":"unmet","evidence":[]}]}"#),
    ("bank/composition/gone.json", "not json"),
];

/// Records what earlier versions did of a project whose tests passed and whose judgments hold: a line for each
/// component and target, an entry for each test and judgment, and the reviews of groups.
fn recorded_before(root: &Path) {
    let ws = specs(root);
    let cx = crate::verify::context(&ws.model, root).unwrap();
    let store = cx.ledger().unwrap();
    let state = "a".repeat(24);
    for key in ["_components/shop.txt", "_components-2/sh.txt", "_targets/ab.txt"] {
        store.write(key, &format!("shop {state}\n")).unwrap();
    }
    store.write("shop/methods/refund/unit.json", &entry_at("f")).unwrap();
    let judged = crate::verify::evaluation(&cx, &ws.model.components["note"], "note/wording").unwrap().unwrap();
    store.write("note/methods/wording/agent.json", &entry_at(&judged.judgments[0].fingerprint)).unwrap();
    for (key, text) in GROUP_REVIEWS {
        store.write(key, text).unwrap();
    }
    store.save().unwrap();
}

fn entry_at(fingerprint: &str) -> String {
    format!("{{\"format\":1,\"entries\":[{{\"fingerprint\":\"{fingerprint}\",\"verdict\":\"met\",\"evidence\":[]}}]}}")
}

// spec: ledger/judgments-of-an-earlier-version-stay-valid
#[test]
fn what_an_earlier_version_judged_holds_and_what_it_ran_counts_for_nothing() {
    let note = "Feature: Note\n\n  @agent\n  Scenario: Wording\n    Criteria: it is clear\n    When a note is read\n    Then it is understood\n";
    let (root, _) = project("earlier-version", &[("specs/note.feature", note), ("src/note.rs", concat!("// ", "implements: note/wording\nfn note() {}\n"))]);
    recorded_before(&root);
    assert_eq!(pending(&root), left(&[RUN]), "the judgment holds and the tests run once, all together");
    assert_eq!(run(&root), every_check(true));
    let keys = store::open(&root).unwrap().keys().unwrap();
    assert!(!keys.iter().any(|k| runs::is_retired(k) || k.ends_with("/unit.json")), "{keys:?}");
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    let kept = store::open(&root).unwrap();
    for (key, text) in GROUP_REVIEWS {
        assert_eq!(kept.read(key).unwrap().as_deref(), Some(text), "{key} stays as it was");
    }
    assert!(specs(&root).status(&root).unwrap().iter().all(|r| r.state == State::Passed), "an unmet review of a group counts for nothing");
    drop(&root);
}

fn commit(root: &Path) {
    stage(root, &["add", "-A"]);
    stage(root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "--allow-empty", "-m", "work"]);
}

fn subjects(items: &[crate::verify::Item]) -> Vec<&str> {
    items.iter().map(|i| i.subject.as_str()).collect()
}

// spec: runtime/validation-reads-only-what-changed/a-change-is-followed-from-the-last-validation
#[test]
fn each_change_to_the_files_gives_at_once_what_the_whole_project_gives() {
    let root = verified("snapshot-changes");
    commit(&root);
    items(&root);
    let put = |file: &str, text: &str| {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), text).unwrap();
    };
    let marks = |kind: &str, reference: &str| format!("// {kind}: {reference}\nfn marked() {{}}\n");
    assert!(items_at_once(&root, "nothing changed").is_empty());
    let steps: [(&str, Box<dyn Fn()>, Vec<&str>); 12] = [
        ("a file nothing names", Box::new(|| put("src/loose.rs", "fn other() {}\n")), vec!["complete"]),
        ("the code of a rule", Box::new(|| edit(&root, "src/bank.rs", "{}", "{ agree() }")), vec!["complete"]),
        ("the index", Box::new(|| commit(&root)), vec!["complete"]),
        ("the code back as it was", Box::new(|| edit(&root, "src/bank.rs", "{ agree() }", "{}")), vec!["complete"]),
        ("everything as it was", Box::new(|| put("src/loose.rs", "fn loose() {}\n")), vec![]),
        ("a new file that marks a rule", Box::new(|| put("src/new/more.rs", &marks("implements", "bank"))), vec!["complete"]),
        ("that file marking another component", Box::new(|| put("src/new/more.rs", &marks("implements", "shop/hold"))), vec!["complete"]),
        ("that file removed", Box::new(|| std::fs::remove_file(root.join("src/new/more.rs")).unwrap()), vec![]),
        ("a test removed", Box::new(|| std::fs::remove_file(root.join("tests/bank.rs")).unwrap()), vec!["bank/transfer", "complete"]),
        ("a test that cites no rule", Box::new(|| put("tests/bank.rs", &marks("spec", "bank/nothing"))), vec!["bank/transfer", "complete"]),
        ("the test staged as it was", Box::new(|| stage(&root, &["checkout", "HEAD", "--", "tests/bank.rs"])), vec![]),
        ("a file moved", Box::new(|| stage(&root, &["mv", "src/hold.rs", "src/held.rs"])), vec!["complete"]),
    ];
    for (what, change, expected) in steps {
        change();
        let mut left = subjects(&items_at_once(&root, what)).into_iter().map(str::to_string).collect::<Vec<_>>();
        let mut expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
        left.sort();
        expected.sort();
        assert_eq!(left, expected, "{what}");
    }
    drop(&root);
}

// spec: runtime/validation-reads-only-what-changed/a-change-is-followed-from-the-last-validation
#[test]
fn changes_pile_up_on_the_same_snapshot() {
    let root = verified("snapshot-piled");
    commit(&root);
    items(&root);
    let quick = |what: &str| from_the_last(&root).unwrap_or_else(|| panic!("{what}")).as_array().unwrap().len();
    edit(&root, "src/hold.rs", "{}", "{ wait() }");
    assert_eq!(quick("one file"), 1);
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    assert_eq!(quick("two files"), 1);
    commit(&root);
    assert_eq!(quick("a commit"), 1);
    edit(&root, "src/hold.rs", "{ wait() }", "{}");
    assert_eq!(quick("one file back"), 1);
    edit(&root, "src/bank.rs", "{ agree() }", "{}");
    assert_eq!(quick("both back"), 0);
    drop(&root);
}

// spec: runtime/validation-reads-only-what-changed/a-change-is-followed-from-the-last-validation
#[test]
fn files_left_out_by_an_ignore_file_that_does_not_count_are_missed() {
    let root = verified("snapshot-ignores-itself");
    std::fs::write(root.join(".gitignore"), ".gitignore\nsrc/gone.rs\n").unwrap();
    commit(&root);
    items(&root);
    std::fs::write(root.join(".gitignore"), ".gitignore\nsrc/bank.rs\n").unwrap();
    assert_eq!(subjects(&items_at_once(&root, "a file left out")), ["complete"]);
    drop(&root);
}

// spec: runtime/validation-reads-only-what-changed/a-change-is-followed-from-the-last-validation
#[test]
fn a_file_git_does_not_show_is_followed_too() {
    let root = verified("snapshot-hidden");
    commit(&root);
    std::fs::create_dir_all(root.join(".git/info")).unwrap();
    std::fs::write(root.join(".git/info/exclude"), "local.rs\n").unwrap();
    std::fs::create_dir_all(root.join("vendor")).unwrap();
    stage(&root.join("vendor"), &["init", "-q"]);
    items(&root);
    let bank = concat!("// ", "implements: bank\nfn more() {}\n");
    // What git leaves out by a setting of the clone is in no commit, so in no content.
    for (file, left) in [("src/local.rs", vec![]), ("vendor/part.rs", vec!["complete"])] {
        std::fs::write(root.join(file), bank).unwrap();
        assert_eq!(subjects(&items_at_once(&root, file)), left, "{file}");
        edit(&root, file, "{}", "{ again() }");
        assert_eq!(subjects(&items_at_once(&root, file)), left, "{file}");
        std::fs::remove_file(root.join(file)).unwrap();
        assert!(items_at_once(&root, file).is_empty(), "{file}");
    }
    drop(&root);
}

// spec: runtime/validation-reads-only-what-changed/what-the-last-validation-cannot-answer-is-validated-whole
#[test]
fn a_change_that_can_reach_any_component_validates_the_whole_project() {
    for (what, file, text) in [
        ("a spec", "specs/bank.feature", BANK.replace("both sides", "all sides")),
        ("a new spec", "specs/new.feature", "Feature: New\n\n  @unit\n  Scenario: More\n    When a\n    Then b\n".into()),
        ("the runner", "tools/runner.py", format!("{RUNNER}\n")),
        ("what counts", ".gitignore", "src/hold.rs\n".into()),
        ("what counts for Probata", "src/.probataignore", "hold.rs\n".into()),
        ("a mark of no component", "src/wrong.rs", concat!("// ", "implements: nobody\n").into()),
    ] {
        let root = verified("snapshot-whole");
        commit(&root);
        items(&root);
        assert!(from_the_last(&root).is_some());
        std::fs::write(root.join(file), text).unwrap();
        assert!(from_the_last(&root).is_none(), "{what}");
        drop(&root);
    }
}

// spec: runtime/validation-reads-only-what-changed/a-change-is-followed-from-the-last-validation
#[test]
fn a_result_recorded_since_the_last_validation_is_seen() {
    let root = verified("snapshot-results");
    commit(&root);
    items(&root);
    let ws = specs(&root);
    let cx = crate::verify::context(&ws.model, &root).unwrap();
    let complete = &cx.runs().unwrap().0[0];
    complete.forget(&cx).unwrap();
    assert_eq!(subjects(&items_at_once(&root, "the line of the run taken out of the ledger")), ["complete"]);
    let red = Outcome { whole: true, checks: [("bank/transfer[unit]".to_string(), Tested::default())].into(), failed: vec![] };
    store::open(&root).unwrap().local().unwrap().keep(None, &complete.content, &red).unwrap();
    assert_eq!(items_at_once(&root, "a red run of this clone").iter().map(|i| (i.subject.as_str(), i.state)).collect::<Vec<_>>(), [("complete", "unmet"), ("bank/transfer", "unmet")]);
    complete.pass(&cx).unwrap();
    assert!(items_at_once(&root, "a green run").is_empty());
    drop(&root);
}

// spec: runtime/validation-reads-only-what-changed/a-damaged-cache-changes-no-answer
#[test]
fn a_snapshot_that_is_not_whole_is_not_believed() {
    let root = verified("snapshot-damaged");
    commit(&root);
    items(&root);
    let folder = std::fs::read_dir(root.join(".git/probata/cache/snapshots")).unwrap().next().unwrap().unwrap().path();
    let file = std::fs::read_dir(folder).unwrap().next().unwrap().unwrap().path();
    let whole = std::fs::read_to_string(&file).unwrap();
    // It reads as well as before, and is not what was written.
    let forgetful = whole.replacen(r#""depends":["bank"]"#, r#""depends":[]"#, 1);
    assert_ne!(forgetful, whole);
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    let expected = left(&[RUN]);
    for damaged in [forgetful, whole[..whole.len() / 2].to_string(), String::new()] {
        std::fs::write(&file, damaged).unwrap();
        assert!(from_the_last(&root).is_none());
        assert_eq!(pending(&root), expected);
    }
    std::fs::remove_dir_all(root.join(".git/probata/cache")).unwrap();
    assert_eq!(pending(&root), expected, "the cache can be deleted at any moment");
    drop(&root);
}
