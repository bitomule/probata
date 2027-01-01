// implements: library
//! What `check` says of components that are too large to validate on their own: errors P150, P151 and
//! P152, and warning W119, which says how to split one. A component whose code or inputs span the
//! repository is changed by every branch, so every merge asks for a complete run.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::diag::{Diagnostic, Pos, Severity};
use crate::model::{Component, Loc, Model};
use crate::split::{self, History};
use crate::verify::Context;

/// The most rules a component may have without a warning. An event of a machine is one more, and a
/// parent rule is one only when a method proves it.
pub const MAX_RULES: usize = 30;
/// The most files that may say `implements:` a component or one of its rules without a warning.
pub const MAX_FILES: usize = 40;
/// The most files that may say `implements:` a component or one of its rules.
pub const MAX_IMPLEMENTING_FILES: usize = 100;
/// The most components a file may be an input of: the code that implements them, the tests that
/// cite them. The tools of a method are declared in `probata.toml` and do not count.
pub const MAX_COMPONENTS_PER_FILE: usize = 3;

fn error(loc: Option<&Loc>, code: &'static str, message: String) -> Diagnostic {
    let line = loc.map_or(1, |l| l.line);
    let mut d = Diagnostic::error(Pos { line, col: 1 }, code, message);
    d.file = loc.map(|l| l.file.clone()).unwrap_or_default();
    d
}

fn component_of(reference: &str) -> &str {
    reference.split('/').next().unwrap_or(reference)
}

pub fn check(model: &Model, cx: &Context) -> Vec<Diagnostic> {
    let mut out = too_many_implementing_files(model, cx);
    out.extend(files_shared_by_many_components(model, cx));
    out.extend(judgments_without_concrete_code(model, cx));
    out.extend(components_to_split(model, cx));
    out
}

/// The rules of `c` that something proves, and its events: the reference and the spec file of each.
pub(crate) fn rules_of(c: &Component) -> Vec<(String, &str)> {
    let rules = c.rules.iter().filter(|r| r.methods().is_some()).map(|r| (format!("{}/{}", c.id, r.id), r.loc.file.as_str()));
    let events = c.machines.iter().flat_map(|m| {
        let events: BTreeSet<&str> = m.transitions.iter().map(|t| t.event.as_str()).collect();
        events.into_iter().map(move |event| (format!("{}/{}/{event}", c.id, m.id), m.loc.file.as_str()))
    });
    rules.chain(events).collect()
}

/// W119: a component with more than `MAX_RULES` rules or `MAX_FILES` files, and how to split it. The
/// history is read once, and only when there is one.
fn components_to_split(model: &Model, cx: &Context) -> Vec<Diagnostic> {
    let history = OnceCell::new();
    let mut marked: BTreeMap<&str, Vec<(&String, &BTreeSet<String>)>> = BTreeMap::new();
    for entry in &cx.direct {
        marked.entry(component_of(entry.0)).or_default().push(entry);
    }
    model.components.values().filter_map(|c| {
        let marked = marked.remove(c.id.as_str()).unwrap_or_default();
        let files: BTreeSet<&str> = marked.iter().flat_map(|(_, files)| files.iter()).map(|f| crate::sections::split(f).0).collect();
        let over: Vec<String> = [(rules_of(c).len(), MAX_RULES, "rules"), (files.len(), MAX_FILES, "files that say `implements:` it")]
            .into_iter().filter(|(n, most, _)| n > most).map(|(n, most, what)| format!("{n} {what} (at most {most})")).collect();
        if over.is_empty() {
            return None;
        }
        let how = split::suggestion(&cx.root, c, &marked, history.get_or_init(|| History::read(&cx.root)));
        let mut d = error(c.loc.as_ref(), "W119", format!("component `{}` has {}, and each merge that changes it on both sides needs a complete run; {how}", c.id, over.join(" and ")));
        d.severity = Severity::Warning;
        Some(d)
    }).collect()
}

/// P150: a component with more than `MAX_IMPLEMENTING_FILES` files marked as implementing it or
/// one of its rules.
fn too_many_implementing_files(model: &Model, cx: &Context) -> Vec<Diagnostic> {
    let mut files: BTreeMap<&str, BTreeSet<&String>> = BTreeMap::new();
    for (reference, marked) in &cx.direct {
        files.entry(component_of(reference)).or_default().extend(marked);
    }
    files
        .into_iter()
        .filter(|(_, set)| set.len() > MAX_IMPLEMENTING_FILES)
        .filter_map(|(id, set)| {
            let c = model.components.get(id)?;
            Some(error(c.loc.as_ref(), "P150", format!(
                "component `{id}` has {} files that say `implements:` it or one of its rules, and at most {MAX_IMPLEMENTING_FILES} are allowed: split it into components that each own part of the code",
                set.len()
            )))
        })
        .collect()
}

