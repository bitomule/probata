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

    fn model(src: &str) -> Model {
        let (m, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
        m
    }

    const SPEC: &str = "component x;\n\nmethod unit;\n\nrunner unit \"tools/unit.sh\";\n\nrule \"Pay\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [unit]\n}\n";

    // spec: library/check-warns-about-validations-that-rest-on-too-much/two-methods-that-run-the-same [unit]
    #[test]
    fn two_methods_that_run_the_same_are_reported_once() {
        let two = SPEC.replace("method unit;", "method unit;\nmethod again;\nmethod other;")
            .replace("runner unit \"tools/unit.sh\";", "runner unit \"tools/unit.sh\" {\n  target: \"//a\"\n}\n\nrunner again \"tools/unit.sh\" {\n  target: \"//a\"\n}\n\nrunner other \"tools/unit.sh\" {\n  target: \"//b\"\n}");
        let ws = check(&model(&two));
        let by_marks = SPEC.replace("method unit;", "method unit;\nmethod again;").replace("runner unit \"tools/unit.sh\";", "runner unit \"tools/unit.sh\";\n\nrunner again \"tools/unit.sh\";");
        assert!(check(&model(&by_marks)).is_empty(), "methods with no settings run what is marked with each");
        assert_eq!(ws.iter().map(|d| d.code).collect::<Vec<_>>(), ["W113"], "{ws:?}");
        assert!(ws[0].message.contains("methods `again` and `unit` run `tools/unit.sh`") || ws[0].message.contains("methods `unit` and `again`"), "{}", ws[0].message);
    }
}
