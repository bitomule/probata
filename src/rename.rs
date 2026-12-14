//! Renaming or moving a rule: its title in the spec, the marks and `[[references]]` that name it
//! or its children, and their ledger files.

use crate::model::Model;
use std::path::{Path, PathBuf};

/// What a rename changes.
pub enum Target {
    /// A new title for the rule; its reference follows.
    Title(String),
    /// The reference the rule already has after its author moved or retitled it.
    Reference(String),
}

#[derive(Debug, Default, serde::Serialize)]
pub struct Report {
    pub from: String,
    pub to: String,
    /// Files whose marks or references were rewritten.
    pub rewritten: Vec<String>,
    /// Ledger files and folders moved, `from -> to` below `.probata/ledger`.
    pub moved: Vec<String>,
}

/// `ref` or `ref/…` under `from`, with `from` replaced by `to`.
fn renamed(reference: &str, from: &str, to: &str) -> Option<String> {
    match reference.strip_prefix(from) {
        Some("") => Some(to.to_string()),
        Some(rest) if rest.starts_with('/') => Some(format!("{to}{rest}")),
        _ => None,
    }
}

/// Renames a rule. `specs` are the spec files the model was read from; `files` the versioned files
/// below `root` whose marks may name it.
pub fn rename(model: &Model, specs: &[PathBuf], root: &Path, files: &[String], from: &str, target: Target) -> Result<Report, String> {
    let (comp, _) = from.split_once('/').ok_or_else(|| format!("`{from}` is not a rule reference"))?;
    let to = match target {
        Target::Title(title) => {
            let rule = crate::verify::find_rule(model, from).ok_or_else(|| format!("there is no rule `{from}`"))?;
            let slug = crate::rules::slug(&title);
            if slug.is_empty() {
                return Err(format!("\"{title}\" has no letter or digit to make a reference of"));
            }
            let to = match rule.parent.as_deref() {
                Some(parent) => format!("{parent}/{slug}"),
                None => format!("{comp}/{slug}"),
            };
            if to != from && crate::verify::find_rule(model, &to).is_some() {
                return Err(format!("`{to}` is already a rule"));
            }
            retitle(Path::new(&rule.loc.file), rule.loc.line, &title)?;
            to
        }
        Target::Reference(to) => {
            if crate::verify::find_rule(model, &to).is_none() {
                return Err(format!("there is no rule `{to}`: move or retitle the rule in its spec first"));
            }
            if crate::verify::find_rule(model, from).is_some() {
                return Err(format!("`{from}` is still a rule: give the new title with --title"));
            }
            to
        }
    };
    let mut report = Report { from: from.into(), to: to.clone(), ..Default::default() };
    if to == from {
        return Ok(report);
    }
    for spec in specs {
        let text = std::fs::read_to_string(spec).map_err(|e| format!("{}: {e}", spec.display()))?;
        let here = component_of(&text);
        let new = rewrite_references(&text, here.as_deref(), from, &to);
        if new != text {
            std::fs::write(spec, &new).map_err(|e| format!("{}: {e}", spec.display()))?;
            report.rewritten.push(spec.display().to_string());
        }
    }
    for f in files.iter().filter(|f| !f.ends_with(".probata")) {
        let path = root.join(f);
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let new = rewrite_marks(&text, from, &to);
        if new != text {
            std::fs::write(&path, &new).map_err(|e| format!("{f}: {e}"))?;
            report.rewritten.push(f.clone());
        }
    }
    report.moved = move_ledger(root, from, &to)?;
    Ok(report)
}

/// Writes `title` as the title of the rule declared at `line` of `file`.
fn retitle(file: &Path, line: u32, title: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let at = line as usize - 1;
    let old = lines.get(at).ok_or_else(|| format!("{}:{line}: no such line", file.display()))?;
    let start = old.find("rule").and_then(|r| old[r..].find('"').map(|q| r + q)).ok_or_else(|| format!("{}:{line}: no rule title here", file.display()))?;
    let mut end = start + 1;
    let bytes = old.as_bytes();
    while end < bytes.len() && bytes[end] != b'"' {
        end += if bytes[end] == b'\\' { 2 } else { 1 };
    }
    if end >= bytes.len() {
        return Err(format!("{}:{line}: the title is not closed", file.display()));
    }
    let quoted = format!("\"{}\"", title.replace('\\', "\\\\").replace('"', "\\\""));
    let new = format!("{}{quoted}{}", &old[..start], &old[end + 1..]);
    lines[at] = &new;
    std::fs::write(file, lines.concat()).map_err(|e| format!("{}: {e}", file.display()))
}