/// P151: a file that is an input of more than `MAX_COMPONENTS_PER_FILE` components.
fn files_shared_by_many_components(model: &Model, cx: &Context) -> Vec<Diagnostic> {
    let mut by_file: BTreeMap<&String, BTreeSet<&str>> = BTreeMap::new();
    for (reference, marked) in &cx.direct {
        for f in marked {
            by_file.entry(f).or_default().insert(component_of(reference));
        }
    }
    for (f, refs) in &cx.cites {
        by_file.entry(f).or_default().extend(refs.iter().map(|r| component_of(r)));
    }
    by_file
        .into_iter()
        .filter(|(_, components)| components.len() > MAX_COMPONENTS_PER_FILE)
        .filter_map(|(file, components)| {
            let first = components.iter().find_map(|id| model.components.get(*id))?;
            Some(error(first.loc.as_ref(), "P151", format!(
                "`{file}` is an input of {} components ({}), and at most {MAX_COMPONENTS_PER_FILE} are allowed: each component should own the files it reads; a file every component needs is a tool of a runner, declared in `probata.toml`",
                components.len(),
                components.iter().copied().collect::<Vec<_>>().join(", ")
            )))
        })
        .collect()
}

/// P152: a rule judged by an agent or a person that no file says it implements, neither the rule
/// nor a parent rule: the judgment would read all the code of its component.
fn judgments_without_concrete_code(model: &Model, cx: &Context) -> Vec<Diagnostic> {
    let mut out = vec![];
    for c in model.components.values() {
        for r in &c.rules {
            let judged = r.methods().into_iter().flatten().any(|m| model.judged.get(m).is_some_and(|j| !j.looks_at_files()));
            if !judged || r.applies_to.is_some() || has_own_code(c, r, cx) {
                continue;
            }
            out.push(error(Some(&r.loc), "P152", format!(
                "rule `{}/{}` is judged but no file says `implements: {}/{}`, nor does one for a parent rule: its judgment would rest on all the code of `{}`; mark the files that implement it",
                c.id, r.id, c.id, r.id, c.id
            )));
        }
    }
    out
}

