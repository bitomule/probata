// implements: language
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

/// Renames a rule. `specs` are the spec files the model was read from; `files` the counted files
/// below `root` whose marks may name it.
pub fn rename(model: &Model, specs: &[PathBuf], root: &Path, files: &[String], from: &str, target: Target) -> Result<Report, String> {
    let (comp, _) = from.split_once('/').ok_or_else(|| format!("`{from}` is not a rule reference"))?;
    let mut writes = Writes::default();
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
            let file = Path::new(&rule.loc.file);
            let text = writes.read(file)?;
            writes.put(file, file.display().to_string(), retitled(&text, file, rule.loc.line, &title)?);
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
    let mut moves = vec![];
    if to != from {
        moves = ledger_moves(root, from, &to)?;
        for spec in specs {
            let text = writes.read(spec)?;
            let here = component_of(&text);
            let new = rewrite_references(&text, here.as_deref(), from, &to);
            if new != text {
                writes.put(spec, spec.display().to_string(), new);
            }
        }
        let exempt: Vec<_> = model.components.values().flat_map(|c| &c.exempt).collect();
        for f in files.iter().filter(|f| !f.ends_with(".probata") && !exempt.iter().any(|e| crate::coverage::path_matches(&e.path, f))) {
            let path = root.join(f);
            let Ok(bytes) = std::fs::read(&path) else { continue };
            if crate::folder::is_binary(&bytes) {
                continue;
            }
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(e) if e.as_bytes().windows(from.len()).any(|w| w == from.as_bytes()) => {
                    return Err(format!("{f} names `{from}` but is not valid UTF-8: its marks cannot be rewritten, so rename nothing until it is"));
                }
                Err(_) => continue,
            };
            let new = rewrite_marks(&text, from, &to);
            if new != text {
                writes.put(&path, f.clone(), new);
            }
        }
    }
    for (path, shown, text) in writes.0 {
        std::fs::write(&path, text).map_err(|e| format!("{shown}: {e}"))?;
        report.rewritten.push(shown);
    }
    let short = |p: &Path| p.strip_prefix(root.join(".probata/ledger")).unwrap_or(p).display().to_string();
    for (src, dst) in moves {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::rename(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        report.moved.push(format!("{} -> {}", short(&src), short(&dst)));
    }
    Ok(report)
}

/// The new content of each file a rename rewrites, written only once every change is known: a
/// refused rename leaves every file as it was.
#[derive(Default)]
struct Writes(Vec<(PathBuf, String, String)>);

impl Writes {
    fn key(path: &Path) -> PathBuf {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    }

    /// A file's content with the rewrites already planned for it.
    fn read(&self, path: &Path) -> Result<String, String> {
        let key = Self::key(path);
        match self.0.iter().find(|(k, _, _)| *k == key) {
            Some((_, _, text)) => Ok(text.clone()),
            None => std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display())),
        }
    }

    fn put(&mut self, path: &Path, shown: String, text: String) {
        let key = Self::key(path);
        match self.0.iter_mut().find(|(k, _, _)| *k == key) {
            Some(planned) => planned.2 = text,
            None => self.0.push((key, shown, text)),
        }
    }
}

