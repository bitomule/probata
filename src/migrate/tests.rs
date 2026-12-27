// implements: migration
//! Projects of the form before 0.11, with what had passed in them, written in the form of this version.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::*;
use crate::ledger::{JudgedEntry, Judgement};
use crate::verify::tests::repo;
use crate::Validation;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        ledger::store::close(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Project {
        Project(repo(&format!("migrate-{name}"), files))
    }

    fn specs(&self) -> Vec<PathBuf> {
        vec![self.0.join("specs")]
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }

    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        crate::folder::files(&self.0).unwrap().into_iter().map(|f| (f.clone(), std::fs::read(self.0.join(&f)).unwrap())).collect()
    }

    fn migrate(&self) -> Migration {
        migrate(&self.0, &self.specs(), false).unwrap_or_else(|why| panic!("{why:?}"))
    }

    /// Records a pass of every check but those of `pending`, and a `met` verdict of every judgment
    /// and review, in the form before 0.11.
    fn passed_before(&self, pending: &[&str]) {
        let ws = crate::load_before(&self.specs(), &self.0);
        assert!(ws.errors().next().is_none(), "{:?}", ws.diags);
        let cx = verify::context(&ws.model, &self.0).unwrap();
        let store = cx.ledger().unwrap();
        let met = |path: &Path, fingerprint: &str| {
            let entry = JudgedEntry { format: ledger::FORMAT, entries: vec![Judgement { fingerprint: fingerprint.into(), verdict: "met".into(), evidence: vec![], inputs: vec![], model: Some("a-model".into()) }] };
            ledger::write_entry_in(store, path, &entry).unwrap();
        };
        for (c, reference) in verify::units(&ws.model) {
            if let Some(e) = verify::evaluation(&cx, c, &reference).unwrap().filter(|_| !pending.contains(&reference.as_str())) {
                e.pass(&cx);
                e.judgments.iter().filter(|j| j.missing.is_none()).for_each(|j| met(&j.path, &j.fingerprint));
            }
            if let Some(parent) = verify::find_rule(&ws.model, &reference).filter(|r| r.has_children) {
                let review = crate::reviews::composition(&cx, c, parent).unwrap();
                met(&review.path, &review.fingerprint);
            }
        }
        crate::methods::settle(&cx, None).unwrap();
        store.save().unwrap();
    }

    /// What `validate --list` leaves, but reminders.
    fn left(&self) -> Vec<String> {
        ledger::store::close(&self.0);
        let ws = crate::load(&self.specs(), &self.0);
        let wrong: Vec<_> = ws.check_in(&self.0).into_iter().filter(|d| d.severity == Severity::Error && d.code != "P152").collect();
        assert!(wrong.is_empty(), "{wrong:?}");
        let items = ws.validate(&self.0, Validation::List).unwrap().items;
        items.into_iter().filter(|i| i.kind != "manual").map(|i| format!("{} {} {}", i.kind, i.subject, i.state)).collect()
    }
}

const TOOL: &str = r#"{"name":"tool","version":"1","protocol":"probata.methods/1","capabilities":{"test":{"resolve":"run","run":"run","evidence":"run"}}}"#;

const PROJECT: &str = "# What every test rests on.\nglobal = [\"rules.bzl\"]\n\n[method.unit]\nuses = \"tool/test\"\n\n# The whole program.\n[method.cli]\nuses = \"tool/test\"\n\n[method.manual]\n\n[method.review]\njudged = \"agent\"\ninstructions = \"docs/judge.md\"\n\n[method.shot]\njudged = \"capture\"\nby = \"person\"\n\n[runner.unit]\npath = \"extensions/tool/run\"\ncommand = [\"make\"]\ntimeout = \"10min\"\n\n[runner.cli]\npath = \"extensions/tool/run\"\ncommand = [\"make\"]\ntimeout = \"30min\" # it starts a server\n";

