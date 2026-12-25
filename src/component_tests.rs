// implements: verification
//! What a change reopens, end to end through the library: a shop that depends on the payments,
//! which depend on the bank, each with tests, a parent rule and code of its own.

use std::path::{Path, PathBuf};

use crate::ledger::{self, lines, store};
use crate::verify::JudgeArgs;
use crate::verify::tests::repo;
use crate::{Source, Validation, Workspace, read};

const METHODS: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/runner.py\"\n";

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
        ("tests/hold.rs", concat!("// ", "spec: shop/hold [unit]\nfn holds() {}\n")),
        ("tests/refund.rs", concat!("// ", "spec: shop/refund [unit]\nfn refunds() {}\n")),
        ("tests/receipt.rs", concat!("// ", "spec: shop/checkout/receipt [unit]\nfn sends() {}\n")),
        ("tests/once.rs", concat!("// ", "spec: pay/charge/once [unit]\nfn once() {}\n")),
        ("tests/bank.rs", concat!("// ", "spec: bank/transfer [unit]\nfn moves() {}\n")),
        ("tools/runner.py", RUNNER),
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

fn review(root: &Path, reference: &str) {
    specs(root).judge(root, &JudgeArgs {
        reference: reference.into(),
        kind: "composition".into(),
        verdict: "met".into(),
        reasoning: "read every child".into(),
        nearest_wrong: Some("a child nobody asked for".into()),
        ..Default::default()
    }).unwrap();
}

/// A project whose every test passed and every parent rule was reviewed.
fn verified(name: &str) -> PathBuf {
    let (root, _) = project(name, &[]);
    assert_eq!(run(&root).len(), 5);
    review(&root, "shop/checkout");
    review(&root, "pay/charge");
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    root
}

/// What is left to do, with its state.
fn pending(root: &Path) -> Vec<(String, &'static str)> {
    specs(root).validate(root, Validation::List).unwrap().items.into_iter().map(|i| (format!("{} {}", i.kind, i.subject), i.state)).collect()
}

fn why(root: &Path, subject: &str) -> Vec<String> {
    specs(root).validate(root, Validation::List).unwrap().items.into_iter().find(|i| i.subject == subject).unwrap().changed
}

fn stale(items: &[&str]) -> Vec<(String, &'static str)> {
    items.iter().map(|i| (i.to_string(), "stale")).collect()
}

fn edit(root: &Path, file: &str, from: &str, to: &str) {
    let text = std::fs::read_to_string(root.join(file)).unwrap();
    assert!(text.contains(from), "{file} has no `{from}`");
    std::fs::write(root.join(file), text.replace(from, to)).unwrap();
}

fn states(root: &Path, component: &str) -> Vec<String> {
    lines::states(&store::open(root).unwrap(), component).unwrap()
}

fn drop(root: &Path) {
    store::close(root);
    let _ = std::fs::remove_dir_all(root);
}