fn has_own_code(c: &crate::model::Component, rule: &crate::model::Rule, cx: &Context) -> bool {
    let mut current = Some(rule);
    while let Some(r) = current {
        if cx.direct.contains_key(&format!("{}/{}", c.id, r.id)) {
            return true;
        }
        current = r.parent.as_deref().and_then(|p| c.rules.iter().find(|x| format!("{}/{}", c.id, x.id) == p));
    }
    false
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    struct Repo(PathBuf);

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PROJECT: &str = "[runner.unit]\npath = \"tools/unit\"\n";

    fn feature(title: &str, scenarios: &str) -> String {
        format!("Feature: {title}\n\n{scenarios}")
    }

    const UNIT: &str = "  @unit\n  Scenario: Works\n    When it runs\n    Then it works\n";
    const JUDGED: &str = "  @agent\n  Scenario: Reads well\n    Criteria: it reads well\n    When it is read\n    Then it reads well\n";

    fn repo(name: &str, files: Vec<(String, String)>) -> Repo {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-limits-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = Repo(root.clone());
        let mut all = vec![("specs/probata.toml".to_string(), PROJECT.to_string()), ("tools/unit".into(), "#!/bin/sh\n".into())];
        all.extend(files);
        for (path, text) in all {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        for args in [&["init", "-q", "-b", "main"][..], &["add", "-A"]] {
            assert!(crate::process::output(Command::new("git").arg("-C").arg(&root).args(args)).unwrap().status.success());
        }
        repo
    }

    fn codes(root: &Path) -> Vec<(&'static str, String)> {
        let ws = crate::load(&[root.join("specs")], root);
        assert!(ws.errors().next().is_none(), "{:?}", ws.diags);
        let mut out: Vec<_> = ws.check_in(root).into_iter().map(|d| (d.code, d.message)).collect();
        out.sort();
        out
    }

    fn component(id: &str, scenarios: &str) -> (String, String) {
        (format!("specs/{id}/{id}.feature"), feature(&id.to_uppercase(), scenarios))
    }

    fn implementing(component: &str, n: usize) -> Vec<(String, String)> {
        (0..n).map(|i| (format!("src/{component}{i}.rs"), format!("// implements: {component}\nfn f() {{}}\n"))).collect()
    }

    // spec: library/check-fails-on-components-too-large-to-validate-alone/too-many-implementing-files
    #[test]
    fn a_component_with_more_than_a_hundred_implementing_files_is_p150() {
        let mut files = vec![component("shop", UNIT)];
        files.extend(implementing("shop", 101));
        let over = repo("over-100", files);
        let found = codes(&over.0);
        assert_eq!(found.iter().map(|(c, _)| *c).collect::<Vec<_>>(), ["P150", "W119"], "{found:?}");
        assert!(found[0].1.contains("101 files"), "{found:?}");

        let mut files = vec![component("shop", UNIT)];
        files.extend(implementing("shop", 100));
        let at = repo("at-100", files);
        assert_eq!(codes(&at.0).iter().map(|(c, _)| *c).collect::<Vec<_>>(), ["W119"]);
    }

    fn rules(from: usize, count: usize) -> String {
        (from..from + count).map(|i| format!("  @unit\n  Scenario: Works {i}\n    When it runs {i}\n    Then it works\n\n")).collect()
    }

    /// A component in several spec files: each name, its rules and a file that implements the first of them.
    fn parts(of: &[(&str, usize)]) -> Vec<(String, String)> {
        let mut from = 0;
        of.iter().flat_map(|(name, count)| {
            let first = from;
            from += count;
            [
                (format!("specs/shop/{name}.feature"), feature("Shop", &rules(first, *count))),
                (format!("src/{name}.rs"), format!("// implements: shop/works-{first}\nfn f() {{}}\n")),
            ]
        }).collect()
    }

    fn commit(root: &Path, files: &[&str]) {
        for file in files {
            let path = root.join(file);
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{text}\n")).unwrap();
        }
        for args in [&["add", "-A"][..], &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "-m", "work"]] {
            assert!(crate::process::output(Command::new("git").arg("-C").arg(root).args(args)).unwrap().status.success());
        }
    }

    fn warned(root: &Path) -> String {
        let found = codes(root);
        assert_eq!(found.iter().map(|(c, _)| *c).collect::<Vec<_>>(), ["W119"], "{found:?}");
        found.into_iter().next().unwrap().1
    }

    // spec: library/check-says-how-to-split-a-component-that-is-too-large/too-many-rules-or-files
    #[test]
    fn a_component_with_more_than_thirty_rules_or_forty_files_is_warned() {
        let within = |rules_of: usize, files: usize| {
            let mut all = vec![component("shop", &rules(0, rules_of))];
            all.extend(implementing("shop", files));
            repo(&format!("size-{rules_of}-{files}"), all)
        };
        assert!(codes(&within(30, 40).0).is_empty());
        let message = warned(&within(31, 40).0);
        assert!(message.starts_with("component `shop` has 31 rules (at most 30), and"), "{message}");
        let over = within(30, 41);
        let message = warned(&over.0);
        assert!(message.starts_with("component `shop` has 41 files that say `implements:` it (at most 40), and"), "{message}");
        let ws = crate::load(&[over.0.join("specs")], &over.0);
        assert!(ws.check_in(&over.0).iter().all(|d| d.severity == crate::diag::Severity::Warning));
    }

    // spec: library/check-says-how-to-split-a-component-that-is-too-large/too-many-rules-or-files
    #[test]
    fn an_event_counts_as_a_rule_and_a_parent_no_method_proves_does_not() {
        let machine = "[machine.Order]\nverify = [\"unit\"]\nstates = [\"a*\", \"b!\"]\ntransitions = [{ event = \"pay\", from = \"a\", to = \"b\" }]\n";
        let grouped = format!("  Rule: Group\n\n{}", rules(0, 30));
        assert!(codes(&repo("size-parent", vec![component("shop", &grouped)]).0).is_empty());
        let message = warned(&repo("size-event", vec![component("shop", &grouped), ("specs/shop/shop.toml".into(), machine.into())]).0);
        assert!(message.contains("has 31 rules"), "{message}");
    }

    // spec: library/check-says-how-to-split-a-component-that-is-too-large/the-parts-are-the-spec-files-that-change-together
    #[test]
    fn the_parts_are_the_spec_files_that_change_together_with_their_code() {
        let mut files = parts(&[("cart", 12), ("pay", 12), ("refund", 12), ("ship", 12)]);
        files.extend(implementing("shop", 2));
        let shop = repo("split", files);
        let root = &shop.0;
        let alone = warned(root);
        assert!(alone.contains("split it by spec file: `specs/shop/cart.feature` (12 rules; src/cart.rs); `specs/shop/pay.feature` (12 rules; src/pay.rs); "), "{alone}");

        commit(root, &[]);
        for _ in 0..3 {
            commit(root, &["specs/shop/cart.feature", "src/refund.rs", "src/shop0.rs"]);
            commit(root, &["src/pay.rs"]);
            commit(root, &["src/ship.rs"]);
        }
        commit(root, &["src/pay.rs", "src/ship.rs"]);
        let message = warned(root);
        assert!(message.ends_with("split it by spec file and by what changed together in the last 11 commits: `specs/shop/cart.feature` + `specs/shop/refund.feature` (24 rules; src/cart.rs, src/refund.rs, src/shop0.rs); `specs/shop/pay.feature` (12 rules; src/pay.rs); `specs/shop/ship.feature` (12 rules; src/ship.rs); still to place: src/shop1.rs"), "{message}");
    }

    // spec: library/check-says-how-to-split-a-component-that-is-too-large/the-parts-are-the-spec-files-that-change-together
    #[test]
    fn no_part_is_joined_past_the_limit_and_a_small_one_joins_what_it_changed_with() {
        let shop = repo("split-fits", parts(&[("cart", 20), ("pay", 20), ("refund", 2), ("ship", 31)]));
        let root = &shop.0;
        commit(root, &[]);
        for _ in 0..4 {
            commit(root, &["src/cart.rs", "src/pay.rs"]);
        }
        commit(root, &["src/pay.rs", "src/refund.rs"]);
        let message = warned(root);
        assert!(message.contains("`specs/shop/cart.feature` (20 rules; src/cart.rs); `specs/shop/pay.feature` + `specs/shop/refund.feature` (22 rules; "), "{message}");
        assert!(message.contains("`specs/shop/ship.feature` (31 rules, too many for one component: split the file too; src/ship.rs)"), "{message}");
    }

    // spec: library/check-says-how-to-split-a-component-that-is-too-large/one-spec-file
    #[test]
    fn a_component_in_one_spec_file_is_told_which_files_change_together() {
        let mut files = vec![component("shop", UNIT)];
        files.extend(implementing("shop", 41));
        let shop = repo("split-one", files);
        let root = &shop.0;
        assert!(warned(root).ends_with("its rules are all in one spec file: split that file, and give each part the code it is about"));
        commit(root, &[]);
        commit(root, &["src/shop1.rs", "src/shop2.rs"]);
        commit(root, &["src/shop3.rs", "src/shop4.rs", "src/shop5.rs", "src/shop6.rs"]);
        let message = warned(root);
        assert!(message.ends_with("Files that changed together in the last 3 commits: src/shop1.rs, src/shop2.rs; src/shop3.rs, src/shop4.rs, src/shop5.rs and 1 more file"), "{message}");
    }

    fn located(root: &Path) -> Vec<(&'static str, String, u32)> {
        let ws = crate::load(&[root.join("specs")], root);
        ws.check_in(root).into_iter().map(|d| (d.code, d.file, d.pos.line)).collect()
    }

    // spec: discovery/a-file-belongs-to-one-component
    #[test]
    fn check_fails_on_a_file_two_components_implement_and_asks_no_owner_of_the_rest() {
        let shared = "// implements: shop\n// implements: shop/works\n// implements: pay/works\nfn f() {}\n";
        let two = repo("two-owners", vec![component("shop", UNIT), component("pay", UNIT), ("src/shared.rs".into(), shared.into()), ("src/plain.rs".into(), "fn g() {}\n".into())]);
        assert_eq!(located(&two.0), [("C002", "src/shared.rs".to_string(), 3)]);
        std::fs::write(two.0.join("src/shared.rs"), shared.replace("// implements: pay/works\n", "")).unwrap();
        assert!(located(&two.0).is_empty());
    }

    // spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/a-mark-names-its-rule-alone
    #[test]
    fn check_and_validate_refuse_a_mark_that_names_a_method_and_write_the_mark_to_leave() {
        let old = repo("bracketed", vec![component("shop", UNIT), ("tests/shop.rs".into(), concat!("\n// ", "spec: shop/works [unit]\n").into())]);
        assert_eq!(located(&old.0), [("C015", "tests/shop.rs".to_string(), 2)]);
        let ws = crate::load(&[old.0.join("specs")], &old.0);
        let said = &ws.check_in(&old.0)[0].message;
        assert!(said.contains("write `spec: shop/works`") && said.contains("`probata migrate`"), "{said}");
        let refused = ws.validate(&old.0, crate::Validation::List).err().unwrap();
        assert!(refused.contains("write `spec: shop/works`"), "{refused}");
        let covered = crate::coverage::report(&ws.model, &old.0).unwrap();
        assert_eq!(covered.problems.iter().map(|p| (p.code, p.line)).collect::<Vec<_>>(), [("C015", 2)]);
        std::fs::write(old.0.join("tests/shop.rs"), concat!("\n// ", "spec: shop/works\n")).unwrap();
        assert!(located(&old.0).is_empty());
        assert_eq!(ws.validate(&old.0, crate::Validation::List).unwrap().items[0].state, "missing");
    }

    // spec: library/check-fails-on-components-too-large-to-validate-alone/a-file-that-is-an-input-of-too-many-components
    #[test]
    fn a_document_may_cite_rules_of_any_number_of_components() {
        let ids = ["shop", "pay", "ship", "stock"];
        let cites = |comment: &str| ids.iter().map(|id| format!("{comment} spec{} {id}/works\n", ':')).collect::<String>();
        let mut files: Vec<_> = ids.iter().map(|id| component(id, UNIT)).collect();
        files.push(("docs/design.md".into(), cites("-")));
        let cited = repo("cited-by-document", files);
        assert!(codes(&cited.0).is_empty());
        std::fs::write(cited.0.join("tests.rs"), cites("//")).unwrap();
        assert_eq!(located(&cited.0).iter().map(|(code, ..)| *code).collect::<Vec<_>>(), ["P151"]);
    }

    // spec: library/check-fails-on-components-too-large-to-validate-alone/a-file-that-is-an-input-of-too-many-components
    #[test]
    fn a_file_shared_by_more_than_three_components_is_p151() {
        let cite = |ids: &[&str]| ("tests/shared.rs".to_string(), ids.iter().map(|id| format!("// spec: {id}/works\n")).collect::<String>());
        let components = |ids: &[&str]| ids.iter().map(|id| component(id, UNIT)).collect::<Vec<_>>();
        let four = ["a", "b", "c", "d"];
        let mut files = components(&four);
        files.push(cite(&four));
        let over = repo("shared-4", files);
        let found = codes(&over.0);
        assert_eq!(found.iter().map(|(c, _)| *c).collect::<Vec<_>>(), ["P151"], "{found:?}");
        assert!(found[0].1.contains("`tests/shared.rs` is an input of 4 components (a, b, c, d)"), "{found:?}");

        let mut files = components(&four[..3]);
        files.push(cite(&four[..3]));
        let at = repo("shared-3", files);
        assert!(codes(&at.0).is_empty());
    }

    // spec: library/check-fails-on-components-too-large-to-validate-alone/a-judgment-that-rests-on-a-whole-component
    #[test]
    fn a_judged_rule_with_no_code_of_its_own_is_p152() {
        let judged = repo("judged-inherited", vec![component("shop", JUDGED), ("src/shop.rs".into(), "// implements: shop\nfn f() {}\n".into())]);
        let found = codes(&judged.0);
        assert_eq!(found.iter().map(|(c, _)| *c).collect::<Vec<_>>(), ["P152"], "{found:?}");
        assert!(found[0].1.contains("rule `shop/reads-well` is judged"), "{found:?}");

        let marked = repo("judged-own", vec![component("shop", JUDGED), ("src/shop.rs".into(), "// implements: shop/reads-well\nfn f() {}\n".into())]);
        assert!(codes(&marked.0).is_empty());

        let capture = repo("capture", vec![
            ("specs/probata.toml".into(), "".into()),
            component("shop", "  @capture\n  Scenario: Looks right\n    Criteria: it looks right\n    Evidence: shots/*.png\n    When it is shown\n    Then it looks right\n"),
            ("shots/a.png".into(), "png".into()),
        ]);
        assert!(codes(&capture.0).is_empty());
    }
}