const SHOP: &str = "Feature: Shop\n\n  @unit @cli\n  Scenario: Pay\n    When a buyer pays\n    Then the payment is held\n\n  @cli @review\n  Scenario: Refund\n    Criteria: nothing is paid twice\n    When a buyer asks\n    Then it is paid\n\n  @shot\n  Scenario: Badge\n    Criteria: it reads shipped\n    Evidence: shots/*.png\n    When an order ships\n    Then the badge says so\n\n  @manual\n  Scenario: Packing\n    When a parcel is packed\n    Then it looks tidy\n\n  Rule: Parcels\n\n    @unit\n    Scenario: Label\n      When a parcel leaves\n      Then its label carries the address\n";

const STYLE: &str = "@cli\nFeature: Style\n\n  Scenario: Tests give the time\n    Applies to: shop-rules/given-time\n    When a test proves a rule that rests on it\n    Then it gives the time\n";

const PAY: &str = "Feature: Shop rules\n\n  @unit @decision:given-time\n  Scenario: Charge\n    When a card pays\n    Then it is charged once\n";

/// Two methods of one extension, judgments, a convention, a machine and a review of a parent rule.
fn shop(name: &str) -> Project {
    let project = Project::new(name, &[
        ("rules.bzl", "x = 1\n"),
        ("extensions/tool/extension.json", TOOL),
        ("extensions/tool/run", "#!/bin/sh\n"),
        ("specs/probata.toml", PROJECT),
        ("specs/shop.feature", SHOP),
        ("specs/shop.toml", "exempt = [\"docs/sample.md\"]\n\n[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n"),
        ("specs/style/style.feature", STYLE),
        ("specs/style/style.toml", "depends = [\"shop-rules\"]\n"),
        ("specs/rules/rules.feature", PAY),
        ("specs/rules/adr/given-time.md", "---\ntitle: Tests give the time\n---\nClocks drift.\n"),
        ("docs/judge.md", "Read all of it.\n"),
        ("docs/sample.md", concat!("Write `// ", "spec: shop/pay [unit]`.\n// ", "spec: shop/pay [unit]\n")),
        ("shots/a.png", "png"),
        ("src/refund.rs", concat!("// ", "implements: shop/refund\nfn refund() {}\n")),
        ("tests/pay.rs", concat!("// ", "spec: shop/pay [unit, cli]\nfn pays() {}\n")),
        ("tests/refund.py", concat!("# ", "spec: shop/refund [cli]\r\n")),
        ("tests/label.html", concat!("<!-- ", "spec: shop/parcels/label [unit] -->\n")),
        ("tests/order.rs", concat!("let x = 1; // ", "spec: shop/Order/pay [unit]\n")),
        ("tests/charge.rs", concat!("// ", "spec: shop-rules/charge [unit]\n")),
    ]);
    project
}

// spec: migration/what-passed-stays-passed
#[test]
fn a_project_is_written_in_the_new_form_and_what_passed_stays_passed() {
    let shop = shop("whole");
    shop.passed_before(&[]);
    let done = shop.migrate();
    assert_eq!(done.kept, Some(done.passed));
    assert_eq!(shop.left(), Vec::<String>::new());

    assert_eq!(shop.read("specs/probata.toml"), "# What every test rests on.\nglobal = [\"rules.bzl\"]\n\n# The whole program.\n\n[judge.agent]\ninstructions = \"docs/judge.md\"\n\n[judge.capture]\nby = \"person\"\n\n[runner.tool]\ncommand = [\"make\"]\ntimeout = \"30min\"\n");
    let feature = shop.read("specs/shop.feature");
    assert!(feature.contains("  @tool\n  Scenario: Pay\n") && feature.contains("  @tool @agent\n") && feature.contains("  @capture\n") && feature.contains("  @manual\n"), "{feature}");
    assert_eq!(shop.read("specs/style/style.feature"), STYLE.replace("@cli\n", ""), "the only extension needs no tag");
    assert_eq!(shop.read("specs/rules/rules.feature"), PAY.replace("@unit ", ""));
    assert!(!shop.read("specs/shop.toml").contains("verify"));
    assert_eq!(shop.read("tests/pay.rs"), concat!("// ", "spec: shop/pay\nfn pays() {}\n"));
    assert_eq!(shop.read("tests/refund.py"), concat!("# ", "spec: shop/refund\r\n"));
    assert_eq!(shop.read("tests/label.html"), concat!("<!-- ", "spec: shop/parcels/label -->\n"));
    assert_eq!(shop.read("tests/order.rs"), concat!("let x = 1; // ", "spec: shop/Order/pay\n"));
    assert!(shop.read("docs/sample.md").contains("[unit]"), "a file left out holds samples");
}

