use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::verify::tests::{repo, stage};
use crate::ledger::{self, JudgedEntry};
use crate::tree::{Git, Tree};
use crate::verify::{Item, JudgeArgs};
use crate::{Source, Workspace, baseline, format, ledger_at, lint, merge_ledger, open_at, read, validate_at};

const BILLING: &str = "# Refunds, in plain words: «reembolso» is a refund.\ncomponent billing {\n  owns \"src/\"\n}\n\nmethod unit;\nmethod manual;\n\nrunner unit \"tools/marker.sh\";\n\nrule \"Reembolso rápido\" {\n  when: \"un comprador pide el reembolso\"\n  then: \"se paga en 48 horas — sin excepciones\"\n  verify: [unit]\n}\n";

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
        let _ = baseline(&source, &specs, "HEAD", &root).unwrap();
    }
    assert!(!root.join("ran").exists(), "a runner ran while reading");
    assert_eq!(tree(&root), before, "reading wrote a file");
    let status = std::process::Command::new("git").arg("-C").arg(&root).args(["status", "--porcelain"]).output().unwrap();
    assert!(status.stdout.is_empty(), "{}", String::from_utf8_lossy(&status.stdout));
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
    let files = crate::coverage::git_files(&root).unwrap();
    let checked = ws.check(Some(&files), &lint::Limits { owned_files: 0 });
    assert!(checked.iter().any(|d| d.code == "W112") && checked.iter().any(|d| d.code == "W104"), "{checked:?}");

    let items = ws.validate(&root, crate::Validation::List).unwrap().items;
    assert!(items.iter().any(|i| i.subject.starts_with("billing/reembolso-rapido")), "{:?}", items.iter().map(|i| &i.subject).collect::<Vec<_>>());
    assert!(!ws.status(&root).unwrap().is_empty());
    let graph = ws.graph(&root, None).unwrap();
    assert_eq!(graph["schema"], json!("probata.graph/0"));
    assert!(!ws.views(&root, None, None)["views"].as_array().unwrap().is_empty());

    let base = baseline(&Source::Commit("HEAD"), &specs, "HEAD", &root).unwrap();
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