/// The component a spec file declares on its first statement.
fn component_of(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let rest = line.strip_prefix("component")?.trim_start();
    let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    (!id.is_empty()).then_some(id)
}

/// Every `[[reference]]` to the rule or its children, written in full or, inside its component,
/// without the component.
fn rewrite_references(text: &str, here: Option<&str>, from: &str, to: &str) -> String {
    let (comp, local_from) = from.split_once('/').expect("component/rule");
    let local_to = to.split_once('/').map_or(to, |(_, r)| r);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        out.push_str(&rest[..open + 2]);
        rest = &rest[open + 2..];
        let Some(close) = rest.find("]]") else { break };
        let inner = &rest[..close];
        let new = renamed(inner, from, to).or_else(|| (here == Some(comp)).then(|| renamed(inner, local_from, local_to)).flatten());
        out.push_str(new.as_deref().unwrap_or(inner));
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

/// Every `spec:` and `implements:` mark naming the rule or its children.
fn rewrite_marks(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut spans = crate::coverage::mark_spans(line);
        spans.extend(crate::impact::mark_spans(line));
        spans.sort_unstable();
        let mut at = 0;
        for (start, end) in spans {
            if start < at {
                continue;
            }
            out.push_str(&line[at..start]);
            let words: Vec<String> = line[start..end].split(' ').map(|w| renamed(w, from, to).unwrap_or_else(|| w.to_string())).collect();
            out.push_str(&words.join(" "));
            at = end;
        }
        out.push_str(&line[at..]);
    }
    out
}

