// implements: library
//! Errors of `check` about components that are too large to validate on their own: P150, P151 and
//! P152. A component whose code or inputs span the repository reopens its checks, and every other
//! branch's, on each change.

use std::collections::{BTreeMap, BTreeSet};

use crate::diag::{Diagnostic, Pos};
use crate::model::{Loc, Model};
use crate::verify::Context;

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
    out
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
                "`{file}` is an input of {} components ({}), and at most {MAX_COMPONENTS_PER_FILE} are allowed: each component should own the files it reads; a file every component needs is a tool of a method, declared in `probata.toml`",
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

    const PROJECT: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/unit\"\n\n[method.review]\njudged = \"agent\"\n";

    fn feature(title: &str, scenarios: &str) -> String {
        format!("Feature: {title}\n\n{scenarios}")
    }

    const UNIT: &str = "  @unit\n  Scenario: Works\n    When it runs\n    Then it works\n";
    const JUDGED: &str = "  @review\n  Scenario: Reads well\n    Criteria: it reads well\n    When it is read\n    Then it reads well\n";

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
            assert!(Command::new("git").arg("-C").arg(&root).args(args).status().unwrap().success());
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

    // spec: library/check-fails-on-components-too-large-to-validate-alone/too-many-implementing-files [unit]
    #[test]
    fn a_component_with_more_than_a_hundred_implementing_files_is_p150() {
        let mut files = vec![component("shop", UNIT)];
        files.extend(implementing("shop", 101));
        let over = repo("over-100", files);
        let found = codes(&over.0);
        assert_eq!(found.iter().map(|(c, _)| *c).collect::<Vec<_>>(), ["P150"], "{found:?}");
        assert!(found[0].1.contains("101 files"), "{found:?}");

        let mut files = vec![component("shop", UNIT)];
        files.extend(implementing("shop", 100));
        let at = repo("at-100", files);
        assert!(codes(&at.0).is_empty());
    }

    // spec: library/check-fails-on-components-too-large-to-validate-alone/a-file-that-is-an-input-of-too-many-components [unit]
    #[test]
    fn a_file_shared_by_more_than_three_components_is_p151() {
        let cite = |ids: &[&str]| ("tests/shared.rs".to_string(), ids.iter().map(|id| format!("// spec: {id}/works [unit]\n")).collect::<String>());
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

    // spec: library/check-fails-on-components-too-large-to-validate-alone/a-judgment-that-rests-on-a-whole-component [unit]
    #[test]
    fn a_judged_rule_with_no_code_of_its_own_is_p152() {
        let judged = repo("judged-inherited", vec![component("shop", JUDGED), ("src/shop.rs".into(), "// implements: shop\nfn f() {}\n".into())]);
        let found = codes(&judged.0);
        assert_eq!(found.iter().map(|(c, _)| *c).collect::<Vec<_>>(), ["P152"], "{found:?}");
        assert!(found[0].1.contains("rule `shop/reads-well` is judged"), "{found:?}");

        let marked = repo("judged-own", vec![component("shop", JUDGED), ("src/shop.rs".into(), "// implements: shop/reads-well\nfn f() {}\n".into())]);
        assert!(codes(&marked.0).is_empty());

        let capture = repo("capture", vec![
            ("specs/probata.toml".into(), "[method.shot]\njudged = \"capture\"\n".into()),
            component("shop", "  @shot\n  Scenario: Looks right\n    Criteria: it looks right\n    Evidence: shots/*.png\n    When it is shown\n    Then it looks right\n"),
            ("shots/a.png".into(), "png".into()),
        ]);
        assert!(codes(&capture.0).is_empty());
    }
}
