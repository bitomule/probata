// implements: verification
//! Conventions checked end to end through the library: a runner that receives each rule a
//! convention is checked on, with its tests and its code, and records what it was asked.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::verify::tests::repo;
use crate::{Source, Validation, Workspace, read};

const METHODS: &str = "[method.unit]\n\n[method.lint]\n\n[method.style]\n\n[runner.unit]\npath = \"tools/runner.py\"\n\n[runner.lint]\npath = \"tools/runner.py\"\n\n[runner.style]\npath = \"tools/runner.py\"\n";

/// The decision, a convention of it with two automated methods, and a rule that rests on it.
const SHOP: &str = "Feature: Shop

  @unit
  Scenario: Hold
    Rests on: hold-payments
    When a buyer pays
    Then the payment is held until the buyer confirms

  @unit
  Scenario: Refund
    When a buyer asks for a refund
    Then it is paid within 48 hours

  @lint @style
  Scenario: Held payments are tested on a given time
    Applies to: hold-payments
    When a test proves a rule that rests on holding payments
    Then it gives the time and never reads the clock
";

/// Another component whose rules rest on the decision through an inherited `@decision:` tag.
const PAY: &str = "@unit
Feature: Pay

  @decision:shop/hold-payments
  Rule: Charge

    Scenario: Card
      When a card pays
      Then it is charged once
";

const ADR: &str = "---\ntitle: Hold the payment until the buyer confirms\n---\nBuyers pay a stranger only when someone else holds the money.\n";

/// A runner of probata.methods/1: it records each request, and fails a check of a convention whose
/// rule has a test that says `CLOCK` after its mark.
const RUNNER: &str = r#"#!/usr/bin/env python3
import json, pathlib, sys
q = json.load(sys.stdin)
with open("requests.jsonl", "a") as f:
    f.write(json.dumps(q) + "\n")
ids = [c["id"] for c in q["checks"]]
if q["request"] == "resolve":
    print(json.dumps({"protocol": q["protocol"], "tasks": [{"id": "all", "satisfies": ids, "payload": None}]}))
    sys.exit(0)
results = []
for c in q["checks"]:
    s = c.get("subject")
    broken = s is not None and any("CLOCK" in "\n".join(pathlib.Path(t["file"]).read_text().splitlines()[t["line"] - 1:]) for t in s["tests"])
    results.append({"id": c["id"], "passed": not broken, "detail": "reads the clock" if broken else "ok"})
print(json.dumps({"protocol": q["protocol"], "results": results}))
"#;

const CONVENTION: &str = "shop/held-payments-are-tested-on-a-given-time";

fn project(name: &str, shop: &str) -> (PathBuf, Workspace) {
    project_with(name, METHODS, shop)
}

