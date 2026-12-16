// implements: language
//! The pilot's proof: the shop and the ledger's own specs, written as `.feature`, TOML and
//! Markdown files, are the model and the fingerprints of their `.probata` originals.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::model::Model;
use crate::verify::{self, tests::repo};
use crate::{Source, Validation, read};

const SHOP_PROBATA: &str = include_str!("../corpus/gherkin-pilot/shop/checkout.probata");
const SHOP_FEATURE: &str = include_str!("../examples/shop/specs/checkout.feature");
const SHOP_TOML: &str = include_str!("../examples/shop/specs/checkout.toml");
const SHOP_PROJECT: &str = include_str!("../examples/shop/specs/probata.toml");
const SHOP_ADR: &str = include_str!("../examples/shop/specs/adr/hold-payments.md");
const LEDGER_PROBATA: &str = include_str!("../corpus/gherkin-pilot/ledger.probata");
const LEDGER_FEATURE: &str = include_str!("../specs/ledger.feature");
const METHODS: &str = include_str!("../specs/methods.probata");

fn model(files: &[(&str, &str)]) -> Model {
    let sources: Vec<(String, String)> = files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
    let (model, diags) = crate::analyze(&sources);
    assert!(diags.is_empty(), "{diags:?}");
    model
}

/// What a model says, without where it was written and with the rules in id order: Gherkin puts
/// a feature's own scenarios before its rules, so the order of a file is not kept.
fn meaning(m: &Model) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.remove("loc");
                o.remove("files");
                o.remove("source");
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(m).unwrap();
    // A method is declared where it is: its place is not its meaning.
    let declared: Vec<String> = v["methods"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect();
    v["methods"] = json!(declared);
    for c in v["components"].as_object_mut().unwrap().values_mut() {
        c["rules"].as_array_mut().unwrap().sort_by_key(|r| r["id"].as_str().unwrap().to_string());
    }
    strip(&mut v);
    v
}

/// The views of the model without their positions, in reference order.
fn views(m: &Model) -> Value {
    let mut v = crate::view::views(m, None);
    let list = v["views"].as_array_mut().unwrap();
    list.sort_by_key(|x| x["ref"].as_str().unwrap().to_string());
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.remove("source");
                o.remove("files");
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut v);
    v
}

/// The fingerprint of every rule, decision and event: what a ledger entry is a pass of.
fn fingerprints(m: &Model) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for c in m.components.values() {
        for r in &c.rules {
            out.insert(format!("rule {}/{}", c.id, r.id), verify::rule_hash(r));
        }
        for d in &c.decisions {
            out.insert(format!("decision {}/{}", c.id, d.id), verify::decision_hash(d));
        }
        for machine in &c.machines {
            for t in &machine.transitions {
                out.insert(format!("event {}/{}/{}", c.id, machine.id, t.event), verify::event_hash(machine, &t.event));
            }
        }
    }
    out
}

// spec: language/a-converted-spec-is-the-same-model-with-the-same-fingerprints [unit]
#[test]
fn the_shop_in_gherkin_is_the_model_and_the_fingerprints_of_the_original() {
    let original = model(&[("checkout.probata", SHOP_PROBATA)]);
    let converted = model(&[
        ("specs/probata.toml", SHOP_PROJECT),
        ("specs/checkout.feature", SHOP_FEATURE),
        ("specs/checkout.toml", SHOP_TOML),
        ("specs/adr/hold-payments.md", SHOP_ADR),
    ]);
    assert_eq!(meaning(&original), meaning(&converted));
    assert_eq!(views(&original), views(&converted));
    let prints = fingerprints(&original);
    assert_eq!(prints.len(), 10, "{prints:?}");
    assert_eq!(prints, fingerprints(&converted));
}

// spec: language/a-converted-spec-is-the-same-model-with-the-same-fingerprints [unit]
#[test]
fn the_ledger_spec_in_gherkin_is_the_model_and_the_fingerprints_of_the_original() {
    let original = model(&[("methods.probata", METHODS), ("ledger.probata", LEDGER_PROBATA)]);
    let converted = model(&[("methods.probata", METHODS), ("ledger.feature", LEDGER_FEATURE)]);
    assert_eq!(meaning(&original), meaning(&converted));
    assert_eq!(views(&original), views(&converted));
    let prints = fingerprints(&original);
    assert_eq!(prints.len(), 5, "{prints:?}");
    assert_eq!(prints, fingerprints(&converted));
}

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
    reply["results"] = [{"id": i, "passed": True, "detail": i} for i in ids]
print(json.dumps(reply))
"#;

