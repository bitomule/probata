//! What `graph` and `view` give a client that draws the specs as a map.

use serde_json::{Value, json};

use crate::changes::Baseline;
use crate::model::Model;
use crate::verify::tests::repo;

const PROJECT: &str = "[method.unit]\n";

fn model(files: &[(&str, &str)]) -> Model {
    let sources: Vec<(String, String)> = files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
    let (model, diags) = crate::analyze(&sources);
    assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
    model
}

/// `graph` and `view` of `after`, against `before` when there is one.
fn outputs(after: &Model, before: Option<&[(&str, &str)]>, files: &[(&str, &str)]) -> (Value, Value) {
    let base = before.map(|b| Baseline { rev: "HEAD".into(), model: model(b), errors: 0 });
    let root = repo(&format!("map-{:?}", std::thread::current().id()), files);
    let cx = crate::verify::context(after, &root).unwrap();
    let graph = crate::graph::graph(after, Some(&cx), base.as_ref()).unwrap();
    let views = crate::view::views_against(after, None, base.as_ref(), Some(&cx));
    std::fs::remove_dir_all(&root).unwrap();
    (graph, views)
}

fn compare(before: &[(&str, &str)], after: &[(&str, &str)]) -> (Value, Value) {
    outputs(&model(after), Some(before), after)
}

fn named<'a>(list: &'a Value, key: &str, name: &str) -> &'a Value {
    list.as_array().unwrap().iter().find(|x| x[key] == json!(name)).unwrap_or_else(|| panic!("no {name} in {list}"))
}

const PROSE: &str = "Feature: Shop\n  Why the shop holds money.\n\n  Rule: Payments\n    Why payments are held.\n\n    Given: not a key\n\n    @unit\n    Scenario: Hold\n      A held payment protects the buyer.\n      Criteria: the money is held\n      When the buyer pays\n      Then hold the money\n";

// spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/explain-specs-and-scenarios-in-prose [unit]
#[test]
fn components_specs_and_scenarios_carry_their_prose() {
    let files = [("specs/probata.toml", PROJECT), ("specs/shop.feature", PROSE)];
    let (graph, views) = outputs(&model(&files), None, &files);
    for (rules, key) in [(&graph["rules"], "ref"), (&views["views"], "ref")] {
        assert_eq!(named(rules, key, "shop/payments")["description"], json!("Why payments are held.\n\nGiven: not a key"));
        assert_eq!(named(rules, key, "shop/payments/hold")["description"], json!("A held payment protects the buyer."));
    }
    for output in [&graph, &views] {
        assert_eq!(named(&output["components"], "id", "shop")["description"], json!("Why the shop holds money."));
    }
}

// spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/show-earlier-prose-without-calling-it-a-change [unit]
#[test]
fn prose_alone_changes_no_mark_and_keeps_every_fingerprint() {
    let edited = PROSE.replace("Why the shop holds money.", "Why it holds it.").replace("A held payment protects the buyer.\n", "");
    let files = |feature| [("specs/probata.toml", PROJECT), ("specs/shop.feature", feature)];
    let (graph, views) = compare(&files(PROSE), &files(&edited));
    for rules in [&graph["rules"], &views["views"]] {
        let hold = named(rules, "ref", "shop/payments/hold");
        assert_eq!((&hold["change"], &hold["was"]), (&json!("unchanged"), &json!({ "description": "A held payment protects the buyer." })));
        assert!(hold.get("description").is_none());
        assert!(named(rules, "ref", "shop/payments").get("was").is_none());
    }
    for output in [&graph, &views] {
        let shop = named(&output["components"], "id", "shop");
        assert_eq!((&shop["change"], &shop["was"]), (&json!("unchanged"), &json!({ "description": "Why the shop holds money." })));
        assert_eq!(output["against"]["counts"]["rules"]["unchanged"], json!(2));
        assert_eq!(output["against"]["reopens"], json!({ "tests": [], "judgements": [] }));
    }
    let hashes = |feature| model(&files(feature)).components["shop"].rules.iter().map(crate::verify::rule_hash).collect::<Vec<_>>();
    assert_eq!(hashes(PROSE), hashes(&edited));
}

// spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/name-the-steps-a-change-adds-and-removes [unit]
#[test]
fn a_changed_rule_says_which_steps_were_added_and_removed() {
    let before = "@unit\nFeature: Shop\n\n  Scenario: Hold\n    Given a buyer\n    And a seller\n    When the buyer pays\n    Then hold the money\n";
    let after = before.replace("And a seller", "And an escrow\n      | holds |\n      | money |").replace("Then hold the money", "Then hold the money\n    And tell the seller");
    let files = |feature| [("specs/probata.toml", PROJECT), ("specs/shop.feature", feature)];
    let (graph, views) = compare(&files(before), &files(&after));
    for rules in [&graph["rules"], &views["views"]] {
        assert_eq!(named(rules, "ref", "shop/hold")["step_changes"], json!({
            "given": [
                { "text": "a buyer", "change": "unchanged" },
                { "text": "a seller", "change": "removed" },
                { "text": "an escrow", "table": [["holds"], ["money"]], "change": "added" },
            ],
            "when": [{ "text": "the buyer pays", "change": "unchanged" }],
            "then": [{ "text": "hold the money", "change": "unchanged" }, { "text": "tell the seller", "change": "added" }],
        }));
    }
}

// spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/count-changes-by-component [unit]
#[test]
fn each_component_counts_its_own_changes() {
    let shop = "@unit\nFeature: Shop\n\n  Scenario: Hold\n    When the buyer pays\n    Then hold the money\n";
    let mail = "@unit\nFeature: Mail\n\n  Scenario: Send\n    When paid\n    Then send a receipt\n";
    let before = [("specs/probata.toml", PROJECT), ("specs/shop.feature", shop), ("specs/mail/mail.feature", mail)];
    let changed = shop.replace("hold the money", "keep the money");
    let (graph, views) = compare(&before, &[("specs/probata.toml", PROJECT), ("specs/shop.feature", &changed)]);
    let none = json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 0 });
    for output in [&graph, &views] {
        let counts = |id: &str| named(&output["components"], "id", id)["counts"].clone();
        assert_eq!(counts("shop")["rules"], json!({ "new": 0, "changed": 1, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 0 }));
        assert_eq!(counts("mail")["rules"], json!({ "new": 0, "changed": 0, "moved": 0, "renamed": 0, "removed": 1, "unchanged": 0 }));
        assert_eq!(counts("mail")["events"], none);
        assert_eq!(counts("mail")["decisions"]["removed"], json!(0));
    }
}

const JUDGED: &str = "[method.read]\njudged = \"agent\"\n\n[method.look]\njudged = \"capture\"\nby = \"person\"\n";

const PAYMENTS: &str = "Feature: Shop\n\n  @read\n  Scenario: Hold\n    Criteria: the money is held\n    When the buyer pays\n    Then hold the money\n\n  @look\n  Scenario: Receipt\n    Criteria: the total shows\n    Evidence: shots/receipt.txt\n    When paid\n    Then show a receipt\n\n  @read\n  Scenario: Refund\n    Criteria: the money returns\n    When refunded\n    Then return the money\n\n  @decision:careful\n  @read\n  Scenario: Release\n    Criteria: the seller is paid\n    When confirmed\n    Then release the money\n\n  @read\n  Scenario: Logged\n    Applies to: careful\n    Criteria: every money move is logged\n    When money moves\n    Then log it\n";

const ADR: &str = "---\ntitle: Be careful with money\n---\nMoney is not ours.\n";

// spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/name-the-judgments-a-change-reopens [unit]
#[test]
fn the_judgments_listed_as_reopened_are_the_ones_validate_leaves_pending() {
    let files = |feature| [
        ("specs/probata.toml", JUDGED), ("specs/shop.feature", feature), ("specs/adr/careful.md", ADR),
        ("src/shop.rs", concat!("// ", "implements: shop\n")), ("shots/receipt.txt", "total 3\n"),
    ];
    let before = model(&files(PAYMENTS));
    let root = repo("map-judged", &files(PAYMENTS));
    let judged = |cx: &crate::verify::Context| crate::verify::validate(cx).unwrap().into_iter().filter(|i| i.kind == "judgment")
        .map(|i| (i.subject, i.method.unwrap(), i.on)).collect::<std::collections::BTreeSet<_>>();
    let cx = crate::verify::context_with_ledger(&before, &root).unwrap();
    for (reference, method, on) in judged(&cx) {
        let by = before.judged[&method].by.clone();
        crate::verify::judge(&cx, &crate::verify::JudgeArgs {
            reference, kind: "judgment".into(), method: Some(method), by: Some(by), on,
            verdict: "met".into(), reasoning: "read".into(), nearest_wrong: None, model: None,
        }).unwrap();
    }
    assert!(judged(&crate::verify::context_with_ledger(&before, &root).unwrap()).is_empty());
    let edited = PAYMENTS
        .replace("Then hold the money", "Then keep the money")
        .replace("Then show a receipt", "Then print a receipt")
        .replace("Scenario: Refund", "Scenario: Give back")
        .replace("Then release the money", "Then pay the seller");
    std::fs::write(root.join("specs/shop.feature"), &edited).unwrap();
    let after = model(&files(&edited));
    let cx = crate::verify::context_with_ledger(&after, &root).unwrap();
    let pending = judged(&cx);
    let base = Baseline { rev: "HEAD".into(), model: model(&files(PAYMENTS)), errors: 0 };
    let listed = crate::changes::summary(&base, &after, Some(&cx))["reopens"]["judgements"].clone();
    std::fs::remove_dir_all(&root).unwrap();
    let entry = |r: &str, method: &str, by: &str| json!({ "ref": r, "kind": "judgment", "method": method, "by": by });
    let on = |subject: &str| json!({ "ref": "shop/logged", "kind": "judgment", "method": "read", "by": "agent", "on": subject });
    assert_eq!(listed, json!([
        entry("shop/give-back", "read", "agent"),
        entry("shop/hold", "read", "agent"),
        on("shop/release"),
        entry("shop/receipt", "look", "person"),
        entry("shop/release", "read", "agent"),
    ]));
    let listed: std::collections::BTreeSet<_> = listed.as_array().unwrap().iter()
        .map(|j| (j["ref"].as_str().unwrap().to_string(), j["method"].as_str().unwrap().to_string(), j["on"].as_str().map(str::to_string))).collect();
    assert_eq!(listed, pending);
}

// spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/keep-a-removed-state-machine-whole [unit]
#[test]
fn a_removed_machine_keeps_its_states() {
    let feature = "@unit\nFeature: Shop\n\n  Scenario: Hold\n    When the buyer pays\n    Then hold the money\n";
    let machine = "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n";
    let before = [("specs/probata.toml", PROJECT), ("specs/shop.feature", feature), ("specs/shop.toml", machine)];
    let (graph, views) = compare(&before, &[("specs/probata.toml", PROJECT), ("specs/shop.feature", feature)]);
    let states = json!([{ "id": "placed", "initial": true, "final": false }, { "id": "paid", "initial": false, "final": true }]);
    for removed in [named(&graph["machines"], "ref", "shop/Order"), named(&views["views"], "ref", "shop/Order")] {
        assert_eq!((&removed["change"], &removed["states"]), (&json!("removed"), &states));
    }
    let edge = &named(&views["views"], "ref", "shop/Order")["edges"][0];
    assert_eq!((&edge["from"], &edge["to"], &edge["change"]), (&json!("placed"), &json!("paid"), &json!("removed")));
}