fn project_with(name: &str, methods: &str, shop: &str) -> (PathBuf, Workspace) {
    use std::os::unix::fs::PermissionsExt;
    let root = repo(name, &[
        ("specs/probata.toml", methods),
        ("specs/shop/shop.feature", shop),
        ("specs/shop/adr/hold-payments.md", ADR),
        ("specs/pay/pay.feature", PAY),
        ("specs/pay/pay.toml", "depends = [\"shop\"]\n"),
        ("src/hold.rs", concat!("// ", "implements: shop/hold\nfn hold() {}\n")),
        ("src/card.rs", concat!("// ", "implements: pay\nfn charge() {}\n")),
        ("tests/hold_test.rs", concat!("// ", "spec: shop/hold [unit]\nfn holds() {}\n")),
        ("tests/card_test.rs", concat!("fn helper() {}\n\n// ", "spec: pay/charge/card [unit]\nfn charges_once() {}\n")),
        ("tests/refund_test.rs", concat!("// ", "spec: shop/refund [unit]\nfn refunds() { CLOCK }\n")),
        ("tools/runner.py", RUNNER),
    ]);
    std::fs::set_permissions(root.join("tools/runner.py"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();
    assert!(ws.errors().next().is_none(), "{:?}", ws.diags);
    (root, ws)
}

/// The requests of `kind` the runner received, each check as it came.
fn requests(root: &Path, kind: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(root.join("requests.jsonl")).unwrap_or_default();
    text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|q| q["request"] == kind).flat_map(|q| q["checks"].as_array().unwrap().clone()).collect()
}

fn run(ws: &Workspace, root: &Path) -> Vec<(String, bool)> {
    let validated = ws.validate(root, Validation::Run { all: false, component: None, report: None }).unwrap();
    validated.runs.into_iter().map(|r| (r.file, r.passed)).collect()
}

/// The checks of the convention: method, the rule it is on, kind and state.
fn convention_checks(ws: &Workspace, root: &Path) -> Vec<(String, Option<String>, &'static str, &'static str)> {
    ws.checks(root).unwrap().into_iter().filter(|c| c.subject == CONVENTION).map(|c| (c.method.unwrap(), c.on, c.kind, c.state)).collect()
}

fn check(method: &str, on: &str, kind: &'static str, state: &'static str) -> (String, Option<String>, &'static str, &'static str) {
    (method.into(), Some(on.into()), kind, state)
}

// spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/one-check-per-method-and-rule-that-follows-it [unit]
#[test]
fn a_convention_is_one_check_per_method_and_rule_that_follows_it_with_its_fingerprint_and_ledger_entry() {
    let (root, ws) = project("convention-checks", SHOP);
    assert_eq!(convention_checks(&ws, &root), [
        check("lint", "pay/charge/card", "test", "missing"),
        check("lint", "shop/hold", "test", "missing"),
        check("style", "pay/charge/card", "test", "missing"),
        check("style", "shop/hold", "test", "missing"),
    ]);
    let ran = run(&ws, &root);
    assert!(ran.iter().all(|(_, passed)| *passed), "{ran:?}");
    assert!(ran.iter().any(|(id, _)| id == &format!("{CONVENTION}[lint]@shop/hold")), "{ran:?}");
    let checks = ws.checks(&root).unwrap();
    let ledger = crate::ledger::store::open(&root).unwrap();
    for c in checks.iter().filter(|c| c.subject == CONVENTION) {
        assert_eq!(c.state, "valid", "{c:?}");
        let on = c.on.as_deref().unwrap();
        let key = format!("shop/conventions/held-payments-are-tested-on-a-given-time/{}/{on}.json", c.method.as_deref().unwrap());
        let entry: crate::ledger::JudgedEntry = serde_json::from_str(&ledger.read(&key).unwrap().unwrap_or_else(|| panic!("{key}"))).unwrap();
        assert_eq!(Some(&entry.entries[0].fingerprint), c.fingerprint.as_ref());
        assert!(entry.entries[0].inputs.is_empty(), "what a check rests on stays in this clone");
    }
    // The fingerprint rests on the convention, its decision, the rule it is on, the tests that cite
    // it, its code and the runner.
    let on_card = checks.iter().find(|c| c.subject == CONVENTION && c.method.as_deref() == Some("lint") && c.on.as_deref() == Some("pay/charge/card")).unwrap();
    let roles: Vec<(&str, &str)> = on_card.inputs.iter().map(|i| (i.role.as_str(), i.id.as_str())).collect();
    assert_eq!(roles, [
        ("decision", "shop/hold-payments"),
        ("implementation", "src/card.rs"),
        ("meaning", "rule"),
        ("method", "lint"),
        ("runner", "tools/runner.py"),
        ("subject", "pay/charge/card"),
        ("test", "tests/card_test.rs"),
    ]);
    // A change to a test of one rule reopens only the checks on that rule.
    std::fs::write(root.join("tests/card_test.rs"), concat!("fn helper() {}\n\n// ", "spec: pay/charge/card [unit]\nfn charges_once() { once() }\n")).unwrap();
    assert_eq!(convention_checks(&ws, &root), [
        check("lint", "pay/charge/card", "test", "stale"),
        check("lint", "shop/hold", "test", "valid"),
        check("style", "pay/charge/card", "test", "stale"),
        check("style", "shop/hold", "test", "valid"),
    ]);
    let stale = ws.checks(&root).unwrap().into_iter().find(|c| c.subject == CONVENTION && c.state == "stale").unwrap();
    assert_eq!(stale.changed, ["changed test tests/card_test.rs"]);
    // So does a change to the meaning of the rule, and a change to the decision reopens every one.
    std::fs::write(root.join("specs/shop/adr/hold-payments.md"), ADR.replace("stranger", "seller they do not know")).unwrap();
    let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();
    assert!(convention_checks(&ws, &root).iter().all(|c| c.3 == "stale"));
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/a-convention-passes-with-the-tests-that-follow-it-and-fails-with-one-that-breaks-it [unit]
#[test]
fn a_convention_passes_with_tests_that_follow_it_and_fails_with_one_that_breaks_it() {
    let (root, ws) = project("convention-breaks", SHOP);
    assert!(run(&ws, &root).iter().all(|(_, passed)| *passed));
    // The refund does not rest on the decision: its test reads the clock and breaks nothing.
    let status = |ws: &Workspace| ws.status(&root).unwrap().into_iter().find(|r| r.reference == CONVENTION).unwrap();
    assert_eq!(status(&ws).state, crate::verify::State::Passed);
    // A test of a rule that rests on it breaks the convention on that rule only.
    std::fs::write(root.join("tests/hold_test.rs"), concat!("// ", "spec: shop/hold [unit]\nfn holds() { CLOCK }\n")).unwrap();
    let ran = run(&ws, &root);
    let failed: Vec<&str> = ran.iter().filter(|(_, passed)| !passed).map(|(id, _)| id.as_str()).collect();
    assert_eq!(failed, [format!("{CONVENTION}[lint]@shop/hold"), format!("{CONVENTION}[style]@shop/hold")]);
    let row = status(&ws);
    assert_eq!(row.state, crate::verify::State::Failed);
    assert_eq!(row.why.as_deref(), Some("lint test unmet on shop/hold"));
    let states: Vec<(&str, Option<&str>, crate::verify::State)> = row.checks.iter().map(|k| (k.method.as_str(), k.on.as_deref(), k.state)).collect();
    use crate::verify::State::{Failed, Passed};
    assert_eq!(states, [("lint", Some("pay/charge/card"), Passed), ("lint", Some("shop/hold"), Failed), ("style", Some("pay/charge/card"), Passed), ("style", Some("shop/hold"), Failed)]);
    let items = ws.validate(&root, Validation::List).unwrap().items;
    let unmet: Vec<(&str, Option<&str>, &str)> = items.iter().filter(|i| i.subject == CONVENTION).map(|i| (i.method.as_deref().unwrap(), i.on.as_deref(), i.state)).collect();
    assert_eq!(unmet, [("lint", Some("shop/hold"), "unmet"), ("style", Some("shop/hold"), "unmet")]);
    // The rule it is checked on keeps its own state: the convention fails, not the rule.
    let hold = ws.status(&root).unwrap().into_iter().find(|r| r.reference == "shop/hold").unwrap();
    assert_eq!(hold.state, crate::verify::State::Passed);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: protocol/projects-can-connect-independent-tools-and-check-their-results/a-convention-check-carries-the-files-of-the-rule-it-is-on [unit]
#[test]
fn the_runner_gets_the_rule_each_check_is_on_with_its_tests_and_their_lines_and_its_code() {
    let (root, ws) = project("convention-protocol", SHOP);
    run(&ws, &root);
    let asked = requests(&root, "run");
    let card = asked.iter().find(|c| c["id"] == format!("{CONVENTION}[lint]@pay/charge/card")).unwrap();
    assert_eq!(card, &serde_json::json!({
        "id": format!("{CONVENTION}[lint]@pay/charge/card"),
        "rule": CONVENTION,
        "files": ["tests/card_test.rs"],
        "links": [{ "file": "tests/card_test.rs", "line": 3 }],
        "convention": { "rule": CONVENTION, "applies_to": "shop/hold-payments" },
        "subject": { "rule": "pay/charge/card", "tests": [{ "file": "tests/card_test.rs", "line": 3 }], "code": ["src/card.rs"] },
    }));
    // A check of a rule keeps exactly the fields it had: a runner of probata.methods/1 reads it as before.
    let hold = asked.iter().find(|c| c["id"] == "shop/hold[unit]").unwrap();
    assert_eq!(hold, &serde_json::json!({ "id": "shop/hold[unit]", "rule": "shop/hold", "files": ["tests/hold_test.rs"], "links": [{ "file": "tests/hold_test.rs", "line": 1 }] }));
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/a-convention-without-subjects-cannot-pass [unit]
#[test]
fn a_convention_on_which_no_rule_rests_cannot_pass() {
    let alone = SHOP.replace("    Rests on: hold-payments\n", "");
    let pay = PAY.replace("  @decision:shop/hold-payments\n", "");
    let (root, _) = project("convention-alone", &alone);
    std::fs::write(root.join("specs/pay/pay.feature"), pay).unwrap();
    std::fs::write(root.join("specs/pay/pay.toml"), "").unwrap();
    let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();
    let warned: Vec<String> = ws.diags.iter().map(|d| format!("{} {}", d.code, d.message)).collect();
    assert_eq!(warned, ["W117 convention `held-payments-are-tested-on-a-given-time` applies to `shop/hold-payments`, and no rule rests on it: it has nothing to check and cannot pass"]);
    assert!(run(&ws, &root).iter().all(|(id, _)| !id.starts_with(CONVENTION)), "a convention with nothing to check ran");
    let items = ws.validate(&root, Validation::List).unwrap().items;
    let left: Vec<(&str, &str, &str, Option<&str>)> = items.iter().filter(|i| i.subject == CONVENTION).map(|i| (i.method.as_deref().unwrap(), i.kind, i.state, i.on.as_deref())).collect();
    assert_eq!(left, [("lint", "untested", "missing", None), ("style", "untested", "missing", None)]);
    let lint = items.iter().find(|i| i.subject == CONVENTION).unwrap();
    assert!(lint.read.contains(&"[lint] no rule rests on shop/hold-payments: the convention has nothing to check and cannot pass".to_string()), "{:?}", lint.read);
    let row = ws.status(&root).unwrap().into_iter().find(|r| r.reference == CONVENTION).unwrap();
    assert_eq!((row.state, row.why.as_deref()), (crate::verify::State::NotVerified, Some("lint: no rule rests on shop/hold-payments")));
    assert_eq!(convention_checks(&ws, &root), [("lint".to_string(), None, "untested", "missing"), ("style".to_string(), None, "untested", "missing")]);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/validate-status-and-coverage-show-each-convention-check [unit]
#[test]
fn coverage_shows_each_check_of_a_convention_with_what_it_reads_and_its_state() {
    let (root, ws) = project("convention-coverage", SHOP);
    run(&ws, &root);
    let report = crate::coverage::report(&ws.model, &root).unwrap();
    let shown = serde_json::to_value(&report.conventions).unwrap();
    assert_eq!(shown[0]["ref"], CONVENTION);
    assert_eq!(shown[0]["applies_to"], "shop/hold-payments");
    assert_eq!(shown[0]["checks"][0], serde_json::json!({ "method": "lint", "on": "pay/charge/card", "tests": ["tests/card_test.rs:3"], "code": ["src/card.rs"], "state": "passed" }));
    assert_eq!(shown[0]["checks"].as_array().unwrap().len(), 4);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/one-check-per-method-and-rule-that-follows-it [unit]
#[test]
fn renaming_a_rule_a_convention_is_checked_on_keeps_its_results() {
    let (root, ws) = project("convention-rename", SHOP);
    run(&ws, &root);
    ws.rename(&root, "shop/hold", crate::rename::Target::Title("Hold the payment".into())).unwrap();
    let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();
    let on_hold: Vec<_> = convention_checks(&ws, &root).into_iter().filter(|c| c.1.as_deref() == Some("shop/hold-the-payment")).collect();
    assert_eq!(on_hold, [check("lint", "shop/hold-the-payment", "test", "valid"), check("style", "shop/hold-the-payment", "test", "valid")]);
    let _ = std::fs::remove_dir_all(&root);
}

/// The shop with the convention judged by an agent instead of its runners.
fn judged(name: &str, shop: &str) -> (PathBuf, Workspace) {
    let methods = format!("{METHODS}\n[method.review]\njudged = \"agent\"\n");
    let shop = shop.replace("  @lint @style\n", "  @review\n").replace("    Applies to: hold-payments\n", "    Applies to: hold-payments\n    Criteria: every test gives the time as a value\n");
    project_with(name, &methods, &shop)
}

fn judge(ws: &Workspace, root: &Path, verdict: &str, on: Option<&str>) -> Result<crate::verify::Judged, String> {
    ws.judge(root, &crate::verify::JudgeArgs {
        reference: CONVENTION.into(),
        kind: "judgment".into(),
        verdict: verdict.into(),
        reasoning: "read every test and its code".into(),
        method: Some("review".into()),
        by: Some("agent".into()),
        on: on.map(str::to_string),
        ..Default::default()
    })
}

/// The pending items of the convention: method, kind, state and the rule each is on.
fn convention_items(ws: &Workspace, root: &Path) -> Vec<(String, &'static str, &'static str, Option<String>)> {
    ws.validate(root, Validation::List).unwrap().items.into_iter().filter(|i| i.subject == CONVENTION).map(|i| (i.method.unwrap(), i.kind, i.state, i.on)).collect()
}

fn judgment(on: Option<&str>, state: &'static str) -> (String, &'static str, &'static str, Option<String>) {
    ("review".into(), "judgment", state, on.map(str::to_string))
}

// spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/an-agent-judges-a-convention-on-each-rule-that-follows-it [unit]
#[test]
fn an_agent_judges_a_convention_on_each_rule_that_follows_it_reading_its_tests_and_code() {
    let (root, ws) = judged("convention-judged", SHOP);
    assert_eq!(convention_items(&ws, &root), [judgment(Some("pay/charge/card"), "missing"), judgment(Some("shop/hold"), "missing")]);
    // Validate lists what the judge reads: the convention, its criteria, the rule, each mark of a
    // test that cites it and its code.
    let items = ws.validate(&root, Validation::List).unwrap().items;
    let card = items.iter().find(|i| i.subject == CONVENTION && i.on.as_deref() == Some("pay/charge/card")).unwrap();
    let prefix = format!("{}/", root.display());
    let read: Vec<String> = card.read.iter().map(|l| l.replace(&prefix, "")).collect();
    assert_eq!(read, [
        "specs/shop/shop.feature:15",
        "[review] on pay/charge/card specs/pay/pay.feature:7",
        "[review] criterion: every test gives the time as a value",
        "[review] test tests/card_test.rs:3",
        "[review] code src/card.rs",
    ]);
    // The fingerprint rests on the convention, its criteria, its decision, the rule, its tests and its code.
    let on_card = |ws: &Workspace| ws.checks(&root).unwrap().into_iter().find(|c| c.subject == CONVENTION && c.on.as_deref() == Some("pay/charge/card")).unwrap();
    let roles: Vec<(String, String)> = on_card(&ws).inputs.iter().map(|i| (i.role.clone(), i.id.clone())).collect();
    let roles: Vec<(&str, &str)> = roles.iter().map(|(r, i)| (r.as_str(), i.as_str())).collect();
    assert_eq!(roles, [
        ("code", "src/card.rs"),
        ("criteria", "rule"),
        ("decision", "shop/hold-payments"),
        ("meaning", "rule"),
        ("method", "review"),
        ("subject", "pay/charge/card"),
        ("test", "tests/card_test.rs"),
    ]);
    // One verdict per rule, kept in the ledger of the convention's component with what it rests on.
    let judged = judge(&ws, &root, "met", Some("pay/charge/card")).unwrap();
    assert_eq!(judged.on.as_deref(), Some("pay/charge/card"));
    assert_eq!(convention_items(&ws, &root), [judgment(Some("shop/hold"), "missing")]);
    judge(&ws, &root, "met", Some("shop/hold")).unwrap();
    assert!(convention_items(&ws, &root).is_empty());
    let ledger = crate::ledger::store::open(&root).unwrap();
    let check = on_card(&ws);
    assert_eq!((check.kind, check.state, check.by.as_deref()), ("judgment", "valid", Some("agent")));
    let key = "shop/conventions/held-payments-are-tested-on-a-given-time/review/pay/charge/card.json";
    let entry: crate::ledger::JudgedEntry = serde_json::from_str(&ledger.read(key).unwrap().unwrap_or_else(|| panic!("{key}"))).unwrap();
    assert_eq!((Some(&entry.entries[0].fingerprint), entry.entries[0].verdict.as_str()), (check.fingerprint.as_ref(), "met"));
    assert!(entry.entries[0].inputs.is_empty());
    let row = ws.status(&root).unwrap().into_iter().find(|r| r.reference == CONVENTION).unwrap();
    assert_eq!(row.state, crate::verify::State::Passed);
    // A change to the tests of one rule reopens the judgment on that rule only.
    std::fs::write(root.join("tests/card_test.rs"), concat!("fn helper() {}\n\n// ", "spec: pay/charge/card [unit]\nfn charges_once() { once() }\n")).unwrap();
    assert_eq!(convention_items(&ws, &root), [judgment(Some("pay/charge/card"), "stale")]);
    assert_eq!(on_card(&ws).changed, ["changed test tests/card_test.rs"]);
    // So does a change to its code; the judgment on the other rule holds.
    std::fs::write(root.join("src/hold.rs"), concat!("// ", "implements: shop/hold\nfn hold() { wait() }\n")).unwrap();
    assert_eq!(convention_items(&ws, &root), [judgment(Some("pay/charge/card"), "stale"), judgment(Some("shop/hold"), "stale")]);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/a-convention-is-checked-on-every-rule-that-follows-it/judge-a-convention-on-one-rule [unit]
#[test]
fn a_convention_is_judged_on_one_rule_at_a_time_and_never_on_a_rule_with_nothing_to_read() {
    let (root, ws) = judged("convention-judge-on", SHOP);
    // It names the rule it judges, one the convention applies to.
    assert_eq!(judge(&ws, &root, "met", None).unwrap_err(), format!("`{CONVENTION}` is a convention, judged on each rule that follows it: pass --on with one of pay/charge/card, shop/hold"));
    assert_eq!(judge(&ws, &root, "met", Some("shop/refund")).unwrap_err(), format!("`{CONVENTION}` does not apply to `shop/refund`: pass --on with one of pay/charge/card, shop/hold"));
    // An unmet verdict on one rule fails the convention there, and the rule keeps its own state.
    judge(&ws, &root, "met", Some("pay/charge/card")).unwrap();
    judge(&ws, &root, "unmet", Some("shop/hold")).unwrap();
    let row = ws.status(&root).unwrap().into_iter().find(|r| r.reference == CONVENTION).unwrap();
    assert_eq!((row.state, row.why.as_deref()), (crate::verify::State::Failed, Some("review judgment unmet on shop/hold")));
    let states: Vec<(&str, Option<&str>, crate::verify::State)> = row.checks.iter().map(|k| (k.method.as_str(), k.on.as_deref(), k.state)).collect();
    assert_eq!(states, [("review", Some("pay/charge/card"), crate::verify::State::Passed), ("review", Some("shop/hold"), crate::verify::State::Failed)]);
    let hold = ws.status(&root).unwrap().into_iter().find(|r| r.reference == "shop/hold").unwrap();
    assert_eq!(hold.state, crate::verify::State::NotVerified);
    // `--on` belongs to a convention judged rule by rule.
    let refund = ws.judge(&root, &crate::verify::JudgeArgs { reference: "shop/refund".into(), kind: "adequate".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: Some("w".into()), on: Some("shop/hold".into()), ..Default::default() });
    assert_eq!(refund.unwrap_err(), "--on names the rule a convention is judged on: it goes with --method");
    let _ = std::fs::remove_dir_all(&root);

    // A rule with no test that cites it and no code has nothing to judge: it is refused.
    let (root, ws) = judged("convention-judge-nothing", SHOP);
    std::fs::write(root.join("tests/card_test.rs"), "fn charges_once() {}\n").unwrap();
    std::fs::write(root.join("src/card.rs"), "fn charge() {}\n").unwrap();
    let items = ws.validate(&root, Validation::List).unwrap().items;
    let card = items.iter().find(|i| i.subject == CONVENTION && i.on.as_deref() == Some("pay/charge/card")).unwrap();
    assert_eq!((card.kind, card.state), ("judgment", "missing"));
    assert_eq!(card.read.last().unwrap(), "[review] pay/charge/card has no test that cites it and no code that says `implements:` it");
    assert_eq!(judge(&ws, &root, "met", Some("pay/charge/card")).unwrap_err(), "pay/charge/card has no test that cites it and no code that says `implements:` it: add it before judging");
    assert!(ws.checks(&root).unwrap().iter().find(|c| c.subject == CONVENTION && c.on.as_deref() == Some("pay/charge/card")).unwrap().fingerprint.is_none());
    judge(&ws, &root, "met", Some("shop/hold")).unwrap();
    let _ = std::fs::remove_dir_all(&root);

    // A convention no rule rests on has nothing to judge and cannot pass.
    let (root, _) = judged("convention-judge-alone", &SHOP.replace("    Rests on: hold-payments\n", ""));
    std::fs::write(root.join("specs/pay/pay.feature"), PAY.replace("  @decision:shop/hold-payments\n", "")).unwrap();
    std::fs::write(root.join("specs/pay/pay.toml"), "").unwrap();
    let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();
    assert_eq!(convention_items(&ws, &root), [judgment(None, "missing")]);
    assert_eq!(judge(&ws, &root, "met", None).unwrap_err(), format!("no rule rests on shop/hold-payments: the convention `{CONVENTION}` has nothing to judge"));
    let row = ws.status(&root).unwrap().into_iter().find(|r| r.reference == CONVENTION).unwrap();
    assert_eq!((row.state, row.why.as_deref()), (crate::verify::State::NotVerified, Some("review: no rule rests on shop/hold-payments")));
    let _ = std::fs::remove_dir_all(&root);
}