/// The marks that make the shop's rules and events provable by `unit`.
const MARKS: &str = "// spec: checkout/shipping-price [unit]\n// spec: checkout/shipping-price/heavy-parcels [unit]\n// spec: checkout/shipping-price/free-over-50 [unit]\n// spec: checkout/refund-window [unit]\n// spec: checkout/Order/pay [unit]\n// spec: checkout/Order/ship [unit]\n// spec: checkout/Order/deliver [unit]\n// spec: checkout/Order/cancel [unit]\n";

// spec: language/a-converted-spec-is-the-same-model-with-the-same-fingerprints [unit]
#[test]
fn what_the_original_recorded_stays_valid_in_the_converted_files_and_nothing_runs_again() {
    use std::os::unix::fs::PermissionsExt;
    let root = repo("gherkin-ledger", &[
        ("specs/checkout.probata", &SHOP_PROBATA.replace("method unit uses bazel/test;", "method unit;\n\nrunner unit \"tools/runner.py\" {\n  inputs: [\"state.txt\"]\n}")),
        ("tests/checkout_test.rs", MARKS),
        ("state.txt", "ok\n"),
        ("tools/runner.py", RUNNER),
    ]);
    std::fs::set_permissions(root.join("tools/runner.py"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let specs = [root.join("specs")];
    let run = Validation::Run { all: false, component: None, report: None };
    let left = |v: &crate::Validated| {
        let mut items: Vec<String> = v.items.iter().map(|i| format!("{} {:?}", i.subject, i.state)).collect();
        items.sort();
        items
    };

    let first = read(&Source::Folder, &specs, &root).unwrap().validate(&root, run).unwrap();
    assert!(first.runs.iter().all(|r| r.passed) && !first.runs.is_empty(), "{:?}", first.runs.iter().map(|r| (&r.file, r.passed, &r.detail)).collect::<Vec<_>>());
    let asked = std::fs::read_to_string(root.join("asked.txt")).unwrap();

    // Convert: the same component in a `.feature`, a TOML file and an ADR.
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    std::fs::remove_file(root.join("specs/checkout.probata")).unwrap();
    write("specs/probata.toml", &format!("{SHOP_PROJECT}\n[runner.unit]\npath = \"tools/runner.py\"\ninputs = [\"state.txt\"]\n").replace("uses = \"bazel/test\"\n", ""));
    write("specs/checkout.feature", SHOP_FEATURE);
    write("specs/checkout.toml", SHOP_TOML);
    write("specs/adr/hold-payments.md", SHOP_ADR);

    let ws = read(&Source::Folder, &specs, &root).unwrap();
    assert!(ws.diags.is_empty(), "{:?}", ws.diags);
    let listed = ws.validate(&root, Validation::List).unwrap();
    // What was left to judge is the same: the manual rule and the composition of the parent. No
    // check of `unit` is left to run.
    assert_eq!(left(&listed), ["checkout/buyer-completes-purchase \"advice\"", "checkout/shipping-price \"missing\""]);
    assert_eq!(left(&first), left(&listed));
    let again = ws.validate(&root, Validation::Run { all: false, component: None, report: None }).unwrap();
    assert_eq!(left(&again), left(&listed));
    assert_eq!(std::fs::read_to_string(root.join("asked.txt")).unwrap(), asked, "a check ran again after the conversion");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: language/a-project-file-and-a-component-file-hold-what-a-feature-has-no-place-for [unit]
#[test]
fn the_files_of_a_gherkin_component_are_specs_and_not_code_a_spec_must_answer_for() {
    let root = repo("gherkin-coverage", &[
        ("specs/probata.toml", "[method.unit]\n"),
        ("specs/shop.feature", "@unit\nFeature: Shop\n\n  Scenario: Pay\n    When a buyer pays\n    Then the order is paid\n"),
        ("specs/shop.toml", "exempt = [\"docs/\"]\n"),
        ("specs/adr/hold.md", "---\ntitle: Hold\n---\nHold it.\n"),
        ("docs/notes.md", "notes\n"),
        ("src/pay.rs", "// implements: shop\nfn pay() {}\n"),
        ("tests/pay_test.rs", "// spec: shop/pay [unit]\n"),
    ]);
    let ws = read(&Source::Folder, &[root.join("specs")], &root).unwrap();
    assert!(ws.diags.iter().all(|d| d.code.starts_with('W')), "{:?}", ws.diags);
    let report = crate::coverage::report(&ws.model, &root).unwrap();
    let counted: Vec<&str> = report.files.iter().map(|f| f.file.as_str()).collect();
    assert_eq!(counted, ["docs/notes.md", "src/pay.rs", "tests/pay_test.rs"]);
    let _ = std::fs::remove_dir_all(&root);
}
