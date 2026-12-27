// implements: verification
//! What a judgment rests on, end to end: its rule, its code, its evidence, its instructions and the
//! documents that cite it.

use std::path::{Path, PathBuf};

use crate::ledger::{self, Judgement};
use crate::verify::tests::{repo, stage};
use crate::verify::*;

const JUDGED: &str = "Feature: X\n\n  @capture @agent\n  Scenario: Badge\n    Criteria: The badge reads shipped\n    Evidence: shots/*.png\n    When an order ships\n    Then the badge says shipped\n";

fn judgment_fingerprints(root: &Path) -> Vec<String> {
    let ws = crate::load(&[root.join("specs")], root);
    let cx = context(&ws.model, root).unwrap();
    let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
    e.judgments.iter().map(|j| j.fingerprint.clone()).collect()
}

// spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment
#[test]
fn a_judgment_rests_on_its_meaning_criteria_judge_and_evidence() {
    let root = repo("judgment", &[("specs/probata.toml", ""), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n")), ("notes.txt", "n")]);
    let [look, read] = <[String; 2]>::try_from(judgment_fingerprints(&root)).unwrap();
    std::fs::write(root.join("notes.txt"), "changed").unwrap();
    assert_eq!(judgment_fingerprints(&root), [look.clone(), read.clone()]);
    std::fs::write(root.join("src/x.rs"), concat!("// ", "implements: x/badge\nfn x() { 1; }\n")).unwrap();
    let edited = judgment_fingerprints(&root);
    assert_eq!(edited[0], look, "a capture judge does not read the code");
    assert_ne!(edited[1], read, "an agent judge reads the code that implements the rule");
    let read = edited[1].clone();
    std::fs::write(root.join("shots/a.png"), "second").unwrap();
    let after = judgment_fingerprints(&root);
    assert_ne!(after[0], look);
    assert_eq!(after[1], read);
    std::fs::write(root.join("specs/x.feature"), JUDGED.replace("reads shipped", "reads sent")).unwrap();
    assert_ne!(judgment_fingerprints(&root)[0], after[0], "reads sent");
    std::fs::write(root.join("specs/x.feature"), JUDGED).unwrap();
    std::fs::write(root.join("specs/probata.toml"), "[judge.capture]\nby = \"person\"\n").unwrap();
    assert_ne!(judgment_fingerprints(&root)[0], after[0], "by person");
    std::fs::write(root.join("specs/probata.toml"), "").unwrap();
    let ws = crate::load(&[root.join("specs")], &root);
    let cx = context(&ws.model, &root).unwrap();
    let args = |method: &str, by: &str| JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some(method.into()), by: Some(by.into()), on: None, model: None };
    assert!(judge(&cx, &args("capture", "person")).unwrap_err().contains("judged by agent"));
    let path = judge(&cx, &args("capture", "agent")).unwrap().address.unwrap();
    let entry = ledger::read_judged(&path).unwrap();
    assert_eq!(entry.entries[0].evidence.len(), 1);
    assert!(entry.entries[0].evidence[0].starts_with("shots/a.png "));
    judge(&cx, &args("agent", "agent")).unwrap();
    let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
    assert!(e.items.is_empty() && e.review.is_none(), "{:?}", e.items);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment
#[test]
fn a_judgment_is_recorded_at_the_fingerprint_of_the_files_as_they_are_when_it_is_recorded() {
    let root = repo("judge-now", &[("specs/probata.toml", ""), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
    let args = JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("capture".into()), by: Some("agent".into()), on: None, model: None };
    let judged = |root: &Path| {
        let ws = crate::load(&[root.join("specs")], root);
        judge(&context(&ws.model, root).unwrap(), &args).unwrap().address.unwrap()
    };
    let path = judged(&root);
    let first = judgment_fingerprints(&root)[0].clone();
    std::fs::write(root.join("shots/a.png"), "second").unwrap();
    let second = judgment_fingerprints(&root)[0].clone();
    assert_ne!(first, second);
    assert_eq!(judged(&root), path);
    let entry = ledger::read_judged(&path).unwrap();
    let fingerprints: Vec<_> = entry.entries.iter().map(|e| e.fingerprint.as_str()).collect();
    assert_eq!(fingerprints, [second.as_str(), first.as_str()]);
    assert!(entry.entries.iter().all(|e| e.inputs.is_empty()), "what a judgment rests on stays in this clone");
    assert!(!ledger::rested_on(&ledger::store::open(&root).unwrap(), &path, &entry).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

const CODE_JUDGED: &str = "Feature: X\n\n  @agent\n  Scenario: Safe\n    Criteria: Nothing is allowed\n    When a request arrives\n    Then it is refused\n";

// spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-rests-on-the-code-it-reads
#[test]
fn a_code_judgment_rests_on_the_code_it_reads() {
    let linked = concat!("// ", "implements: x/safe\nfn allowed() -> bool { false }\n");
    let root = repo("code-judgment", &[
        ("specs/probata.toml", ""),
        ("specs/x.feature", CODE_JUDGED),
        ("src/safe.rs", linked),
        ("src/other.rs", "fn other() {}\n"),
        ("lib/z.rs", "fn z() {}\n"),
    ]);
    let judgment = || {
        let ws = crate::load(&[root.join("specs")], &root);
        let cx = context(&ws.model, &root).unwrap();
        let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/safe").unwrap()).unwrap();
        let j = e.judgments.into_iter().next().unwrap();
        (j.fingerprint, j.read)
    };
    let (before, read) = judgment();
    assert!(read.iter().any(|l| l == "[agent] code src/safe.rs"), "{read:?}");
    assert!(!read.iter().any(|l| l == "[agent] code src/other.rs"), "{read:?}");
    std::fs::write(root.join("lib/z.rs"), "fn z() { 1; }\n").unwrap();
    std::fs::write(root.join("src/other.rs"), "fn other() { 1; }\n").unwrap();
    assert_eq!(judgment().0, before, "a file that implements nothing");
    std::fs::write(root.join("src/safe.rs"), linked.replace("false", "true")).unwrap();
    let implementation = judgment().0;
    assert_ne!(implementation, before, "the file that implements the rule");
    std::fs::write(root.join("src/other.rs"), concat!("// ", "implements: x\nfn other() { 2; }\n")).unwrap();
    let component = judgment().0;
    assert_ne!(component, implementation, "a file that implements the component");
    std::fs::write(root.join("src/other.rs"), concat!("// ", "implements: x\nfn other() { 3; }\n")).unwrap();
    assert_ne!(judgment().0, component);
    let _ = std::fs::remove_dir_all(&root);
}

const NO_CODE: &str = "Feature: Sample\n\n  @agent\n  Scenario: Check\n    Criteria: the check is implemented\n    When starting\n    Then Inspect the code\n";

/// What validate lists for `sample/check`, and what judging it `met` answers.
fn review_of_check(root: &Path) -> (Vec<(&'static str, Vec<String>)>, Result<PathBuf, String>) {
    let ws = crate::load(&[root.join("specs")], root);
    let cx = context(&ws.model, root).unwrap();
    cx.memoize_hashes();
    let listed = validate(&cx).unwrap().into_iter().filter(|i| i.subject == "sample/check")
        .map(|i| (i.state, i.read.into_iter().filter(|l| l.starts_with("[agent] ")).collect())).collect();
    let args = JudgeArgs { reference: "sample/check".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "checked".into(), nearest_wrong: None, method: Some("agent".into()), by: Some("agent".into()), on: None, model: None };
    (listed, judge(&context(&ws.model, root).unwrap(), &args).map(|j| j.address.unwrap()))
}

// spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-needs-code-to-read
#[test]
fn a_code_judgment_is_refused_once_the_file_it_reads_is_gone_from_disk() {
    let root = repo("code-gone", &[("specs/probata.toml", ""), ("specs/sample.feature", NO_CODE), ("src/file.rs", concat!("// ", "implements: sample/check\nfn check() {}\n"))]);
    let moved = root.with_extension("file.rs");
    std::fs::rename(root.join("src/file.rs"), &moved).unwrap();
    let why = "no code to read: no file says `implements:` this rule, its parent or its component";
    let (_, judged) = review_of_check(&root);
    assert_eq!(judged.unwrap_err(), format!("{why}: add it before judging"));
    assert!(ledger::read_text(&ledger::address(&root, "sample/methods/check/agent.json")).unwrap().is_none(), "nothing is recorded");
    std::fs::rename(&moved, root.join("src/file.rs")).unwrap();
    review_of_check(&root).1.unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-needs-code-to-read
#[test]
fn a_code_judgment_is_refused_without_code_to_read() {
    let root = repo("no-code", &[("specs/probata.toml", ""), ("specs/sample.feature", NO_CODE)]);
    let ws = crate::load(&[root.join("specs")], &root);
    assert!(ws.diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{:?}", ws.diags);
    let why = "no code to read: no file says `implements:` this rule, its parent or its component";
    let (listed, judged) = review_of_check(&root);
    assert_eq!(listed, [("missing", vec![format!("[agent] criterion: the check is implemented"), format!("[agent] {why}")])]);
    assert_eq!(judged.unwrap_err(), format!("{why}: add it before judging"));
    std::fs::write(root.join("code.rs"), "fn check() {}\n").unwrap();
    stage(&root, &["add", "-A"]);
    assert_eq!(review_of_check(&root).1.unwrap_err(), format!("{why}: add it before judging"), "a file nothing links stays outside the review");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets
#[test]
fn a_new_version_of_an_asset_reopens_the_rule() {
    let spec = JUDGED.replace("    Evidence:", "    Assets: design/*.png\n    Evidence:");
    let root = repo("assets", &[("specs/probata.toml", ""), ("specs/x.feature", &spec), ("shots/a.png", "shot"), ("design/badge.png", "v1"), ("design/notes.txt", "n"), ("src/x.rs", "fn x() {}\n")]);
    let before = judgment_fingerprints(&root);
    std::fs::write(root.join("design/notes.txt"), "changed").unwrap();
    assert_eq!(judgment_fingerprints(&root), before);
    std::fs::write(root.join("design/badge.png"), "v2").unwrap();
    let after = judgment_fingerprints(&root);
    assert!(after.iter().zip(&before).all(|(a, b)| a != b), "{after:?}");
    let ws = crate::load(&[root.join("specs")], &root);
    let cx = context(&ws.model, &root).unwrap();
    let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
    let look = e.judgments.iter().find(|j| j.method == "capture").unwrap();
    assert!(look.read.iter().any(|l| l == "[capture] asset design/badge.png"), "{:?}", look.read);
    std::fs::write(root.join("specs/x.feature"), spec.replace("design/*.png", "design/*.jpg")).unwrap();
    let ws = crate::load(&[root.join("specs")], &root);
    let cx = context(&ws.model, &root).unwrap();
    let error = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).err().unwrap();
    assert_eq!(error, "asset `design/*.jpg` of x/badge matches no file");
    let _ = std::fs::remove_dir_all(&root);
}

const DESIGN: &str = "# Design\n\n## States\n<!-- implements: x/badge -->\nstates v1\n\n## Costs\ncosts v1\n";

fn design_repo(name: &str, design: &str) -> PathBuf {
    repo(name, &[("specs/probata.toml", ""), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("docs/design.md", design)])
}

fn read_fingerprint(root: &Path) -> String {
    judgment_fingerprints(root)[1].clone()
}

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section
#[test]
fn a_mark_in_a_section_reopens_only_when_that_section_changes() {
    let root = design_repo("section-mark", DESIGN);
    let before = read_fingerprint(&root);
    std::fs::write(root.join("docs/design.md"), DESIGN.replace("costs v1", "costs v2")).unwrap();
    assert_eq!(read_fingerprint(&root), before, "another section of the document changed");
    std::fs::write(root.join("docs/design.md"), DESIGN.replace("states v1", "states v2")).unwrap();
    assert_ne!(read_fingerprint(&root), before, "the marked section changed");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section
#[test]
fn a_section_is_named_by_its_titles_in_the_inputs_of_the_fingerprint() {
    let root = design_repo("section-name", DESIGN);
    let ws = crate::load(&[root.join("specs")], &root);
    let cx = context(&ws.model, &root).unwrap();
    assert_eq!(cx.implementations["x/badge"].iter().collect::<Vec<_>>(), ["docs/design.md#Design > States"]);
    let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
    assert!(e.judgments[1].inputs.iter().any(|i| i.role == "code" && i.id == "docs/design.md#Design > States"), "{:?}", e.judgments[1].inputs);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-before-the-first-heading-binds-the-whole-file
#[test]
fn a_mark_before_the_first_heading_reopens_when_any_part_of_the_file_changes() {
    let whole = format!("<!-- implements: x/badge -->\n{}", DESIGN.replace("<!-- implements: x/badge -->\n", ""));
    let root = design_repo("whole-file-mark", &whole);
    let before = read_fingerprint(&root);
    std::fs::write(root.join("docs/design.md"), whole.replace("costs v1", "costs v2")).unwrap();
    assert_ne!(read_fingerprint(&root), before);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section
#[test]
fn a_mark_in_a_code_file_still_binds_the_whole_file() {
    let root = repo("code-mark", &[("specs/probata.toml", ""), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn a() {}\n# not a section\nfn b() {}\n"))]);
    let before = read_fingerprint(&root);
    std::fs::write(root.join("src/x.rs"), concat!("// ", "implements: x/badge\nfn a() {}\n# not a section\nfn b() { 1; }\n")).unwrap();
    assert_ne!(read_fingerprint(&root), before);
    let _ = std::fs::remove_dir_all(&root);
}

const WITH_INSTRUCTIONS: &str = "[judge.agent]\ninstructions = \"docs/judge.md\"\n";

// spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/instructions-are-part-of-the-fingerprint
#[test]
fn a_judgment_reopens_when_its_instructions_change() {
    let root = repo("instructions", &[("specs/probata.toml", WITH_INSTRUCTIONS), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("docs/judge.md", "read the code"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
    let [look, read] = <[String; 2]>::try_from(judgment_fingerprints(&root)).unwrap();
    std::fs::write(root.join("docs/judge.md"), "read the code twice").unwrap();
    let edited = judgment_fingerprints(&root);
    assert_eq!(edited[0], look, "a method without instructions is not affected");
    assert_ne!(edited[1], read);
    std::fs::remove_file(root.join("docs/judge.md")).unwrap();
    let ws = crate::load(&[root.join("specs")], &root);
    let cx = context(&ws.model, &root).unwrap();
    let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
    assert!(e.judgments[1].missing.as_deref().is_some_and(|m| m.contains("docs/judge.md")), "{:?}", e.judgments[1].missing);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/instructions-are-part-of-the-fingerprint
#[test]
fn a_method_without_instructions_fingerprints_as_it_always_did() {
    let files = |methods: &'static str| repo("no-instructions", &[("specs/probata.toml", methods), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("docs/judge.md", "unread"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
    let without = judgment_fingerprints(&files(""));
    assert_eq!(without, judgment_fingerprints(&files("")));
    assert_ne!(without[1], judgment_fingerprints(&files(WITH_INSTRUCTIONS))[1]);
}

// spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/the-model-that-judged-is-kept-not-fingerprinted
#[test]
fn the_model_that_judged_is_kept_and_changing_it_reopens_nothing() {
    let root = repo("model", &[("specs/probata.toml", ""), ("specs/x.feature", JUDGED), ("shots/a.png", "first"), ("src/x.rs", concat!("// ", "implements: x/badge\nfn x() {}\n"))]);
    let before = judgment_fingerprints(&root);
    let ws = crate::load(&[root.join("specs")], &root);
    let cx = context(&ws.model, &root).unwrap();
    let args = |model: &str| JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), nearest_wrong: None, method: Some("agent".into()), by: Some("agent".into()), on: None, model: Some(model.into()) };
    let path = judge(&cx, &args("model-a")).unwrap().address.unwrap();
    assert_eq!(ledger::read_judged(&path).unwrap().entries[0].model.as_deref(), Some("model-a"));
    assert_eq!(judgment_fingerprints(&root), before);
    let e = crate::methods::evaluate(&cx, &ws.model.components["x"], find_rule(&ws.model, "x/badge").unwrap()).unwrap();
    assert!(e.items.iter().all(|i| i.method.as_deref() != Some("agent")), "{:?}", e.items);
    judge(&cx, &args("model-b")).unwrap();
    assert_eq!(judgment_fingerprints(&root), before);
    assert_eq!(ledger::read_judged(&path).unwrap().entries.len(), 1, "the same fingerprint, so the same judgment");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: verification/a-judgment-rests-on-the-instructions-its-judge-follows/the-model-that-judged-is-kept-not-fingerprinted
#[test]
fn an_entry_recorded_without_a_model_still_reads() {
    let old = r#"{"fingerprint":"f","verdict":"met","evidence":[]}"#;
    assert_eq!(serde_json::from_str::<Judgement>(old).unwrap().model, None);
}

const RULES: usize = 12;

fn history_feature() -> String {
    let scenarios: String = (1..=RULES).map(|i| format!("\n  @agent\n  Scenario: Rule {i}\n    Criteria: Reads section {i}\n    When a caller asks\n    Then nothing is allowed\n")).collect();
    format!("Feature: X\n{scenarios}")
}

/// A design document of `RULES` sections, each implementing one rule; its marks sit under their
/// headings, or all before the first heading.
fn history_document(by_section: bool, edited: &[usize]) -> String {
    let mark = |i: usize| format!("<!-- implements: x/rule-{i} -->\n");
    let top: String = if by_section { String::new() } else { (1..=RULES).map(mark).collect() };
    let sections: String = (1..=RULES)
        .map(|i| {
            let marked = if by_section { mark(i) } else { String::new() };
            let edit = if edited.contains(&i) { " edited" } else { "" };
            format!("## Section {i}\n{marked}Text of section {i}{edit}.\n\n")
        })
        .collect();
    format!("{top}# Design\n\n{sections}")
}

fn history_reopened(by_section: bool) -> usize {
    let name = if by_section { "history-sections" } else { "history-file" };
    let root = repo(name, &[("specs/probata.toml", ""), ("specs/x.feature", &history_feature()), ("docs/design.md", &history_document(by_section, &[]))]);
    let fingerprints = |root: &Path| -> Vec<String> {
        let ws = crate::load(&[root.join("specs")], root);
        let cx = context(&ws.model, root).unwrap();
        (1..=RULES).map(|i| {
            let rule = find_rule(&ws.model, &format!("x/rule-{i}")).unwrap();
            crate::methods::evaluate(&cx, &ws.model.components["x"], rule).unwrap().judgments[0].fingerprint.clone()
        }).collect()
    };
    let validated = fingerprints(&root);
    // Two small changes, each validated on its own branch, merged into one tree.
    std::fs::write(root.join("docs/design.md"), history_document(by_section, &[1])).unwrap();
    let first = fingerprints(&root).iter().zip(&validated).filter(|(a, b)| a != b).count();
    std::fs::write(root.join("docs/design.md"), history_document(by_section, &[1, 2])).unwrap();
    let merged = fingerprints(&root).iter().zip(&validated).filter(|(a, b)| a != b).count();
    eprintln!("{}: the first change reopens {first} validations, the merge of both {merged}", if by_section { "marks by section" } else { "marks on the whole file" });
    let _ = std::fs::remove_dir_all(&root);
    merged
}

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section
#[test]
fn merging_two_small_changes_to_a_document_reopens_only_the_sections_they_touch() {
    assert_eq!(history_reopened(false), RULES, "a document bound whole reopens every rule that cites it");
    assert_eq!(history_reopened(true), 2, "a document bound by section reopens the two rules of the sections that changed");
}

/// `design_repo` with a document that cites the rule and does not own it.
fn cited_repo(name: &str, design: &str) -> PathBuf {
    let root = design_repo(name, design);
    std::fs::write(root.join("src.rs"), concat!("// ", "implements: x/badge\nfn badge() {}\n")).unwrap();
    stage(&root, &["add", "-A"]);
    root
}

const CITED: &str = concat!("# Design\n\n## States\n<!-- ", "spec: x/badge -->\nstates v1\n\n## Costs\ncosts v1\n");

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-document-cites-a-rule-without-owning-it
#[test]
fn a_document_that_cites_a_rule_is_no_test_of_it_and_no_part_of_its_component() {
    let root = cited_repo("document-cites", CITED);
    let ws = crate::load(&[root.join("specs")], &root);
    let cx = context(&ws.model, &root).unwrap();
    assert_eq!(cx.documents["x/badge"].iter().collect::<Vec<_>>(), ["docs/design.md#Design > States"]);
    assert!(!cx.implementations["x/badge"].iter().any(|f| f.contains("design.md")), "{:?}", cx.implementations);
    assert!(cx.method_links.is_empty() && cx.mark_lines.is_empty(), "{:?}", cx.method_links);
    let report = crate::coverage::report(&ws.model, &root).unwrap();
    let badge = report.rules.iter().find(|r| r.reference == "x/badge").unwrap();
    assert!(badge.cited_by.is_empty());
    assert_eq!(badge.documents, ["docs/design.md#Design > States"]);
    let shown = ws.context(&root, &crate::context::Scope::Component("x".into())).unwrap();
    assert_eq!(shown["components"][0]["rules"][0]["documents"], serde_json::json!(["docs/design.md#Design > States"]));
    assert!(crate::context::text(&shown).contains("    cited in docs/design.md#Design > States\n"));
    let graph = ws.graph(&root, None).unwrap().to_string();
    assert!(graph.contains(r#""documents":["docs/design.md#Design > States"]"#), "{graph}");
    let _ = std::fs::remove_dir_all(&root);
}

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-judgment-rests-on-the-documents-that-cite-its-rule
#[test]
fn a_judgment_reopens_when_the_section_that_cites_its_rule_changes_and_says_which() {
    let root = cited_repo("document-judgment", CITED);
    for method in ["agent", "capture"] {
        let ws = crate::load(&[root.join("specs")], &root);
        let args = JudgeArgs { reference: "x/badge".into(), kind: "judgment".into(), verdict: "met".into(), reasoning: "r".into(), method: Some(method.into()), by: Some("agent".into()), ..Default::default() };
        judge(&context(&ws.model, &root).unwrap(), &args).unwrap();
    }
    let left = || {
        let ws = crate::load(&[root.join("specs")], &root);
        ws.validate(&root, crate::Validation::List).unwrap().items.into_iter().map(|i| (i.method.unwrap(), i.state, i.changed)).collect::<Vec<_>>()
    };
    assert!(left().is_empty());
    std::fs::write(root.join("docs/design.md"), CITED.replace("costs v1", "costs v2")).unwrap();
    assert!(left().is_empty(), "another section of the document changed");
    std::fs::write(root.join("docs/design.md"), CITED.replace("states v1", "states v2")).unwrap();
    let changed = vec!["changed document docs/design.md#Design > States".to_string()];
    assert_eq!(left(), [("capture".to_string(), "stale", changed.clone()), ("agent".to_string(), "stale", changed)]);
    let ws = crate::load(&[root.join("specs")], &root);
    let told: Vec<String> = ws.validate(&root, crate::Validation::List).unwrap().items.into_iter().flat_map(|i| i.read).filter(|l| l.contains("] document ")).collect();
    assert_eq!(told, ["[capture] document docs/design.md#Design > States", "[agent] document docs/design.md#Design > States"]);
    let _ = std::fs::remove_dir_all(&root);
}

// spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-judgment-rests-on-the-documents-that-cite-its-rule
#[test]
fn a_citation_before_the_first_heading_binds_the_whole_document() {
    let whole = concat!("<!-- ", "spec: x/badge -->\n# Design\n\n## Costs\ncosts v1\n");
    let root = cited_repo("document-whole", whole);
    let before = judgment_fingerprints(&root);
    std::fs::write(root.join("docs/design.md"), whole.replace("costs v1", "costs v2")).unwrap();
    assert!(judgment_fingerprints(&root).iter().zip(&before).all(|(a, b)| a != b));
    let _ = std::fs::remove_dir_all(&root);
}
