//! Warnings of `check` about validations that rest on far more than they verify: W112 and W113.

use std::collections::BTreeMap;

use crate::diag::{Diagnostic, Pos};
use crate::model::{Loc, Model};

pub struct Limits {
    /// The files a component may own before every check of its rules is a catch-all.
    pub owned_files: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { owned_files: 200 }
    }
}

fn warning(loc: &Loc, code: &'static str, message: String) -> Diagnostic {
    let mut d = Diagnostic::warning(Pos { line: loc.line, col: 1 }, code, message);
    d.file = loc.file.clone();
    d
}

/// W113 from the model alone; W112 also needs the versioned files under the root.
pub fn check(model: &Model, files: Option<&[String]>, limits: &Limits) -> Vec<Diagnostic> {
    let mut out = vec![];
    if let Some(files) = files {
        for c in model.components.values() {
            let checked = c.rules.iter().filter(|r| r.methods().is_some_and(|mut m| m.any(|m| model.runners.contains_key(m)))).count()
                + c.machines.iter().filter(|m| m.verify.iter().any(|v| model.runners.contains_key(v))).count();
            if checked == 0 {
                continue;
            }
            let owned = files
                .iter()
                .filter(|f| !f.ends_with(".probata") && !f.starts_with(".probata/") && crate::boundaries::owns(model, c, f))
                .count();
            if owned <= limits.owned_files {
                continue;
            }
            let Some(loc) = c.owns.first().map(|o| &o.loc).or(c.owns_rest.as_ref()).or(c.loc.as_ref()) else { continue };
            out.push(warning(loc, "W112", format!(
                "component `{}` owns {owned} files, more than {}: a change to any of them reopens every check of its {checked} verified rules and events; split it or map each rule's implementation",
                c.id, limits.owned_files
            )));
        }
    }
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

    const SPEC: &str = "component x {\n  owns \"src/\"\n}\n\nmethod unit;\n\nrunner unit \"tools/unit.sh\";\n\nrule \"Pay\" {\n  when: \"w\"\n  then: \"t\"\n  verify: [unit]\n}\n";

    fn files(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("src/f{i}.rs")).chain(["specs/x.probata".to_string()]).collect()
    }

    // spec: library/check-warns-about-validations-that-rest-on-too-much/a-component-too-large-to-check-by-parts [unit]
    #[test]
    fn a_component_with_too_many_files_is_a_catch_all() {
        let m = model(SPEC);
        let limits = Limits { owned_files: 3 };
        assert!(check(&m, Some(&files(3)), &limits).is_empty(), "three files are within the limit");
        let ws = check(&m, Some(&files(4)), &limits);
        assert_eq!(ws.iter().map(|d| d.code).collect::<Vec<_>>(), ["W112"], "{ws:?}");
        assert_eq!((ws[0].file.as_str(), ws[0].pos.line), ("x.probata", 2));
        assert!(ws[0].message.contains("owns 4 files, more than 3"), "{}", ws[0].message);
        assert!(check(&m, None, &limits).is_empty(), "no versioned files, no count");
        let unrun = model(&SPEC.replace("method unit;", "method unit;\nmethod look;").replace("verify: [unit]", "verify: [look]"));
        assert!(check(&unrun, Some(&files(9)), &limits).is_empty(), "no check runs, nothing reopens");
    }

    // spec: library/check-warns-about-validations-that-rest-on-too-much/two-methods-that-run-the-same [unit]
    #[test]
    fn two_methods_that_run_the_same_are_reported_once() {
        let two = SPEC.replace("method unit;", "method unit;\nmethod again;\nmethod other;")
            .replace("runner unit \"tools/unit.sh\";", "runner unit \"tools/unit.sh\" {\n  target: \"//a\"\n}\n\nrunner again \"tools/unit.sh\" {\n  target: \"//a\"\n}\n\nrunner other \"tools/unit.sh\" {\n  target: \"//b\"\n}");
        let ws = check(&model(&two), None, &Limits::default());
        let by_marks = SPEC.replace("method unit;", "method unit;\nmethod again;").replace("runner unit \"tools/unit.sh\";", "runner unit \"tools/unit.sh\";\n\nrunner again \"tools/unit.sh\";");
        assert!(check(&model(&by_marks), None, &Limits::default()).is_empty(), "methods with no settings run what is marked with each");
        assert_eq!(ws.iter().map(|d| d.code).collect::<Vec<_>>(), ["W113"], "{ws:?}");
        assert!(ws[0].message.contains("methods `again` and `unit` run `tools/unit.sh`") || ws[0].message.contains("methods `unit` and `again`"), "{}", ws[0].message);
    }
}