// spec: migration/what-passed-stays-passed
#[test]
fn what_was_pending_stays_pending_and_reopens_nothing_else() {
    let shop = shop("pending");
    shop.passed_before(&["shop-rules/charge"]);
    shop.migrate();
    assert_eq!(shop.left(), ["test shop-rules/charge missing"]);
}

// spec: migration/what-passed-stays-passed
#[test]
fn a_mark_nobody_read_before_makes_its_test_run() {
    let shop = shop("unread");
    shop.write("tests/charge.rs", concat!("// ", "spec: shop-rules/charge [unit]\n// ", "spec: shop-rules/charge\n"));
    shop.passed_before(&[]);
    shop.migrate();
    assert_eq!(shop.left(), ["test shop-rules/charge stale", "test style/tests-give-the-time missing"], "the convention reads that test too");
}

// spec: migration/all-or-nothing
#[test]
fn what_cannot_be_converted_is_listed_and_no_file_changes() {
    let changes: [(&str, &str, &str, &str, &str); 4] = [
        ("settings", "specs/probata.toml", "command = [\"make\"]\ntimeout = \"30min\"", "command = [\"other\"]", "`cli` and `unit` both become `tool`"),
        ("two-runners", "specs/probata.toml", "[method.cli]\nuses = \"tool/test\"\n", "[method.cli]\n", "rule `pay` has its tests run by"),
        ("judges", "specs/probata.toml", "[method.manual]\n", "[method.manual]\n\n[method.look]\njudged = \"capture\"\n", "`look` and `shot` both become `capture`"),
        ("old-error", "specs/shop.feature", "@manual", "@nothing", "P113"),
    ];
    for (name, file, from, to, why) in changes {
        let shop = shop(name);
        let text = shop.read(file);
        assert!(text.contains(from), "{name}");
        shop.write(file, &text.replace(from, to));
        let before = shop.files();
        let reasons = migrate(&shop.0, &shop.specs(), false).err().unwrap_or_else(|| panic!("{name} was converted"));
        assert!(reasons.iter().any(|r| r.contains(why)), "{name}: {reasons:?}");
        assert_eq!(shop.files(), before, "{name}");
    }
    let shop = shop("latin");
    std::fs::write(shop.0.join("tests/old.c"), b"/* spe\x63: shop/pay [unit] caf\xe9 */\n").unwrap();
    let before = shop.files();
    assert!(migrate(&shop.0, &shop.specs(), false).err().unwrap()[0].contains("tests/old.c"));
    assert_eq!(shop.files(), before);
}

