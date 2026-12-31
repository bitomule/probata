// implements: verification
//! What a change reopens, end to end through the library: a shop that depends on the payments,
//! which depend on the bank, each with tests, a parent rule and code of its own.

use std::path::{Path, PathBuf};

use crate::ledger::{self, lines, store};
use crate::verify::JudgeArgs;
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

fn states(root: &Path, component: &str) -> Vec<String> {
    lines::states(&store::open(root).unwrap(), component).unwrap()
}

fn drop(root: &Path) {
    store::close(root);
    let _ = std::fs::remove_dir_all(root);
}

const SHOP_TESTS: [&str; 3] = ["test shop/hold", "test shop/refund", "test shop/checkout/receipt"];

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component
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

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component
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

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component
#[test]
fn moving_a_file_or_changing_one_nothing_names_reopens_nothing() {
    let root = verified("component-moves");
    std::fs::rename(root.join("src/hold.rs"), root.join("src/held.rs")).unwrap();
    std::fs::rename(root.join("tests/hold.rs"), root.join("tests/held.rs")).unwrap();
    edit(&root, "src/loose.rs", "{}", "{ change() }");
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-change-reopens-every-test-of-its-component
#[test]
fn a_test_that_cites_another_rule_reopens_its_component() {
    let root = verified("component-marks");
    edit(&root, "tests/hold.rs", "shop/hold", "shop/refund");
    edit(&root, "tests/refund.rs", "shop/refund", "shop/hold");
    assert_eq!(pending(&root), stale(&SHOP_TESTS));
    assert!(why(&root, "shop/hold").iter().all(|c| c.starts_with("changed check shop/")), "{:?}", why(&root, "shop/hold"));
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/other-components-count-through-their-contracts
#[test]
fn a_change_to_the_code_of_a_component_reopens_nothing_of_the_ones_that_depend_on_it() {
    let root = verified("component-depends");
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    assert_eq!(pending(&root), stale(&["test bank/transfer"]));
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
    use crate::verify::State;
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
    assert_eq!(pending(&root), stale(&SHOP_TESTS));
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

// spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at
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

// spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at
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

// spec: ledger/a-component-keeps-the-last-states-its-tests-passed-at
#[test]
fn a_component_keeps_its_last_states_and_the_ledger_holds_no_entry_per_test() {
    let root = verified("component-keeps");
    let first = states(&root, "shop");
    let older = made('a', lines::KEEP_STATES - 1);
    record(&root, "shop", [first.clone(), older.clone()].concat());
    store::open(&root).unwrap().save().unwrap();
    let mut seen = [first, older].concat();
    for i in 1..=2 {
        std::fs::write(root.join("src/hold.rs"), format!(concat!("// ", "implements: shop/hold\nfn hold() {{ {} }}\n"), i)).unwrap();
        run(&root);
        seen.insert(0, states(&root, "shop").remove(0));
    }
    assert_eq!(states(&root, "shop"), seen[..lines::KEEP_STATES]);
    let keys = store::open(&root).unwrap().keys().unwrap();
    assert!(keys.iter().all(|k| !k.contains("/methods/")), "{keys:?}");
    drop(&root);
}

/// States no project gives, told apart by `letter`.
fn made(letter: char, count: usize) -> Vec<String> {
    (0..count).map(|i| format!("{letter}{i:023x}")).collect()
}

/// Gives `component` a line, without saving it.
fn record(root: &Path, component: &str, states: Vec<String>) {
    let store = store::open(root).unwrap();
    let key = lines::key(component);
    let mut of_file = lines::parse(&store.read(&key).unwrap().unwrap_or_default()).unwrap();
    of_file.insert(component.into(), states);
    store.write(&key, &lines::text(&of_file)).unwrap();
}

/// Gives `component` a full line that ends with `oldest`, and returns the others.
fn fill(root: &Path, component: &str, oldest: &[String]) -> Vec<String> {
    let newer = made('a', lines::KEEP_STATES - oldest.len());
    record(root, component, [newer.clone(), oldest.to_vec()].concat());
    store::open(root).unwrap().save().unwrap();
    newer
}

/// `verified`, committed on `branch`, the only one there is.
fn verified_on(branch: &str, name: &str) -> PathBuf {
    let root = verified(name);
    stage(&root, &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")]);
    commit(&root);
    root
}

/// A project verified on `branch`, its remote, whose default branch is `main`, and another clone of it.
fn clones(branch: &str, name: &str) -> [PathBuf; 3] {
    let ours = verified_on(branch, name);
    let beside = |what: &str| ours.with_file_name(format!("{}-{what}", ours.file_name().unwrap().to_str().unwrap()));
    let (remote, theirs) = (beside("remote"), beside("clone"));
    for left in [&remote, &theirs] {
        let _ = std::fs::remove_dir_all(left);
    }
    let (at_remote, at_theirs) = (remote.to_str().unwrap(), theirs.to_str().unwrap());
    stage(&ours, &["init", "-q", "--bare", "-b", "main", at_remote]);
    stage(&ours, &["remote", "add", "origin", at_remote]);
    stage(&ours, &["push", "-q", "origin", branch]);
    store::close(&ours);
    assert_eq!(store::open(&ours).unwrap().finish().unwrap(), Vec::<String>::new());
    stage(&ours, &["clone", "-q", at_remote, at_theirs]);
    stage(&theirs, &["checkout", "-q", branch]);
    store::open(&theirs).unwrap().fetch().unwrap();
    [ours, remote, theirs]
}

fn git(root: &Path, args: &[&str]) -> String {
    String::from_utf8(crate::changes::git(root, args, None).unwrap()).unwrap()
}

// spec: ledger/the-state-of-the-default-branch-is-never-pushed-out
#[test]
fn a_full_line_keeps_the_state_of_the_default_branch_and_loses_the_oldest_other() {
    let root = verified_on("main", "main-stays");
    let main = states(&root, "shop");
    let newer = fill(&root, "shop", &main);
    stage(&root, &["checkout", "-q", "-b", "work"]);
    std::fs::rename(root.join("tests/refund.rs"), root.join("tests/repaid.rs")).unwrap();
    std::fs::write(root.join(".gitignore"), "src/refund.rs\n").unwrap();
    edit(&root, "specs/shop.feature", "Then it is paid", "Then it is paid at once");
    edit(&root, "tools/runner.py", "\"ran\"", "\"done\"");
    commit(&root);
    edit(&root, "src/hold.rs", "{}", "{ wait() }");
    let before = git(&root, &["status", "--porcelain", "--branch"]);
    run(&root);
    let now = states(&root, "shop");
    assert_eq!(now[1..], [&newer[..newer.len() - 1], &main[..]].concat());
    assert!(!newer.contains(&now[0]) && now[0] != main[0]);
    assert_eq!(git(&root, &["status", "--porcelain", "--branch"]), before);
    let left: Vec<_> = std::fs::read_dir(root.join(".git")).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_str().unwrap().starts_with("probata-")).collect();
    assert!(left.is_empty(), "{left:?}");
    drop(&root);
}

// spec: ledger/the-state-of-the-default-branch-is-never-pushed-out
#[test]
fn a_full_line_takes_no_state_while_the_default_branch_is_not_known() {
    let root = verified_on("work", "main-unknown");
    stage(&root, &["branch", "other"]);
    let first = states(&root, "shop");
    fill(&root, "shop", &first);
    let full = states(&root, "shop");
    edit(&root, "src/hold.rs", "{}", "{ wait() }");
    assert_eq!(run(&root).len(), SHOP_TESTS.len());
    assert_eq!(states(&root, "shop"), full);
    assert!(pending(&root).is_empty(), "this clone keeps what passed: {:?}", pending(&root));
    stage(&root, &["branch", "main"]);
    assert!(run(&root).is_empty(), "what passed ran again");
    let now = states(&root, "shop");
    assert_eq!((now.len(), &now[1..3], now.last()), (full.len(), &full[..2], first.last()));
    drop(&root);
}

// spec: ledger/the-state-of-the-default-branch-is-never-pushed-out
#[test]
fn the_default_branch_is_the_one_the_remote_has_now() {
    let [ours, remote, theirs] = clones("main", "main-moves");
    let old = states(&ours, "shop").remove(0);
    edit(&ours, "src/hold.rs", "{}", "{ wait() }");
    commit(&ours);
    run(&ours);
    let new = states(&ours, "shop").remove(0);
    stage(&ours, &["push", "-q", "origin", "main"]);
    let refs = |root: &Path| git(root, &["for-each-ref", "refs/heads/", "refs/remotes/"]);
    let before = refs(&theirs);

    // A store reads its remote once: another command would read it again.
    store::close(&theirs);
    store::open(&theirs).unwrap().fetch().unwrap();
    assert_eq!(states(&theirs, "shop"), [new.clone(), old.clone()]);
    let newer = fill(&theirs, "shop", &[new.clone(), old.clone()]);
    edit(&theirs, "src/refund.rs", "{}", "{ pay() }");
    run(&theirs);
    let now = states(&theirs, "shop");
    assert_eq!(now[1..], [newer, vec![new]].concat(), "the state of the remote's branch stays, and the one of this clone's copy goes");
    assert!(now[0] != old);
    assert_eq!(refs(&theirs), before, "asking the remote moved a branch");
    [ours, remote, theirs].iter().for_each(|root| drop(root));
}

// spec: ledger/the-state-of-the-default-branch-is-never-pushed-out
#[test]
fn joining_two_clones_keeps_the_state_of_the_default_branch() {
    let [ours, remote, theirs] = clones("main", "main-joined");
    let main = states(&ours, "shop");
    for (root, letter) in [(&ours, 'a'), (&theirs, 'b')] {
        record(root, "shop", [made(letter, 12), main.clone()].concat());
        assert_eq!(store::open(root).unwrap().finish().unwrap(), Vec::<String>::new());
    }
    let shared = store::open(&theirs).unwrap().remote().unwrap().unwrap();
    let line = lines::parse(&shared.get(&lines::key("shop")).unwrap()).unwrap().remove("shop").unwrap();
    assert_eq!((line.len(), line.last()), (lines::KEEP_STATES, main.last()));
    assert_eq!(line[..2], [made('b', 1), made('a', 1)].concat());
    [ours, remote, theirs].iter().for_each(|root| drop(root));
}

// spec: ledger/the-state-of-the-default-branch-is-never-pushed-out
#[test]
fn two_clones_are_not_joined_when_a_state_would_go_and_the_default_branch_is_not_known() {
    let [ours, remote, theirs] = clones("work", "main-unjoined");
    let first = states(&ours, "shop");
    let of = |letter| [made(letter, 12), first.clone()].concat();
    record(&ours, "shop", of('a'));
    store::open(&ours).unwrap().finish().unwrap();
    record(&theirs, "shop", of('b'));
    let store = store::open(&theirs).unwrap();
    let said = store.finish().unwrap();
    assert!(said.len() == 1 && said[0].starts_with("could not share the ledger with origin (a line has no room"), "{said:?}");
    let key = lines::key("shop");
    let line = |text: &str| lines::parse(text).unwrap().remove("shop").unwrap();
    assert_eq!(line(&store.remote().unwrap().unwrap().get(&key).unwrap()), of('a'), "the remote's line changed");
    assert_eq!(states(&theirs, "shop").len(), 25, "this clone reads what both have");

    lines::add(&store, "bank", &made('c', 1)[0], None).unwrap();
    store.save().unwrap();
    assert_eq!(line(&git(&theirs, &["show", &format!("{}:{key}", store::REF)])), of('b'));
    assert_eq!(states(&theirs, "bank")[0], made('c', 1)[0]);
    [ours, remote, theirs].iter().for_each(|root| drop(root));
}

const GLOBAL: [(&str, &str); 4] = [
    ("specs/probata.toml", concat!("global = [\"MODULE.bazel\", \".bazelversion\", \"**/*.bzl\"]\n\n", "[runner.unit]\npath = \"tools/runner.py\"\n")),
    ("MODULE.bazel", "module(name = \"shop\")\n"),
    (".bazelversion", "8.0.0\n"),
    ("tools/rules.bzl", "def rule(): pass\n"),
];

const EVERY_TEST: [&str; 5] = ["test bank/transfer", "test pay/charge/once", "test shop/hold", "test shop/refund", "test shop/checkout/receipt"];

// spec: verification/results-say-what-they-rest-on/a-global-file-reopens-every-test
#[test]
fn a_global_file_reopens_every_test() {
    let (root, _) = project("global", &GLOBAL);
    run(&root);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    commit(&root);
    items(&root);
    for (file, from, to, what) in [
        ("MODULE.bazel", "shop", "store", "changed global MODULE.bazel"),
        (".bazelversion", "8.0.0", "8.1.0", "changed global .bazelversion"),
        ("tools/rules.bzl", "pass", "return", "changed global tools/rules.bzl"),
    ] {
        edit(&root, file, from, to);
        assert_eq!(pending(&root), stale(&EVERY_TEST), "{file}");
        assert_eq!(why(&root, "bank/transfer"), [what]);
        edit(&root, file, to, from);
        assert!(pending(&root).is_empty(), "{file} is as it was");
    }
    std::fs::write(root.join("tools/more.bzl"), "def more(): pass\n").unwrap();
    assert_eq!(pending(&root), stale(&EVERY_TEST), "a new file one of the patterns matches");
    let touched = specs(&root).context(&root, &crate::context::Scope::Paths(vec!["MODULE.bazel".into()])).unwrap();
    let reopened: Vec<&str> = touched["components"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(reopened, ["bank", "pay", "shop"], "context says what a change to it reopens");
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-global-file-reopens-every-test
#[test]
fn declaring_the_global_files_reopens_what_passed_without_them() {
    let (root, _) = project("global-declared", &GLOBAL[1..]);
    recorded_before(&root, &["shop", "pay", "bank"]);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    let before = specs(&root).model;
    std::fs::write(root.join("specs/probata.toml"), GLOBAL[0].1).unwrap();
    assert_eq!(pending(&root), stale(&EVERY_TEST), "a pass an earlier version recorded says nothing of them");
    let base = crate::changes::Baseline { rev: "HEAD".into(), model: before, errors: 0 };
    let reopens = specs(&root).diff(&root, &base)["reopens"].clone();
    assert_eq!(reopens["tests"].as_array().unwrap().len(), 5, "{reopens}");
    assert_eq!(reopens["judgements"], serde_json::json!([]));
    drop(&root);
}

// spec: verification/results-say-what-they-rest-on/a-global-file-reopens-every-test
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

/// Records every test of `components` as versions before 0.10 did: an entry per test, at the
/// fingerprint of the test alone. The reviews of groups are there too.
fn recorded_before(root: &Path, components: &[&str]) {
    let ws = specs(root);
    let cx = crate::verify::context(&ws.model, root).unwrap();
    for (file, fingerprint) in crate::methods::component::before(&cx, components) {
        ledger::write_entry(&file, &entry_at(&fingerprint)).unwrap();
    }
    let ledger = cx.ledger().unwrap();
    for (key, text) in GROUP_REVIEWS {
        ledger.write(key, text).unwrap();
    }
    cx.ledger().unwrap().save().unwrap();
}

fn entry_at(fingerprint: &str) -> ledger::JudgedEntry {
    ledger::JudgedEntry { format: ledger::FORMAT, entries: vec![ledger::Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs: vec![], model: None }] }
}

// spec: ledger/a-ledger-of-an-earlier-version-carries-over
#[test]
fn a_ledger_of_an_earlier_version_reopens_nothing_and_then_follows_the_rule_of_components() {
    let (root, _) = project("carries-over", &[]);
    recorded_before(&root, &["shop", "pay", "bank"]);
    assert!(pending(&root).is_empty(), "{:?}", pending(&root));
    assert!(run(&root).is_empty(), "nothing runs again");
    assert_eq!((states(&root, "shop").len(), states(&root, "pay").len(), states(&root, "bank").len()), (1, 1, 1));
    edit(&root, "src/hold.rs", "{}", "{ wait() }");
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    let kept = store::open(&root).unwrap();
    for (key, text) in GROUP_REVIEWS {
        assert_eq!(kept.read(key).unwrap().as_deref(), Some(text), "{key} stays as it was");
    }
    assert!(specs(&root).status(&root).unwrap().iter().all(|r| r.state != crate::verify::State::Failed), "an unmet review of a group counts for nothing");
    let mut expected = stale(&["test bank/transfer"]);
    expected.extend(stale(&SHOP_TESTS));
    assert_eq!(pending(&root), expected, "what the earlier version recorded of the refund does not hold it back");
    drop(&root);
}

// spec: ledger/a-ledger-of-an-earlier-version-carries-over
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

// spec: ledger/a-ledger-of-an-earlier-version-carries-over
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
    let steps: [(&str, Box<dyn Fn()>, Vec<&str>); 11] = [
        ("a file nothing names", Box::new(|| put("src/loose.rs", "fn other() {}\n")), vec![]),
        ("the code of a rule", Box::new(|| edit(&root, "src/bank.rs", "{}", "{ agree() }")), vec!["bank/transfer"]),
        ("the index", Box::new(|| commit(&root)), vec!["bank/transfer"]),
        ("the code back as it was", Box::new(|| edit(&root, "src/bank.rs", "{ agree() }", "{}")), vec![]),
        ("a new file that marks a rule", Box::new(|| put("src/new/more.rs", &marks("implements", "bank"))), vec!["bank/transfer"]),
        ("that file marking another component", Box::new(|| put("src/new/more.rs", &marks("implements", "shop/hold"))), vec!["shop/hold", "shop/refund", "shop/checkout/receipt"]),
        ("that file removed", Box::new(|| std::fs::remove_file(root.join("src/new/more.rs")).unwrap()), vec![]),
        ("a test removed", Box::new(|| std::fs::remove_file(root.join("tests/bank.rs")).unwrap()), vec!["bank/transfer"]),
        ("a test that cites no rule", Box::new(|| put("tests/bank.rs", &marks("spec", "bank/nothing"))), vec!["bank/transfer"]),
        ("the test staged as it was", Box::new(|| stage(&root, &["checkout", "HEAD", "--", "tests/bank.rs"])), vec![]),
        ("a file moved", Box::new(|| stage(&root, &["mv", "src/hold.rs", "src/held.rs"])), vec![]),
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
    assert_eq!(quick("one file"), 3);
    edit(&root, "src/bank.rs", "{}", "{ agree() }");
    assert_eq!(quick("two files"), 4);
    commit(&root);
    assert_eq!(quick("a commit"), 4);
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
    std::fs::write(root.join(".gitignore"), ".gitignore\n").unwrap();
    commit(&root);
    items(&root);
    std::fs::write(root.join(".gitignore"), ".gitignore\nsrc/hold.rs\n").unwrap();
    assert_eq!(items_at_once(&root, "a file left out").len(), SHOP_TESTS.len());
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
    for file in ["src/local.rs", "vendor/part.rs"] {
        std::fs::write(root.join(file), bank).unwrap();
        assert_eq!(subjects(&items_at_once(&root, file)), ["bank/transfer"], "{file}");
        edit(&root, file, "{}", "{ again() }");
        assert_eq!(subjects(&items_at_once(&root, file)), ["bank/transfer"], "{file}");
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
    let before = states(&root, "bank");
    items(&root);
    lines::remove(&store::open(&root).unwrap(), "bank", &before[0]).unwrap();
    store::open(&root).unwrap().save().unwrap();
    assert_eq!(subjects(&items_at_once(&root, "a line taken out of the ledger")), ["bank/transfer"]);
    let record = |verdict: &str| crate::ledger::local::Record { check: "bank/transfer[unit]".into(), verdict: verdict.into(), ..Default::default() };
    let local = store::open(&root).unwrap().local().unwrap();
    local.append("bank", &before[0], &[record("met")]).unwrap();
    assert!(items_at_once(&root, "a pass of this clone").is_empty());
    local.append("bank", &before[0], &[record("unmet")]).unwrap();
    assert_eq!(items_at_once(&root, "a failure of this clone").iter().map(|i| i.state).collect::<Vec<_>>(), ["unmet"]);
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
    let left = stale(&["test bank/transfer"]);
    for damaged in [forgetful, whole[..whole.len() / 2].to_string(), String::new()] {
        std::fs::write(&file, damaged).unwrap();
        assert!(from_the_last(&root).is_none());
        assert_eq!(pending(&root), left);
    }
    std::fs::remove_dir_all(root.join(".git/probata/cache")).unwrap();
    assert_eq!(pending(&root), left, "the cache can be deleted at any moment");
    drop(&root);
}