/// Moves the ledger files of the rule and of its children.
fn move_ledger(root: &Path, from: &str, to: &str) -> Result<Vec<String>, String> {
    let (comp, old) = from.split_once('/').expect("component/rule");
    let new = to.split_once('/').map_or(to, |(_, r)| r);
    let base = root.join(".probata/ledger").join(comp);
    let mut moved = vec![];
    let mut candidates = vec![];
    for kind in ["methods", "adequate", "composition"] {
        candidates.push((base.join(kind).join(old), base.join(kind).join(new)));
        candidates.push((base.join(kind).join(format!("{old}.json")), base.join(kind).join(format!("{new}.json"))));
    }
    for (src, dst) in candidates {
        if !src.exists() {
            continue;
        }
        if dst.exists() {
            return Err(format!("{} already exists", dst.display()));
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::rename(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        let short = |p: &Path| p.strip_prefix(root.join(".probata/ledger")).unwrap_or(p).display().to_string();
        moved.push(format!("{} -> {}", short(&src), short(&dst)));
    }
    Ok(moved)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn references_follow_the_rule_and_its_children() {
        let spec = "component shop;\n\nrule \"Price\" {\n  when: \"see [[price]], [[price/heavy]], [[prices]] and [[shop/price/heavy]]\"\n  then: \"x\"\n  verify: [unit]\n}\n";
        let got = rewrite_references(spec, Some("shop"), "shop/price", "shop/cost");
        assert!(got.contains("see [[cost]], [[cost/heavy]], [[prices]] and [[shop/cost/heavy]]"), "{got}");
        let elsewhere = rewrite_references("component other;\n# [[price]] [[shop/price]]\n", Some("other"), "shop/price", "shop/cost");
        assert_eq!(elsewhere, "component other;\n# [[price]] [[shop/cost]]\n");
    }

    #[test]
    fn marks_follow_the_rule_and_keep_the_rest_of_the_line() {
        let text = "// spe\x63: shop/price/heavy [unit]\nlet spec: x = 1;\n# implements: shop/price shop/prices\n/* spe\x63: shop/pricey */\n";
        assert_eq!(
            rewrite_marks(text, "shop/price", "shop/cost"),
            "// spe\x63: shop/cost/heavy [unit]\nlet spec: x = 1;\n# implements: shop/cost shop/prices\n/* spe\x63: shop/pricey */\n"
        );
    }

    #[test]
    fn titles_are_rewritten_in_place() {
        let dir = crate::verify::tests::repo("rename-title", &[("shop.probata", "component shop;\nrule \"Old \\\"one\\\"\" { # kept\n")]);
        let file = dir.join("shop.probata");
        retitle(&file, 2, "New \"two\"").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "component shop;\nrule \"New \\\"two\\\"\" { # kept\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    pub(crate) const SHOP: &str = "component shop {\n  owns \"src/\"\n}\n\nmethod unit;\nrunner unit \"run.sh\"\n\nrule \"Price\" {\n  when: \"a basket is checked out\"\n  then: \"shipping is charged\"\n  verify: [unit]\n\n  rule \"Heavy\" {\n    when: \"the parcel weighs over 30 kg\"\n    then: \"shipping costs 12 €\"\n    verify: [unit]\n  }\n}\n";

    const LEDGER: &str = "{\"format\":1,\"entries\":[]}";

    pub(crate) fn fingerprints(root: &Path, specs: &[PathBuf], reference: &str) -> Vec<String> {
        let ws = crate::load(specs, root);
        let cx = crate::verify::context(&ws.model, root).unwrap();
        let (comp, _) = reference.split_once('/').unwrap();
        let c = &ws.model.components[comp];
        let rule = crate::verify::find_rule(&ws.model, reference).unwrap();
        let e = crate::methods::evaluate(&cx, c, rule).unwrap();
        e.fingerprints().map(|(_, fp)| fp.to_string()).collect()
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [unit]
    #[test]
    fn a_rename_keeps_fingerprints_and_moves_the_ledger() {
        let root = crate::verify::tests::repo("rename-keeps", &[
            ("specs/shop.probata", SHOP),
            ("run.sh", "#!/bin/sh\n"),
            ("src/price.rs", "// implements: shop/price\nfn price() {}\n"),
            ("tests/heavy.rs", "// spe\x63: shop/price/heavy [unit]\n#[test] fn heavy() {}\n"),
            (".probata/ledger/shop/methods/price/heavy/unit.json", LEDGER),
            (".probata/ledger/shop/adequate/price/heavy.json", LEDGER),
        ]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/price/heavy");
        let ws = crate::load(&specs, &root);
        let files = crate::coverage::git_files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        assert_eq!(report.to, "shop/shipping-cost");
        assert_eq!(std::fs::read_to_string(root.join("tests/heavy.rs")).unwrap(), "// spe\x63: shop/shipping-cost/heavy [unit]\n#[test] fn heavy() {}\n");
        assert_eq!(std::fs::read_to_string(root.join("src/price.rs")).unwrap(), "// implements: shop/shipping-cost\nfn price() {}\n");
        assert!(std::fs::read_to_string(root.join("specs/shop.probata")).unwrap().contains("rule \"Shipping cost\" {"));
        assert!(root.join(".probata/ledger/shop/methods/shipping-cost/heavy/unit.json").is_file());
        assert!(root.join(".probata/ledger/shop/adequate/shipping-cost/heavy.json").is_file());
        assert!(!root.join(".probata/ledger/shop/methods/price").exists());
        assert_eq!(fingerprints(&root, &specs, "shop/shipping-cost/heavy"), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [unit]
    #[test]
    fn a_moved_rule_is_relinked_by_reference() {
        let moved = SHOP.replace("  rule \"Heavy\" {\n    when: \"the parcel weighs over 30 kg\"\n    then: \"shipping costs 12 €\"\n    verify: [unit]\n  }\n}\n", "}\n\nrule \"Heavy\" {\n  when: \"the parcel weighs over 30 kg\"\n  then: \"shipping costs 12 €\"\n  verify: [unit]\n}\n");
        let root = crate::verify::tests::repo("rename-moved", &[
            ("specs/shop.probata", moved.as_str()),
            ("tests/heavy.rs", "// spe\x63: shop/price/heavy [unit]\n"),
        ]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::coverage::git_files(&root).unwrap();
        let err = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Reference("shop/heavy".into())).err();
        assert_eq!(err.as_deref(), Some("`shop/price` is still a rule: give the new title with --title"));
        rename(&ws.model, &ws.files, &root, &files, "shop/price/heavy", Target::Reference("shop/heavy".into())).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("tests/heavy.rs")).unwrap(), "// spe\x63: shop/heavy [unit]\n");
        std::fs::remove_dir_all(root).unwrap();
    }
}