// spec: migration/a-dry-run-writes-nothing
#[test]
fn a_dry_run_says_each_change_and_writes_nothing() {
    let shop = shop("dry");
    shop.passed_before(&[]);
    let (before, recorded) = (shop.files(), ledger::store::open(&shop.0).unwrap().digests().unwrap());
    let said = migrate(&shop.0, &shop.specs(), true).ok().unwrap();
    assert_eq!((shop.files(), ledger::store::open(&shop.0).unwrap().digests().unwrap()), (before, recorded));
    assert_eq!(said.kept, None);
    let pay = said.files.iter().find(|c| c.file == "tests/pay.rs").unwrap();
    assert_eq!(pay.lines(), [concat!("-// ", "spec: shop/pay [unit, cli]"), concat!("+// ", "spec: shop/pay")]);
    let written: Vec<String> = shop.migrate().files.into_iter().map(|c| c.file).collect();
    assert_eq!(written, said.files.into_iter().map(|c| c.file).collect::<Vec<_>>());
}

// spec: migration/it-can-run-again
#[test]
fn run_again_it_takes_out_the_methods_an_old_branch_brings() {
    let shop = shop("again");
    shop.passed_before(&[]);
    shop.migrate();
    assert!(shop.migrate().files.is_empty());
    shop.write("tests/more.rs", concat!("// ", "spec: shop/pay [unit]\n"));
    let done = shop.migrate();
    assert_eq!(done.files.iter().map(|c| c.file.as_str()).collect::<Vec<_>>(), ["tests/more.rs"]);
    assert_eq!(shop.read("tests/more.rs"), concat!("// ", "spec: shop/pay\n"));
    assert!(shop.left().iter().all(|l| l.starts_with("test shop/")), "only its component runs again: {:?}", shop.left());
}

// spec: migration/what-passed-stays-passed
#[test]
fn with_several_extensions_a_feature_says_once_what_runs_its_tests() {
    let ways: Ways = [("unit".to_string(), Way::Runs("bazel".into())), ("cli".into(), Way::Runs("bazel".into())), ("review".into(), Way::Judged("agent".into()))].into();
    let once = |text: &str| feature_text(text, &ways, Tags::Once("bazel".into()));
    assert_eq!(once("Feature: A\n\n  @unit @cli\n  Scenario: B\n"), "@bazel\nFeature: A\n\n  Scenario: B\n");
    assert_eq!(once("# language: es\n@spec:a.b # why\nCaracterística: A\n\n  @cli @wip\n  Escenario: B\n"), "# language: es\n@spec:a.b @bazel # why\nCaracterística: A\n\n  @wip\n  Escenario: B\n");
    let each = "Feature: A\n\n  @unit @cli @review\n  # why\n  @unit\n  Scenario: B\n\n  @cli\n  Scenario: C\n";
    assert_eq!(feature_text(each, &ways, Tags::AsWritten), "Feature: A\n\n  @bazel @agent\n  # why\n  Scenario: B\n\n  @bazel\n  Scenario: C\n");
}

// spec: ledger/a-ledger-of-an-earlier-version-carries-over
#[test]
fn what_a_version_before_components_recorded_is_kept_too() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("before.json")).unwrap();
    let mut carried = 0;
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let files: BTreeMap<String, String> = serde_json::from_value(case["project"].clone()).unwrap();
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        let project = Project::new(name, &files);
        for old in case["format1"].as_array().unwrap() {
            let passed = JudgedEntry { format: ledger::FORMAT, entries: vec![Judgement { fingerprint: old["fingerprint"].as_str().unwrap().into(), verdict: "met".into(), evidence: vec![], inputs: vec![], model: None }] };
            ledger::write_entry(&ledger::address(&project.0, old["ledger"].as_str().unwrap()), &passed).unwrap();
            carried += 1;
        }
        ledger::store::open(&project.0).unwrap().save().unwrap();
        let done = project.migrate();
        assert_eq!(done.kept, Some(done.passed), "{name}");
        if !case["format1"].as_array().unwrap().is_empty() {
            let left: Vec<String> = project.left().into_iter().filter(|l| l.starts_with("test ") && !l.contains("tests-give-the-time") || l.starts_with("composition ")).collect();
            assert!(left.is_empty(), "{name}: {left:?}");
        }
    }
    assert!(carried > 0, "no case has a ledger of an earlier version");
}