const SHOP_TESTS: [&str; 3] = ["test shop/hold", "test shop/refund", "test shop/checkout/receipt"];

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component [unit]
#[test]
fn a_change_to_the_code_of_one_rule_reopens_every_test_of_its_component_and_no_other() {
    let root = verified("component-code");
    edit(&root, "src/hold.rs", "{}", "{ wait() }");
    assert_eq!(pending(&root), stale(&SHOP_TESTS));
    assert_eq!(why(&root, "shop/refund"), ["changed implementation src/hold.rs"]);
    assert_eq!(run(&root), SHOP_TESTS.map(|t| (format!("{}[unit]", t.strip_prefix("test ").unwrap()), true)).into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
    edit(&root, "src/hold.rs", "{ wait() }", "{}");
    assert!(pending(&root).is_empty(), "the state it had passed at is still there");
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component [unit]
#[test]
fn each_part_of_a_component_reopens_it() {
    for (file, from, to) in [
        ("tests/refund.rs", "refunds() {}", "refunds() { twice() }"),
        ("specs/shop.feature", "Then it is paid", "Then it is paid at once"),
        ("specs/shop.feature", "Given a basket with one item", "Given a basket with two items"),
        ("src/refund.rs", "refund() {}", "refund() { pay() }"),
    ] {
        let root = verified("component-parts");
        edit(&root, file, from, to);
        let left: Vec<_> = pending(&root).into_iter().filter(|(item, _)| item.starts_with("test ")).collect();
        assert_eq!(left, stale(&SHOP_TESTS), "{file}: {to}");
        drop(&root);
    }
}

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component [unit]
#[test]
fn moving_a_file_or_changing_one_nothing_names_reopens_nothing() {
    let root = verified("component-moves");
    std::fs::rename(root.join("src/hold.rs"), root.join("src/held.rs")).unwrap();
    std::fs::rename(root.join("tests/hold.rs"), root.join("tests/held.rs")).unwrap();
    edit(&root, "src/loose.rs", "{}", "{ change() }");
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component [unit]
#[test]
fn a_test_that_cites_another_rule_reopens_its_component() {
    let root = verified("component-marks");
    edit(&root, "tests/hold.rs", "shop/hold", "shop/refund");
    edit(&root, "tests/refund.rs", "shop/refund", "shop/hold");
    assert_eq!(pending(&root), stale(&SHOP_TESTS));
    assert!(why(&root, "shop/hold").iter().all(|c| c.starts_with("changed check shop/")), "{:?}", why(&root, "shop/hold"));
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-review-rests-on-the-components-its-own-depends-on [unit]
#[test]
fn a_change_reopens_the_reviews_of_the_components_that_depend_on_it_directly() {
    let root = verified("component-depends");
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    assert_eq!(pending(&root), stale(&["test bank/transfer", "composition pay/charge"]), "the shop depends on the bank only through the payments");
    assert_eq!(why(&root, "pay/charge"), ["changed dependency bank"]);
    run(&root);
    assert_eq!(pending(&root), stale(&["composition pay/charge"]), "a review is made again, not run");
    review(&root, "pay/charge");
    assert!(pending(&root).is_empty());
    drop(&root);
}

// spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at [unit]
#[test]
fn a_component_has_a_state_in_the_ledger_only_when_every_test_of_it_passes() {
    let (root, _) = project("component-fails", &[("failing.txt", "shop/refund[unit]\n")]);
    run(&root);
    assert_eq!((states(&root, "shop").len(), states(&root, "pay").len(), states(&root, "bank").len()), (0, 1, 1));
    let tests = |root: &Path| pending(root).into_iter().filter(|(item, _)| item.starts_with("test ")).collect::<Vec<_>>();
    assert_eq!(tests(&root), [("test shop/refund".to_string(), "unmet")], "what passed is not run again in this clone");
    std::fs::remove_file(root.join("failing.txt")).unwrap();
    assert_eq!(run(&root), [("shop/refund[unit]".to_string(), true)]);
    assert_eq!(states(&root, "shop").len(), 1);
    drop(&root);
}

// spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at [unit]
#[test]
fn a_failure_at_a_recorded_state_takes_it_out_of_the_ledger() {
    let root = verified("component-fails-later");
    std::fs::write(root.join("failing.txt"), "shop/refund[unit]\n").unwrap();
    let all = Validation::Run { all: true, component: None, report: None };
    specs(&root).validate(&root, all).unwrap();
    assert_eq!((states(&root, "shop").len(), states(&root, "pay").len()), (0, 1));
    assert_eq!(pending(&root), [("test shop/refund".to_string(), "unmet")]);
    drop(&root);
}

// spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at [unit]
#[test]
fn a_component_keeps_its_last_four_states_and_the_ledger_holds_no_entry_per_test() {
    let root = verified("component-keeps");
    let first = states(&root, "shop");
    let mut seen = first.clone();
    for i in 1..=lines::KEEP_STATES {
        std::fs::write(root.join("src/hold.rs"), format!(concat!("// ", "implements: shop/hold\nfn hold() {{ {} }}\n"), i)).unwrap();
        run(&root);
        seen.insert(0, states(&root, "shop").remove(0));
    }
    assert_eq!(states(&root, "shop"), seen[..lines::KEEP_STATES]);
    assert!(!states(&root, "shop").contains(&first[0]));
    let keys = store::open(&root).unwrap().keys().unwrap();
    assert!(keys.iter().all(|k| !k.contains("/methods/")), "{keys:?}");
    drop(&root);
}

/// Records every test of `components` as versions before 0.9 did: an entry per test, at the
/// fingerprint of the test alone, and the reviews at the one without dependencies.
fn recorded_before(root: &Path, components: &[&str]) {
    let ws = specs(root);
    let cx = crate::verify::context(&ws.model, root).unwrap();
    for (file, fingerprint) in crate::methods::component::before(&cx, components) {
        ledger::write_entry(&file, &entry_at(&fingerprint)).unwrap();
    }
    for reference in ["shop/checkout", "pay/charge"] {
        let (c, _) = reference.split_once('/').unwrap();
        let rule = crate::verify::find_rule(&ws.model, reference).unwrap();
        let review = crate::reviews::composition(&cx, &ws.model.components[c], rule).unwrap();
        let mut inputs = ledger::Inputs::default();
        review.inputs.iter().filter(|i| i.role != "dependency").for_each(|i| inputs.add(&i.role, i.id.clone(), i.digest.clone()));
        ledger::write_entry(&review.path, &entry_at(&inputs.fingerprint())).unwrap();
    }
    cx.ledger().unwrap().save().unwrap();
}

fn entry_at(fingerprint: &str) -> ledger::JudgedEntry {
    ledger::JudgedEntry { format: ledger::FORMAT, entries: vec![ledger::Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs: vec![], model: None }] }
}

// spec: ledger/a-ledger-of-an-earlier-version-carries-over [unit]
#[test]
fn a_ledger_of_an_earlier_version_reopens_nothing_and_then_follows_the_rule_of_components() {
    let (root, _) = project("carries-over", &[]);
    recorded_before(&root, &["shop", "pay", "bank"]);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    assert!(run(&root).is_empty(), "nothing runs again");
    assert_eq!((states(&root, "shop").len(), states(&root, "pay").len(), states(&root, "bank").len()), (1, 1, 1));
    edit(&root, "src/hold.rs", "{}", "{ wait() }");
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    let mut expected = stale(&["test bank/transfer", "composition pay/charge"]);
    expected.extend(stale(&SHOP_TESTS));
    assert_eq!(pending(&root), expected, "what the earlier version recorded of the refund does not hold it back");
    drop(&root);
}

// spec: ledger/a-ledger-of-an-earlier-version-carries-over [unit]
#[test]
fn what_an_earlier_version_recorded_counts_test_by_test_until_the_component_passes() {
    let (root, _) = project("carries-over-in-part", &[]);
    recorded_before(&root, &["pay", "bank"]);
    let ws = specs(&root);
    let cx = crate::verify::context(&ws.model, &root).unwrap();
    let (file, fingerprint) = crate::methods::component::before(&cx, &["shop"]).remove(0);
    ledger::write_entry(&file, &entry_at(&fingerprint)).unwrap();
    cx.ledger().unwrap().save().unwrap();
    assert_eq!(run(&root).len(), 2, "the two tests without a result");
    assert_eq!(states(&root, "shop").len(), 1);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    drop(&root);
}

// spec: ledger/a-ledger-of-an-earlier-version-carries-over [unit]
#[test]
fn a_test_that_fails_takes_back_what_an_earlier_version_recorded_of_it() {
    let (root, _) = project("carries-over-failing", &[("failing.txt", "shop/refund[unit]\n")]);
    recorded_before(&root, &["shop", "pay", "bank"]);
    specs(&root).validate(&root, Validation::Run { all: true, component: None, report: None }).unwrap();
    let key = "shop/methods/refund/unit.json";
    let entry = ledger::read_judged(&ledger::address(&root, key)).unwrap();
    assert_eq!(entry.entries[0].verdict, "unmet");
    assert!(states(&root, "shop").is_empty());
    drop(&root);
}