/// `text` with `title` as the title of the rule declared at `line` of `file`.
fn retitled(text: &str, file: &Path, line: u32, title: &str) -> Result<String, String> {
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
    Ok(lines.concat())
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
    let (to_comp, local_to) = to.split_once('/').unwrap_or(("", to));
    let short_to = if to_comp == comp { local_to } else { to };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        out.push_str(&rest[..open + 2]);
        rest = &rest[open + 2..];
        let Some(close) = rest.find("]]") else { break };
        let inner = &rest[..close];
        let new = renamed(inner, from, to).or_else(|| (here == Some(comp)).then(|| renamed(inner, local_from, short_to)).flatten());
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

/// The ledger files of the rule and of its children, each with where it goes: below the ledger of
/// the source's component and of the destination's, which differ when the rule moves between
/// components. Refused, before anything is written, when any destination already exists.
fn ledger_moves(root: &Path, from: &str, to: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let ledger = root.join(".probata/ledger");
    let (from_comp, old) = from.split_once('/').expect("component/rule");
    let (to_comp, new) = to.split_once('/').ok_or_else(|| format!("`{to}` is not a rule reference"))?;
    let mut moves = vec![];
    for kind in ["methods", "adequate", "composition"] {
        let (src, dst) = (ledger.join(from_comp).join(kind), ledger.join(to_comp).join(kind));
        for (a, b) in [(old.to_string(), new.to_string()), (format!("{old}.json"), format!("{new}.json"))] {
            let (src, dst) = (src.join(a), dst.join(b));
            if src.exists() {
                moves.push((src, dst));
            }
        }
    }
    if let Some((_, dst)) = moves.iter().find(|(_, dst)| dst.exists()) {
        return Err(format!("{} already exists", dst.display()));
    }
    Ok(moves)
}

#[cfg(test)]
pub mod tests {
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
    fn a_short_reference_names_the_component_when_the_rule_moves_to_another() {
        let spec = "component shop;\n# see [[price]] and [[price/heavy]] and [[shop/price]]\n";
        assert_eq!(
            rewrite_references(spec, Some("shop"), "shop/price", "pay/price"),
            "component shop;\n# see [[pay/price]] and [[pay/price/heavy]] and [[pay/price]]\n"
        );
        assert_eq!(rewrite_references("component pay;\n# [[shop/price]]\n", Some("pay"), "shop/price", "pay/price"), "component pay;\n# [[pay/price]]\n");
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
        let text = "component shop;\nrule \"Old \\\"one\\\"\" { # kept\n";
        assert_eq!(retitled(text, Path::new("shop.probata"), 2, "New \"two\"").unwrap(), "component shop;\nrule \"New \\\"two\\\"\" { # kept\n");
    }

    pub const SHOP: &str = "component shop;\n\nmethod unit;\nrunner unit \"run.sh\"\n\nrule \"Price\" {\n  when: \"a basket is checked out\"\n  then: \"shipping is charged\"\n  verify: [unit]\n\n  rule \"Heavy\" {\n    when: \"the parcel weighs over 30 kg\"\n    then: \"shipping costs 12 €\"\n    verify: [unit]\n  }\n}\n";

    const LEDGER: &str = "{\"format\":1,\"entries\":[]}";

    pub fn fingerprints(root: &Path, specs: &[PathBuf], reference: &str) -> Vec<String> {
        let ws = crate::load(specs, root);
        let cx = crate::verify::context(&ws.model, root).unwrap();
        let (comp, _) = reference.split_once('/').unwrap();
        let c = &ws.model.components[comp];
        let rule = crate::verify::find_rule(&ws.model, reference).unwrap();
        let e = crate::methods::evaluate(&cx, c, rule).unwrap();
        e.fingerprints().map(|(_, fp)| fp.to_string()).collect()
    }

    fn composition(root: &Path, specs: &[PathBuf], reference: &str) -> String {
        let ws = crate::load(specs, root);
        let cx = crate::verify::context(&ws.model, root).unwrap();
        let c = &ws.model.components["shop"];
        crate::reviews::composition(&cx, c, crate::verify::find_rule(&ws.model, reference).unwrap()).unwrap().fingerprint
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
        let composed = composition(&root, &specs, "shop/price");
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        assert_eq!(report.to, "shop/shipping-cost");
        assert_eq!(std::fs::read_to_string(root.join("tests/heavy.rs")).unwrap(), "// spe\x63: shop/shipping-cost/heavy [unit]\n#[test] fn heavy() {}\n");
        assert_eq!(std::fs::read_to_string(root.join("src/price.rs")).unwrap(), "// implements: shop/shipping-cost\nfn price() {}\n");
        assert!(std::fs::read_to_string(root.join("specs/shop.probata")).unwrap().contains("rule \"Shipping cost\" {"));
        assert!(root.join(".probata/ledger/shop/methods/shipping-cost/heavy/unit.json").is_file());
        assert!(root.join(".probata/ledger/shop/adequate/shipping-cost/heavy.json").is_file());
        assert!(!root.join(".probata/ledger/shop/methods/price").exists());
        assert_eq!(fingerprints(&root, &specs, "shop/shipping-cost/heavy"), before);
        assert_eq!(composition(&root, &specs, "shop/shipping-cost"), composed, "the parent was renamed");
        let ws = crate::load(&specs, &root);
        rename(&ws.model, &ws.files, &root, &files, "shop/shipping-cost/heavy", Target::Title("Bulky".into())).unwrap();
        assert_eq!(fingerprints(&root, &specs, "shop/shipping-cost/bulky"), before);
        assert_eq!(composition(&root, &specs, "shop/shipping-cost"), composed, "the child was renamed");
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
        let files = crate::folder::files(&root).unwrap();
        let err = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Reference("shop/heavy".into())).err();
        assert_eq!(err.as_deref(), Some("`shop/price` is still a rule: give the new title with --title"));
        rename(&ws.model, &ws.files, &root, &files, "shop/price/heavy", Target::Reference("shop/heavy".into())).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("tests/heavy.rs")).unwrap(), "// spe\x63: shop/heavy [unit]\n");
        std::fs::remove_dir_all(root).unwrap();
    }

    const GUARD: &str = "component new;\n\nmethod unit;\n\nrule \"Safe\" {\n  when: \"a caller asks whether an action is allowed\"\n  then: \"nothing is allowed\"\n  verify: [unit]\n}\n";

    fn guard(name: &str, extra: &[(&str, &str)]) -> PathBuf {
        let mut files = vec![
            ("specs/guard.probata", GUARD),
            ("src/safe.rs", "// implements: old/safe\nfn allowed() -> bool { false }\n"),
            ("tests/safe.rs", "// spe\x63: old/safe [unit]\n"),
            (".probata/ledger/old/methods/safe/unit.json", LEDGER),
            (".probata/ledger/old/adequate/safe.json", LEDGER),
        ];
        files.extend_from_slice(extra);
        crate::verify::tests::repo(name, &files)
    }

    /// Every file below `root` but git's own, with its bytes.
    fn tree(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path.file_name() != Some(".git".as_ref()) {
                        dirs.push(path);
                    }
                } else {
                    out.insert(path.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&path).unwrap());
                }
            }
        }
        out
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [unit]
    #[test]
    fn a_rule_moves_to_another_component_with_its_marks_and_results() {
        let root = guard("rename-component", &[]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "old/safe", Target::Reference("new/safe".into())).unwrap();
        assert_eq!(report.moved, ["old/methods/safe -> new/methods/safe", "old/adequate/safe.json -> new/adequate/safe.json"]);
        assert_eq!(std::fs::read_to_string(root.join("tests/safe.rs")).unwrap(), "// spe\x63: new/safe [unit]\n");
        assert_eq!(std::fs::read_to_string(root.join("src/safe.rs")).unwrap(), "// implements: new/safe\nfn allowed() -> bool { false }\n");
        assert!(root.join(".probata/ledger/new/methods/safe/unit.json").is_file());
        assert!(root.join(".probata/ledger/new/adequate/safe.json").is_file());
        assert!(!root.join(".probata/ledger/old/methods/safe").exists() && !root.join(".probata/ledger/old/adequate/safe.json").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_binary_file_is_left_as_it_is() {
        let binary = "\0BINARY\n// implements: old/safe\n\0";
        let root = guard("rename-binary", &[("fixture.bin", binary)]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        rename(&ws.model, &ws.files, &root, &files, "old/safe", Target::Reference("new/safe".into())).unwrap();
        assert_eq!(std::fs::read(root.join("fixture.bin")).unwrap(), binary.as_bytes());
        assert_eq!(std::fs::read_to_string(root.join("src/safe.rs")).unwrap(), "// implements: new/safe\nfn allowed() -> bool { false }\n");
        std::fs::remove_dir_all(root).unwrap();
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/a-refused-rename-writes-nothing [unit]
    #[test]
    fn a_refused_rename_writes_nothing() {
        let root = guard("rename-collision", &[(".probata/ledger/new/adequate/safe.json", "{\"format\":1,\"entries\":[{\"fingerprint\":\"f\",\"verdict\":\"met\",\"evidence\":[]}]}")]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let before = tree(&root);
        let err = rename(&ws.model, &ws.files, &root, &files, "old/safe", Target::Reference("new/safe".into())).unwrap_err();
        assert!(err.ends_with("new/adequate/safe.json already exists"), "{err}");
        assert_eq!(tree(&root), before);
        std::fs::remove_dir_all(&root).unwrap();
        let root = crate::verify::tests::repo("rename-title-collision", &[
            ("specs/shop.probata", SHOP),
            ("tests/heavy.rs", "// spe\x63: shop/price/heavy [unit]\n"),
            (".probata/ledger/shop/methods/price/heavy/unit.json", LEDGER),
            (".probata/ledger/shop/adequate/price/heavy.json", LEDGER),
            (".probata/ledger/shop/adequate/cost/heavy.json", LEDGER),
        ]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let before = tree(&root);
        let err = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Cost".into())).unwrap_err();
        assert!(err.ends_with("shop/adequate/cost already exists"), "{err}");
        assert_eq!(tree(&root), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    const CITING: &str = "component shop;\n\nmethod unit;\nrunner unit \"run.sh\"\n\nrule \"Price\" {\n  when: \"a basket is checked out\"\n  then: \"shipping is charged\"\n  verify: [unit]\n}\n\nrule \"Receipt\" {\n  when: \"a basket is paid, see [[price]]\"\n  then: \"a receipt names the charge of [[shop/price]]\"\n  verify: [unit]\n}\n";

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [unit]
    #[test]
    fn rewriting_a_reference_to_a_renamed_rule_keeps_the_meaning_of_the_rule_that_cites_it() {
        let root = crate::verify::tests::repo("rename-citing", &[
            ("specs/shop.probata", CITING),
            ("run.sh", "#!/bin/sh\n"),
            ("tests/receipt.rs", "// spe\x63: shop/receipt [unit]\n#[test] fn receipt() {}\n"),
        ]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/receipt");
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        let spec = std::fs::read_to_string(root.join("specs/shop.probata")).unwrap();
        assert!(spec.contains("see [[shipping-cost]]") && spec.contains("charge of [[shop/shipping-cost]]"), "{spec}");
        assert_eq!(fingerprints(&root, &specs, "shop/receipt"), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [unit]
    #[test]
    fn a_sample_in_an_exempt_file_keeps_its_reference_and_a_file_that_is_not_utf8_refuses_the_rename() {
        let spec = CITING.replace("component shop;\n", "component shop {\n  exempt \"docs/\"\n}\n");
        let root = crate::verify::tests::repo("rename-exempt", &[
            ("specs/shop.probata", spec.as_str()),
            ("docs/guide.md", "// spe\x63: shop/price [unit]\n"),
            ("tests/price.rs", "// spe\x63: shop/price [unit]\n"),
        ]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("docs/guide.md")).unwrap(), "// spe\x63: shop/price [unit]\n");
        assert_eq!(std::fs::read_to_string(root.join("tests/price.rs")).unwrap(), "// spe\x63: shop/shipping-cost [unit]\n");
        std::fs::remove_dir_all(&root).unwrap();

        let root = crate::verify::tests::repo("rename-latin1", &[("specs/shop.probata", CITING)]);
        std::fs::write(root.join("tests.c"), b"/* spe\x63: shop/price [unit] caf\xe9 */\n").unwrap();
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let before = tree(&root);
        let err = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap_err();
        assert!(err.contains("tests.c") && err.contains("not valid UTF-8"), "{err}");
        assert_eq!(tree(&root), before);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