// spec: library/programs-can-use-probata-as-a-library/leaves-the-json-of-the-program-alone [unit]
#[test]
fn objects_of_a_program_keep_their_key_order() {
    let mut object = json!({"b": 1, "a": 2, "c": 3});
    object.as_object_mut().unwrap().remove("b");
    assert_eq!(object.to_string(), r#"{"a":2,"c":3}"#);
}

const SHOP: &str = "component shop {\n  owns \"src/\"\n}\n\nmethod unit uses tool/test;\nmethod look judged capture;\nmethod manual;\n\nrule \"Checkout\" {\n  rule \"Charge once\" {\n    when: \"the buyer pays\"\n    then: \"the card is charged once\"\n    verify: [unit]\n  }\n\n  rule \"Show the badge\" {\n    when: \"the order ships\"\n    then: \"the badge says shipped\"\n    verify: [look, manual]\n    criteria: [\"The badge reads shipped\"]\n    evidence: [\"shots/*.png\"]\n    assets: [\"design/*.svg\"]\n  }\n}\n\nmachine Order {\n  verify: [unit];\n  states placed*, shipped!;\n  ship: placed -> shipped;\n}\n";

const PACKAGE: &str = r#"{"name":"tool","version":"1","protocol":"probata.methods/1","capabilities":{"test":{"resolve":"run","run":"run","evidence":"run"}}}"#;

fn commit(root: &Path, message: &str) {
    stage(root, &["add", "-A"]);
    stage(root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", message]);
}

/// A committed project with marked tests (one reached through a link), evidence (one a link), an
/// implementation, a runner package, and a result of each kind in its ledger.
fn shop(name: &str, under: &str) -> (PathBuf, PathBuf) {
    shop_in(name, under, |_| {})
}

/// `shop` in a repository `prepare` configures before anything is recorded.
fn shop_in(name: &str, under: &str, prepare: impl Fn(&Path)) -> (PathBuf, PathBuf) {
    let marked = concat!("// ", "spec: shop/checkout/charge-once [unit]\n#[test]\nfn charges_once() {}\n");
    let ship = concat!("// ", "spec: shop/Order/ship [unit]\n#[test]\nfn ships() {}\n");
    let implemented = concat!("// ", "implements: shop/checkout/charge-once\nfn charge() {}\n");
    let files: Vec<(String, &str)> = [
        ("specs/shop.probata", SHOP),
        ("extensions/tool/extension.json", PACKAGE),
        ("extensions/tool/run", "#!/bin/sh\n"),
        ("shared/charge_test.rs", marked),
        ("tests/ship_test.rs", ship),
        ("src/charge.rs", implemented),
        ("media/badge.png", "shot"),
        ("design/badge.svg", "<svg/>"),
    ].into_iter().map(|(p, t)| (format!("{under}{p}"), t)).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let repository = repo(name, &files);
    let root = if under.is_empty() { repository.clone() } else { repository.join(under.trim_end_matches('/')) };
    std::fs::create_dir_all(root.join("shots")).unwrap();
    std::os::unix::fs::symlink("../media/badge.png", root.join("shots/badge.png")).unwrap();
    std::os::unix::fs::symlink("../shared/charge_test.rs", root.join("tests/charge_test.rs")).unwrap();
    stage(&repository, &["add", "-A"]);
    prepare(&repository);

    let ws = crate::load(&[root.join("specs")], &root);
    assert!(ws.errors().next().is_none(), "{:?}", ws.diags);
    let record = |subject: &str, kind: &str, method: Option<&str>, path: &str, verdict: &str| {
        let fingerprint = ws.fingerprint(&root, subject, kind, method).unwrap();
        let inputs = method.map(|_| json!([{ "role": "kind", "id": kind, "digest": "" }])).unwrap_or(json!([]));
        let entry = json!({ "format": 1, "entries": [ { "fingerprint": fingerprint, "verdict": verdict, "inputs": inputs } ] });
        let path = root.join(".probata/ledger/shop").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, entry.to_string()).unwrap();
        stage(&repository, &["add", "-A"]);
    };
    record("shop/checkout/charge-once", "test", Some("unit"), "methods/checkout/charge-once/unit.json", "met");
    record("shop/checkout/charge-once", "adequate", None, "adequate/checkout/charge-once.json", "met");
    record("shop/checkout/show-the-badge", "judgment", Some("look"), "methods/checkout/show-the-badge/look.json", "unmet");
    record("shop/Order/ship", "test", Some("unit"), "methods/Order/ship/unit.json", "met");
    record("shop/Order/ship", "adequate", None, "adequate/Order/ship.json", "met");
    record("shop/checkout", "composition", None, "composition/checkout.json", "met");
    commit(&repository, "shop");
    (repository, root)
}

fn bare(repository: &Path) -> PathBuf {
    let to = repository.with_extension("git");
    let _ = std::fs::remove_dir_all(&to);
    // A local clone copies the object files, and fails when git repacks them meanwhile.
    stage(repository, &["clone", "-q", "--bare", "--no-local", ".", to.to_str().unwrap()]);
    to
}

/// Items with the project's folder written as `.`, to compare two places.
fn listed(items: &[Item], root: &Path) -> Vec<Value> {
    let text = serde_json::to_string(items).unwrap().replace(&root.display().to_string(), ".");
    serde_json::from_str(&text).unwrap()
}

fn folder_items(root: &Path) -> Vec<Value> {
    listed(&crate::load(&[root.join("specs")], root).validate(root, crate::Validation::List).unwrap().items, root)
}

fn states(items: &[Value]) -> Vec<String> {
    items.iter().map(|i| format!("{} {} {}", i["subject"].as_str().unwrap(), i["kind"].as_str().unwrap(), i["state"].as_str().unwrap())).collect()
}

// spec: library/programs-can-use-probata-as-a-library/validate-a-commit-without-a-working-folder [unit]
#[test]
fn a_commit_validates_as_its_folder_does_without_a_working_folder() {
    for (name, under) in [("at-commit", ""), ("at-commit-below", "apps/shop/")] {
        let (repository, root) = shop(name, under);
        let first = folder_items(&root);
        assert_eq!(states(&first), ["shop/checkout/show-the-badge judgment unmet", "shop/checkout/show-the-badge manual advice"]);

        // A second commit changes a linked test, so results go stale.
        std::fs::write(root.join("shared/charge_test.rs"), concat!("// ", "spec: shop/checkout/charge-once [unit]\n#[test]\nfn charges_twice() {}\n")).unwrap();
        commit(&repository, "change a test");
        let second = folder_items(&root);
        assert!(states(&second).contains(&"shop/checkout/charge-once test stale".to_string()), "{:?}", states(&second));

        let repository_only = bare(&repository);
        // A bare repository has no folders: the project's is named under it all the same.
        let bare_root = if under.is_empty() { repository_only.clone() } else { repository_only.join(under.trim_end_matches('/')) };
        assert!(under.is_empty() || !bare_root.exists());
        assert_eq!(listed(&validate_at(&bare_root, "HEAD").unwrap(), &bare_root), second);
        assert_eq!(listed(&validate_at(&bare_root, "HEAD~1").unwrap(), &bare_root), first);

        // Whatever the working folder holds, the commit reads the same.
        for gone in ["specs", ".probata", "shared", "extensions", "media"] {
            std::fs::remove_dir_all(root.join(gone)).unwrap();
        }
        std::fs::write(root.join("src/charge.rs"), "fn other() {}\n").unwrap();
        assert_eq!(listed(&validate_at(&root, "HEAD").unwrap(), &root), second);
        assert!(!root.join(".probata").exists(), "reading a commit wrote to the project");
        // A project folder a bare repository also has for itself.
        let (shared, hooked) = shop(&format!("{name}-hooks"), "hooks/");
        let hooks = bare(&shared);
        assert!(hooks.join("hooks").is_dir());
        assert_eq!(listed(&validate_at(&hooks.join("hooks"), "HEAD").unwrap(), &hooks.join("hooks")), folder_items(&hooked));
        let _ = (std::fs::remove_dir_all(shared), std::fs::remove_dir_all(hooks));
        assert!(validate_at(&repository_only.join("apps/typo"), "HEAD").unwrap_err().contains("holds nothing under"));
        for path in [repository, repository_only] {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

// spec: library/programs-can-use-probata-as-a-library/validate-a-commit-without-a-working-folder [unit]
#[test]
fn a_large_commit_finds_the_marks_its_folder_does() {
    let repository = crate::verify::tests::monorepo("at-monorepo");
    commit(&repository, "monorepo");
    let repository_only = bare(&repository);
    let expected = folder_items(&repository);
    assert!(expected.len() > 4, "{expected:?}");
    assert_eq!(listed(&validate_at(&repository_only, "HEAD").unwrap(), &repository_only), expected, "no cache");
    assert_eq!(listed(&validate_at(&repository_only, "HEAD").unwrap(), &repository_only), expected, "cached");
    for path in [repository, repository_only] {
        let _ = std::fs::remove_dir_all(path);
    }
}

// spec: library/programs-can-use-probata-as-a-library/validate-a-commit-without-a-working-folder [unit]
#[test]
fn a_commit_with_broken_specs_lists_nothing() {
    let root = project("at-broken");
    std::fs::write(root.join("specs/orders.probata"), "component orders {\n").unwrap();
    commit(&root, "broken");
    let error = validate_at(&root, "HEAD").unwrap_err();
    assert!(error.contains("have errors") && error.contains("orders.probata"), "{error}");
    assert!(validate_at(&root, "HEAD~1").is_ok());
    assert!(validate_at(&root, "nowhere").unwrap_err().contains("not a revision"));
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/name-each-result-by-its-fingerprint [unit]
#[test]
fn items_carry_the_fingerprint_their_result_is_recorded_at() {
    let (repository, root) = shop("fingerprints", "");
    std::fs::remove_dir_all(root.join(".probata")).unwrap();
    commit(&repository, "nothing recorded");
    let ws = crate::load(&[root.join("specs")], &root);
    let snapshot = open_at(&root, "HEAD").unwrap();
    let mut seen = vec![];
    for item in ws.validate(&root, crate::Validation::List).unwrap().items {
        let method = item.method.as_deref();
        match item.kind {
            "test" | "judgment" | "composition" => {
                let expected = ws.fingerprint(&root, &item.subject, item.kind, method).unwrap();
                assert_eq!(item.fingerprint.as_ref(), Some(&expected), "{item:?}");
                assert_eq!(snapshot.fingerprint(&item.subject, item.kind, method).unwrap(), expected, "{item:?}");
                seen.push(item.kind);
            }
            _ => assert_eq!(item.fingerprint, None, "{item:?}"),
        }
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen, ["composition", "judgment", "test"]);

    let judge = |kind: &str, method: Option<&str>, subject: &str| {
        let path = ws.judge(&root, &JudgeArgs { reference: subject.into(), kind: kind.into(), verdict: "met".into(), reasoning: "read".into(), nearest_wrong: Some("none".into()), method: method.map(Into::into), by: method.map(|_| "agent".into()) }).unwrap();
        let entry: JudgedEntry = ledger::read(&path).unwrap();
        assert_eq!(entry.entries[0].fingerprint, ws.fingerprint(&root, subject, kind, method).unwrap(), "{kind}");
    };
    judge("judgment", Some("look"), "shop/checkout/show-the-badge");
    judge("composition", None, "shop/checkout");
    assert!(ws.fingerprint(&root, "shop/checkout/charge-once", "adequate", None).unwrap_err().contains("must pass first"));
    for (subject, kind, method) in [("shop/nothing", "test", Some("unit")), ("shop/checkout/charge-once", "test", None), ("shop/checkout", "composition", Some("unit")), ("shop/checkout", "run", None)] {
        assert!(ws.fingerprint(&root, subject, kind, method).is_err(), "{subject} {kind}");
    }
    let _ = std::fs::remove_dir_all(&repository);
}

// spec: library/programs-can-use-probata-as-a-library/list-the-ledger-of-a-commit [unit]
#[test]
fn the_ledger_of_a_commit_lists_each_result() {
    let (repository, root) = shop("ledger-at", "");
    let repository_only = bare(&repository);
    let ws = crate::load(&[root.join("specs")], &root);
    let records = ledger_at(&repository_only, "HEAD").unwrap();
    let rows: Vec<String> = records.iter().map(|r| format!("{} {} {} {} {}", r.subject, r.kind, r.method.as_deref().unwrap_or("-"), r.verdict, r.path)).collect();
    assert_eq!(rows, [
        "shop/Order/ship adequate - met .probata/ledger/shop/adequate/Order/ship.json",
        "shop/checkout/charge-once adequate - met .probata/ledger/shop/adequate/checkout/charge-once.json",
        "shop/checkout composition - met .probata/ledger/shop/composition/checkout.json",
        "shop/Order/ship test unit met .probata/ledger/shop/methods/Order/ship/unit.json",
        "shop/checkout/charge-once test unit met .probata/ledger/shop/methods/checkout/charge-once/unit.json",
        "shop/checkout/show-the-badge judgment look unmet .probata/ledger/shop/methods/checkout/show-the-badge/look.json",
    ]);
    for r in &records {
        assert_eq!(r.fingerprint, ws.fingerprint(&root, &r.subject, r.kind, r.method.as_deref()).unwrap(), "{r:?}");
    }
    for path in [repository, repository_only] {
        let _ = std::fs::remove_dir_all(path);
    }
}

const HISTORY: &str = "component desk {\n  owns \"src/reply.rs\"\n}\n\nmethod review judged agent;\n\nrule \"Reply\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [review]\n  criteria: [\"c\"]\n}\n";

// spec: library/programs-can-use-probata-as-a-library/list-the-ledger-of-a-commit [unit]
#[test]
fn a_recorded_judgment_stays_one_whatever_its_method_becomes() {
    let root = repo("history", &[("specs/desk.probata", HISTORY), ("src/reply.rs", "fn reply() {}\n")]);
    let ws = crate::load(&[root.join("specs")], &root);
    let args = JudgeArgs { reference: "desk/reply".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "read".into(), nearest_wrong: None, method: Some("review".into()), by: Some("agent".into()) };
    let path = ws.judge(&root, &args).unwrap();
    stage(&root, &["add", "-A"]);
    commit(&root, "judged");
    let recorded = || open_at(&root, "HEAD").unwrap().ledger().unwrap().into_iter().map(|r| (r.kind, r.verdict, r.fingerprint)).collect::<Vec<_>>();
    let judged = recorded();
    assert_eq!((judged.len(), judged[0].0), (1, "judgment"));
    let automated = HISTORY.replace("method review judged agent;", "method review;").replace("  criteria: [\"c\"]\n", "");
    let removed = HISTORY.replace("method review judged agent;\n\n", "").replace("verify: [review]", "verify: [unit]").replace("  criteria: [\"c\"]\n", "");
    for (case, spec) in [("automated", automated.as_str()), ("removed", &removed)] {
        std::fs::write(root.join("specs/desk.probata"), spec).unwrap();
        commit(&root, case);
        assert_eq!(recorded(), judged, "{case}");
    }

    let text = std::fs::read_to_string(&path).unwrap();
    let mut entry: JudgedEntry = serde_json::from_str(&text).unwrap();
    entry.entries[0].inputs.retain(|i| i.role != "kind");
    ledger::write(&path, &entry).unwrap();
    for (case, spec) in [("judged", HISTORY), ("automated", &automated)] {
        std::fs::write(root.join("specs/desk.probata"), spec).unwrap();
        commit(&root, &format!("older entry, {case}"));
        assert_eq!(recorded()[0].0, "unknown", "{case}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/say-who-judges [unit]
#[test]
fn a_judgment_item_says_who_judges() {
    let (repository, root) = shop("judges", "");
    let by: Vec<_> = crate::load(&[root.join("specs")], &root).validate(&root, crate::Validation::List).unwrap().items.into_iter().map(|i| (i.kind, i.by)).collect();
    assert_eq!(by, [("judgment", Some("agent".to_string())), ("manual", None)]);
    let _ = std::fs::remove_dir_all(&repository);
}

// spec: library/programs-can-use-probata-as-a-library/runner-packages-come-from-the-root-named [unit]
#[test]
fn a_baseline_reads_runner_packages_from_the_root_named() {
    let (repository, root) = shop("baseline-root", "");
    let base = baseline(&Source::Commit("HEAD"), &[root.join("specs")], "HEAD", &root).unwrap();
    assert!(base.model.packages.contains_key("unit"), "{:?}", base.model.packages);
    let _ = std::fs::remove_dir_all(&repository);
}

const JUDGMENTS: &str = "component desk;\n\nmethod review judged agent;\nmethod look judged capture;\n\nrule \"No code\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [review]\n  criteria: [\"c\"]\n}\n\nrule \"No shot\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [look]\n  criteria: [\"c\"]\n  evidence: [\"shots/*.png\"]\n}\n\nrule \"Ready\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [look]\n  criteria: [\"c\"]\n  evidence: [\"media/*.png\"]\n}\n";

// spec: library/programs-can-use-probata-as-a-library/name-each-result-by-its-fingerprint [unit]
#[test]
fn a_judgment_with_nothing_to_judge_has_no_fingerprint_anywhere() {
    let root = repo("nothing-to-judge", &[("specs/desk.probata", JUDGMENTS), ("media/ready.png", "shot")]);
    commit(&root, "desk");
    let ws = crate::load(&[root.join("specs")], &root);
    let snapshot = open_at(&root, "HEAD").unwrap();
    let cases = [
        ("desk/no-code", "review", Some("no code to read")),
        ("desk/no-shot", "look", Some("evidence `shots/*.png` matches no file")),
        ("desk/ready", "look", None),
    ];
    for (place, items) in [("folder", ws.validate(&root, crate::Validation::List).unwrap().items), ("commit", snapshot.validate().unwrap())] {
        assert_eq!(items.len(), cases.len(), "{place}: {items:?}");
        for (subject, method, why) in cases {
            let item = items.iter().find(|i| i.subject == subject).unwrap();
            let asked = match place {
                "folder" => ws.fingerprint(&root, subject, "judgment", Some(method)),
                _ => snapshot.fingerprint(subject, "judgment", Some(method)),
            };
            assert_eq!((item.state, item.by.as_deref()), ("missing", Some("agent")), "{place} {subject}");
            match why {
                Some(why) => {
                    assert_eq!(item.fingerprint, None, "{place} {subject}");
                    let error = asked.unwrap_err();
                    assert!(error.contains(why), "{place} {subject}: {error}");
                    let args = JudgeArgs { reference: subject.into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "read".into(), nearest_wrong: None, method: Some(method.into()), by: Some("agent".into()) };
                    assert_eq!(ws.judge(&root, &args).unwrap_err(), error, "judge and fingerprint agree");
                }
                None => assert_eq!(item.fingerprint.as_ref(), Some(&asked.unwrap()), "{place} {subject}"),
            }
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Stands for Git LFS without a network: git stores a pointer, the working file has the content.
fn pointer_filter(repository: &Path) {
    let store = "s=\"$(git rev-parse --absolute-git-dir)/store\"; mkdir -p \"$s\";";
    stage(repository, &["config", "filter.pointer.clean", &format!("{store} cat > \"$s/in.$$\"; h=$(git hash-object --no-filters \"$s/in.$$\"); mv \"$s/in.$$\" \"$s/$h\"; echo \"pointer $h\"")]);
    stage(repository, &["config", "filter.pointer.smudge", &format!("{store} read -r _ h; cat \"$s/$h\"")]);
    stage(repository, &["config", "filter.pointer.required", "true"]);
}

/// Stores every file as the attributes say, and checks it out again as they say.
fn convert(repository: &Path, attributes: &str) {
    std::fs::write(repository.join(".gitattributes"), attributes).unwrap();
    stage(repository, &["add", "-A"]);
    stage(repository, &["add", "--renormalize", "."]);
    for file in crate::coverage::git_files(repository).unwrap() {
        std::fs::remove_file(repository.join(file)).unwrap();
    }
    stage(repository, &["checkout-index", "-f", "-a"]);
}

/// The index and every object of a repository, to show that reading wrote neither.
fn stored_by_git(repository: &Path) -> (Vec<u8>, BTreeMap<PathBuf, Vec<u8>>) {
    (std::fs::read(repository.join(".git/index")).unwrap(), tree(&repository.join(".git/objects")))
}

fn append(file: &Path, text: &str) {
    let mut bytes = std::fs::read(file).unwrap();
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(file, bytes).unwrap();
}

/// The folder and the commit list the same items with the same fingerprints.
fn assert_folder_is_commit(repository: &Path, root: &Path, case: &str) -> Vec<Value> {
    let before = stored_by_git(repository);
    let folder = folder_items(root);
    assert!(stored_by_git(repository) == before, "{case}: reading the folder wrote to the repository");
    stage(repository, &["add", "-A"]);
    stage(repository, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "--allow-empty", "-m", case]);
    assert_eq!(folder, listed(&validate_at(root, "HEAD").unwrap(), root), "{case}");
    folder
}

// spec: library/programs-can-use-probata-as-a-library/read-a-folder-as-git-stores-it [unit]
#[test]
fn a_file_deleted_without_staging_is_no_runner_input_as_in_its_commit() {
    // Owned by the component, and shared with every check of a package.
    for (name, gone) in [("deleted-owned", "src/old.rs"), ("deleted-shared", "notes.txt")] {
        let (repository, root) = shop(name, "");
        std::fs::write(root.join(gone), "old\n").unwrap();
        commit(&repository, "add a file");
        std::fs::remove_file(root.join(gone)).unwrap();
        assert_folder_is_commit(&repository, &root, name);
        let _ = std::fs::remove_dir_all(repository);
    }
    let suite = DESK.replace("runner unit \"tools/run.sh\";", "runner unit \"tools/run.sh\" {\n  suite: [\"all\"]\n}");
    let root = desk("deleted-suite", &[("docs/pay.json", "{}\n"), ("notes.txt", "n\n")]);
    std::fs::write(root.join("specs/desk.probata"), suite).unwrap();
    commit(&root, "suite");
    std::fs::remove_file(root.join("notes.txt")).unwrap();
    assert_folder_is_commit(&root, &root, "suite");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/read-a-folder-as-git-stores-it [unit]
#[test]
fn a_spec_that_is_not_utf8_is_unreadable_from_a_folder_and_a_commit() {
    let root = desk("not-utf8", &[]);
    std::fs::write(root.join("specs/latin.probata"), b"component caf\xe9;\n").unwrap();
    commit(&root, "latin-1");
    let specs = [root.join("specs")];
    for source in [Source::Folder, Source::Commit("HEAD")] {
        let ws = read(&source, &specs, &root).unwrap();
        let found: Vec<_> = ws.errors().map(|d| (d.code, d.file.ends_with("latin.probata"))).collect();
        assert_eq!(found, [("P000", true)]);
    }
    assert!(crate::changes::sources_at("HEAD", &specs).unwrap_err().contains("latin.probata: cannot read"));
    assert_eq!(baseline(&Source::Commit("HEAD"), &specs, "HEAD", &root).unwrap().errors, 1);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/line-endings-and-filters-change-no-fingerprint [unit]
#[test]
fn a_folder_has_the_fingerprints_of_its_commit_whatever_git_converts() {
    type Setup = fn(&Path);
    let crlf: Setup = |repository| convert(repository, "* text=auto eol=crlf\n");
    let lfs: Setup = |repository| {
        pointer_filter(repository);
        convert(repository, "*.png filter=pointer\n*.svg filter=pointer\n");
    };
    // Committed with CRLF before any attribute: `git add` keeps it, converting it would not.
    let kept: Setup = |repository| {
        let test = repository.join("shared/charge_test.rs");
        std::fs::write(&test, std::fs::read_to_string(&test).unwrap().replace('\n', "\r\n")).unwrap();
        commit(repository, "crlf");
        std::fs::write(repository.join(".gitattributes"), "* text=auto eol=crlf\n").unwrap();
        stage(repository, &["add", ".gitattributes"]);
    };
    // A filter on the specs themselves: what they mean is what git stores.
    let specs: Setup = |repository| {
        stage(repository, &["config", "filter.words.clean", "sed 's/the buyer pays/the buyer has paid/'"]);
        stage(repository, &["config", "filter.words.smudge", "sed 's/the buyer has paid/the buyer pays/'"]);
        convert(repository, "*.probata filter=words\n");
    };
    for (case, setup, converted) in [("specs", specs, "specs/shop.probata"), ("crlf", crlf, "shared/charge_test.rs"), ("lfs", lfs, "media/badge.png"), ("kept-crlf", kept, "shared/charge_test.rs")] {
        let (repository, root) = shop_in(&format!("converted-{case}"), "", setup);
        let blob = std::process::Command::new("git").arg("-C").arg(&repository).args(["cat-file", "blob", &format!("HEAD:{converted}")]).output().unwrap().stdout;
        let on_disk = std::fs::read(root.join(converted)).unwrap();
        match case {
            "crlf" => assert!(on_disk.windows(2).any(|w| w == b"\r\n") && !blob.contains(&b'\r'), "{case}"),
            "lfs" => assert!(on_disk == b"shot" && blob.starts_with(b"pointer "), "{case}: {blob:?}"),
            "specs" => assert!(String::from_utf8_lossy(&blob).contains("has paid") && !String::from_utf8_lossy(&on_disk).contains("has paid"), "{case}"),
            _ => assert!(blob.contains(&b'\r'), "{case}"),
        }
        // What was recorded from the folder is valid in the commit.
        let items = assert_folder_is_commit(&repository, &root, case);
        assert_eq!(states(&items), ["shop/checkout/show-the-badge judgment unmet", "shop/checkout/show-the-badge manual advice"], "{case}");
        let snapshot = open_at(&root, "HEAD").unwrap();
        for r in snapshot.ledger().unwrap() {
            assert_eq!(snapshot.fingerprint(&r.subject, r.kind, r.method.as_deref()).unwrap(), r.fingerprint, "{case}: {r:?}");
        }

        // Uncommitted work reads as the commit it will make.
        append(&root.join("shared/charge_test.rs"), "// more\r\n");
        std::fs::write(root.join("media/badge.png"), "another shot").unwrap();
        std::fs::write(root.join("specs/extra.probata"), "component extra;\r\n\r\nrule \"Look\" {\r\n  when: \"w\"\r\n  then: \"t\"\r\n  verify: [manual]\r\n}\r\n").unwrap();
        stage(&repository, &["add", "-N", "specs/extra.probata"]);
        let items = assert_folder_is_commit(&repository, &root, case);
        assert!(states(&items).contains(&"shop/checkout/charge-once test stale".to_string()), "{case}: {:?}", states(&items));
        // A file git does not track is not there: no commit would hold it.
        std::fs::write(root.join("contract.txt"), "one\n").unwrap();
        assert!(Tree::Git(Git::working(&root).unwrap()).read("contract.txt").unwrap().is_none(), "{case}");
        let _ = std::fs::remove_dir_all(&repository);
    }
}

// spec: library/programs-can-use-probata-as-a-library/specs-with-errors-list-and-record-nothing [unit]
#[test]
fn specs_with_errors_list_and_record_nothing_from_a_folder_or_a_commit() {
    let (repository, root) = shop("errors", "");
    std::fs::write(root.join("specs/broken.probata"), "component broken {\n").unwrap();
    commit(&repository, "broken");
    let ws = crate::load(&[root.join("specs")], &root);
    assert!(ws.errors().next().is_some());
    let before = tree(&root);
    let args = JudgeArgs { reference: "shop/checkout".into(), kind: "composition".into(), verdict: "met".into(), reasoning: "read".into(), nearest_wrong: Some("none".into()), method: None, by: None };
    let report = root.join("report.json");
    let snapshot = open_at(&root, "HEAD").unwrap();
    for (operation, result) in [
        ("validate", ws.validate(&root, crate::Validation::List).map(drop)),
        ("status", ws.status(&root).map(drop)),
        ("fingerprint", ws.fingerprint(&root, "shop/checkout", "composition", None).map(drop)),
        ("judge", ws.judge(&root, &args).map(drop)),
        ("validate running checks", ws.validate(&root, crate::Validation::Run { all: true, report: None }).map(drop)),
        ("import", ws.validate(&root, crate::Validation::Import(&report)).map(drop)),
        ("graph", ws.graph(&root, None).map(drop)),
        ("context", ws.context(&root, &crate::context::Scope::Component("shop".into())).map(drop)),
        ("validate at commit", snapshot.validate().map(drop)),
        ("fingerprint at commit", snapshot.fingerprint("shop/checkout", "composition", None).map(drop)),
    ] {
        let error = result.expect_err(operation);
        assert!(error.contains("the specs have errors") && error.contains("broken.probata"), "{operation}: {error}");
    }
    assert_eq!(tree(&root), before, "something was recorded");
    let _ = std::fs::remove_dir_all(&repository);
}

const DESK: &str = "component desk {\n  owns \"src/\"\n}\n\nboundary api {\n  title: \"Api\"\n  consumers: [\"any client\"]\n  operations: [pay]\n  contract: \"docs/pay.json\"\n  compatibility: \"Fields are only added\"\n}\n\nmethod unit;\nmethod review judged agent;\n\nrunner unit \"tools/run.sh\";\n\nrule \"Pay\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [unit]\n  crosses: [\"api/pay\"]\n}\n\nrule \"Reply\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [review]\n  criteria: [\"c\"]\n}\n";

fn desk(name: &str, more: &[(&str, &str)]) -> PathBuf {
    let marked = concat!("// ", "spec: desk/pay [unit]\n#[test]\nfn pays() {}\n");
    let mut files = vec![("specs/desk.probata", DESK), ("tools/run.sh", "#!/bin/sh\n"), ("tests/pay_test.rs", marked), ("src/pay.rs", "fn pay() {}\n")];
    files.extend_from_slice(more);
    let root = repo(name, &files);
    commit(&root, "desk");
    root
}

fn judge_reply(root: &Path) -> Result<(), String> {
    let args = JudgeArgs { reference: "desk/reply".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "read".into(), nearest_wrong: None, method: Some("review".into()), by: Some("agent".into()) };
    crate::load(&[root.join("specs")], root).judge(root, &args).map(drop)
}

/// The fingerprint of the test of `desk/pay`, from the folder and from its commit, `git status`
/// clean.
fn paid(root: &Path) -> (String, String) {
    stage(root, &["add", "-A"]);
    stage(root, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "--allow-empty", "-m", "as it is"]);
    let folder = crate::load(&[root.join("specs")], root).fingerprint(root, "desk/pay", "test", Some("unit")).unwrap();
    (folder, open_at(root, "HEAD").unwrap().fingerprint("desk/pay", "test", Some("unit")).unwrap())
}

// spec: library/programs-can-use-probata-as-a-library/read-a-folder-as-git-stores-it [unit]
#[test]
fn a_folder_never_reads_what_git_ignores() {
    let root = desk("ignored", &[(".gitignore", "docs/\nspecs/local.probata\n")]);
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/pay.json"), "{}\n").unwrap();
    std::fs::write(root.join("specs/local.probata"), "component local {\n").unwrap();
    let (folder, committed) = paid(&root);
    assert_eq!(folder, committed, "an ignored contract or spec counts in neither");
    let _ = std::fs::remove_dir_all(&root);

    let linked = HISTORY.replace("src/reply.rs", "src/");
    let root = repo("ignored-link", &[("specs/desk.probata", &linked), ("src/.keep", ""), (".gitignore", "vendor/\n")]);
    std::fs::create_dir_all(root.join("vendor")).unwrap();
    std::fs::write(root.join("vendor/gen.rs"), "fn generated() {}\n").unwrap();
    std::fs::remove_file(root.join("src/.keep")).unwrap();
    std::os::unix::fs::symlink("../vendor/gen.rs", root.join("src/gen.rs")).unwrap();
    stage(&root, &["add", "-A"]);
    assert_eq!(judge_reply(&root).unwrap_err(), "code `src/gen.rs` is missing or unreadable: add it before judging");
    commit(&root, "linked");
    let items = assert_folder_is_commit(&root, &root, "link to an ignored file");
    assert_eq!(states(&items), ["desk/reply judgment missing"]);

    // An ignored result is in no commit, so the folder does not have it either.
    std::fs::remove_file(root.join("src/gen.rs")).unwrap();
    std::fs::write(root.join("src/reply.rs"), "fn reply() {}\n").unwrap();
    std::fs::write(root.join(".gitignore"), ".probata/ledger/\n").unwrap();
    stage(&root, &["add", "-A"]);
    judge_reply(&root).unwrap();
    let items = assert_folder_is_commit(&root, &root, "ignored result");
    assert_eq!(states(&items), ["desk/reply judgment missing"]);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/read-a-folder-as-git-stores-it [unit]
#[test]
fn a_spec_git_does_not_track_refuses_verification_and_an_untracked_package_is_not_installed() {
    let root = desk("untracked", &[]);
    std::fs::write(root.join("specs/new.probata"), "component new;\n").unwrap();
    let ws = crate::load(&[root.join("specs")], &root);
    assert!(ws.errors().next().is_none(), "check still reads it: {:?}", ws.diags);
    let error = ws.validate(&root, crate::Validation::List).map(drop).unwrap_err();
    assert!(error.contains("git does not track") && error.contains("new.probata"), "{error}");
    assert!(judge_reply(&root).unwrap_err().contains("git does not track"));
    std::fs::remove_file(root.join("specs/new.probata")).unwrap();

    std::fs::create_dir_all(root.join("extensions/tool")).unwrap();
    std::fs::write(root.join("extensions/tool/extension.json"), PACKAGE).unwrap();
    std::fs::write(root.join("extensions/tool/run"), "#!/bin/sh\n").unwrap();
    std::fs::write(root.join("specs/desk.probata"), DESK.replace("method unit;", "method unit uses tool/test;").replace("runner unit \"tools/run.sh\";\n", "")).unwrap();
    stage(&root, &["add", "specs"]);
    assert!(crate::load(&[root.join("specs")], &root).model.packages.is_empty());
    stage(&root, &["add", "extensions"]);
    assert!(crate::load(&[root.join("specs")], &root).model.packages.contains_key("unit"));
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/say-why-a-package-does-not-count [unit]
#[test]
fn a_check_says_that_its_runner_package_is_not_added() {
    let root = desk("unadded-package", &[]);
    let spec = DESK.replace("method unit;", "method unit uses tool/test;").replace("runner unit \"tools/run.sh\";\n", "");
    std::fs::write(root.join("specs/desk.probata"), &spec).unwrap();
    commit(&root, "bound");
    std::fs::create_dir_all(root.join("extensions/tool")).unwrap();
    std::fs::write(root.join("extensions/tool/extension.json"), PACKAGE).unwrap();
    std::fs::write(root.join("extensions/tool/run"), "#!/bin/sh\n").unwrap();
    let why = "runner package extensions/tool/extension.json is not added to git: git add it";
    let load = || crate::load(&[root.join("specs")], &root);
    let unrun = |items: Vec<Item>| items.into_iter().find(|i| i.kind == "unrun").unwrap().read;
    let folder = unrun(load().validate(&root, crate::Validation::List).unwrap().items);
    assert_eq!(folder.last().unwrap(), &format!("[unit] {why}"));
    let committed = unrun(validate_at(&root, "HEAD").unwrap());
    assert!(!committed.iter().any(|line| line.contains("not added")), "{committed:?}");

    std::fs::write(root.join("specs/desk.probata"), spec.replace("method review", "runner unit \"extensions/tool/run\";\nmethod review")).unwrap();
    let errors: Vec<_> = load().errors().map(|d| d.message.clone()).collect();
    assert_eq!(errors, [why]);
    stage(&root, &["add", "specs", "extensions/tool/extension.json"]);
    let errors: Vec<_> = load().errors().map(|d| d.message.clone()).collect();
    assert_eq!(errors, ["runner package extensions/tool/run is not added to git: git add it"]);
    stage(&root, &["add", "extensions"]);
    assert_eq!(load().errors().count(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/read-a-folder-as-git-stores-it [unit]
#[test]
fn a_submodule_counts_as_the_commit_it_points_at() {
    let root = desk("submodule", &[]);
    let inside = root.join("src/vendored");
    std::fs::create_dir_all(&inside).unwrap();
    stage(&inside, &["init", "-q"]);
    std::fs::write(inside.join("lib.rs"), "one\n").unwrap();
    commit(&inside, "one");
    let (folder, first) = paid(&root);
    assert_eq!(folder, first);
    judge_reply(&root).unwrap();
    let items = assert_folder_is_commit(&root, &root, "judged over a submodule");
    assert!(!states(&items).iter().any(|s| s.starts_with("desk/reply")), "{:?}", states(&items));

    std::fs::write(inside.join("lib.rs"), "two\n").unwrap();
    commit(&inside, "two");
    let items = assert_folder_is_commit(&root, &root, "moved submodule");
    assert!(states(&items).contains(&"desk/reply judgment stale".to_string()), "{:?}", states(&items));
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/nothing-to-verify-is-refused [unit]
#[test]
fn a_project_without_specs_lists_nothing_as_verified() {
    let root = repo("no-specs", &[("specs/README.md", "# Specs\n")]);
    commit(&root, "empty");
    let folder = crate::load(&[root.join("specs")], &root).validate(&root, crate::Validation::List).map(drop);
    for result in [folder, validate_at(&root, "HEAD").map(drop)] {
        assert_eq!(result.unwrap_err(), "no .probata files found");
    }
    let _ = std::fs::remove_dir_all(&root);
}

// spec: library/programs-can-use-probata-as-a-library/read-a-folder-as-git-stores-it [unit]
#[test]
fn a_linked_spec_reads_the_same_from_a_commit() {
    let root = repo("linked-spec", &[("shared/billing.probata", "component billing;\n\nmethod manual;\n\nrule \"Pay\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [manual]\n}\n")]);
    std::fs::create_dir_all(root.join("specs")).unwrap();
    std::os::unix::fs::symlink("../shared/billing.probata", root.join("specs/billing.probata")).unwrap();
    commit(&root, "linked");
    let paths = [root.join("specs")];
    let committed = read(&Source::Commit("HEAD"), &paths, &root).unwrap();
    assert!(committed.errors().next().is_none(), "{:?}", committed.diags);
    assert_eq!(serde_json::to_value(&committed.model).unwrap(), serde_json::to_value(&crate::load(&paths, &root).model).unwrap());
    assert_eq!(baseline(&Source::Commit("HEAD"), &paths, "HEAD", &root).unwrap().errors, 0);
    let _ = std::fs::remove_dir_all(&root);
}
