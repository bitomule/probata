// implements: library
//! Warnings of `check` about validations that rest on far more than they verify: W112 and W113.

use std::collections::BTreeMap;

use crate::diag::{Diagnostic, Pos};
use crate::model::{Loc, Model};

fn warning(loc: &Loc, code: &'static str, message: String) -> Diagnostic {
    let mut d = Diagnostic::warning(Pos { line: loc.line, col: 1 }, code, message);
    d.file = loc.file.clone();
    d
}

/// The lines above which a Markdown document bound whole is warned about (W118).
const LARGE_DOCUMENT: usize = 500;

/// W118: a Markdown document of more than 500 lines whose `implements:` marks all sit before its
/// first heading. Every edit to it reopens everything that cites it: a mark under the heading of
/// the section it implements binds that section only. Reads the files that count under `root`.
pub fn documents(root: &std::path::Path) -> Vec<Diagnostic> {
    let Ok((files, marks)) = crate::coverage::counted_marks(root) else { return vec![] };
    let mut out = vec![];
    for f in files.iter().filter(|f| crate::sections::is_markdown(f)) {
        let mut mine = marks.iter().filter(|m| m.file == *f && m.method.as_deref() == Some(crate::impact::IMPLEMENTATION)).peekable();
        let Some(first) = mine.peek().map(|m| m.line) else { continue };
        let Ok(bytes) = crate::folder::read(root, f) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let lines = text.lines().count();
        if lines > LARGE_DOCUMENT && mine.all(|m| crate::sections::of_line(&text, m.line).is_none()) {
            let mut d = Diagnostic::warning(Pos { line: first, col: 1 }, "W118", format!(
                "`{f}` has {lines} lines and its `implements:` marks bind it whole: any edit reopens everything that cites it; put each mark under the heading of the section it implements"
            ));
            d.file = f.clone();
            out.push(d);
        }
    }
    out
}

/// W113: two methods that run the same runner with the same settings.
pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    let mut same: BTreeMap<(String, String), Vec<&str>> = BTreeMap::new();
    for (name, d) in &model.runners {
        // Without a setting the runner reads, each method runs only the tests marked with it.
        if d.settings.iter().all(|p| matches!(p.name.as_str(), "inputs" | "selectors")) {
            continue;
        }
        let settings = crate::rules::props_json(&d.settings).to_string();
        same.entry((d.path.clone(), settings)).or_default().push(name);
    }
    for ((path, _), names) in same {
        for name in names.iter().skip(1) {
            let d = &model.runners[*name];
            out.push(warning(&d.loc, "W113", format!(
                "methods `{}` and `{name}` run `{path}` with the same settings: each pass runs the same tests twice; verify the rules with one of them",
                names[0]
            )));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(project: &str) -> Model {
        let feature = "Feature: X\n\n  @unit\n  Scenario: Pay\n    When w\n    Then t\n";
        let (m, diags) = crate::analyze(&[("probata.toml".into(), project.into()), ("x.feature".into(), feature.into())]);
        assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
        m
    }

    const SPEC: &str = "[method.unit]\n\n[runner.unit]\npath = \"tools/unit.sh\"\n";

    // spec: library/check-warns-about-validations-that-rest-on-too-much/two-methods-that-run-the-same [unit]
    #[test]
    fn two_methods_that_run_the_same_are_reported_once() {
        let two = "[method.unit]\n[method.again]\n[method.other]\n\n[runner.unit]\npath = \"tools/unit.sh\"\ntarget = \"//a\"\n\n[runner.again]\npath = \"tools/unit.sh\"\ntarget = \"//a\"\n\n[runner.other]\npath = \"tools/unit.sh\"\ntarget = \"//b\"\n";
        let ws = check(&model(two));
        let by_marks = format!("{SPEC}\n[method.again]\n\n[runner.again]\npath = \"tools/unit.sh\"\n");
        assert!(check(&model(&by_marks)).is_empty(), "methods with no settings run what is marked with each");
        assert_eq!(ws.iter().map(|d| d.code).collect::<Vec<_>>(), ["W113"], "{ws:?}");
        assert!(ws[0].message.contains("methods `again` and `unit` run `tools/unit.sh`") || ws[0].message.contains("methods `unit` and `again`"), "{}", ws[0].message);
    }

    fn document(lines: usize, mark_at: usize, heading_at: usize) -> Vec<String> {
        let mut text: Vec<String> = (0..lines).map(|i| format!("line {i}")).collect();
        text[mark_at] = concat!("<!-- ", "implements: x -->").into();
        text[heading_at] = "# Heading".into();
        let root = crate::verify::tests::repo("large-document", &[("specs/x.feature", "Feature: X\n"), ("docs/design.md", &text.join("\n"))]);
        let found = documents(&root).iter().map(|d| format!("{}@{}:{}", d.code, d.pos.line, d.file)).collect();
        let _ = std::fs::remove_dir_all(&root);
        found
    }

    // spec: library/check-asks-for-marks-by-section-in-a-large-markdown-document/a-large-document-bound-whole [unit]
    #[test]
    fn a_large_document_bound_whole_is_reported() {
        assert_eq!(document(600, 0, 3), ["W118@1:docs/design.md"]);
        assert!(document(400, 0, 3).is_empty(), "a small document is fine bound whole");
        assert!(document(600, 5, 3).is_empty(), "a mark under a heading binds its section");
    }
}
