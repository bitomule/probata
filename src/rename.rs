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
    /// Ledger files and folders moved, `from -> to` below the ledger.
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
            if title.contains(['\n', '\r']) {
                return Err("a title is one line".into());
            }
            let slug = crate::rules::slug(&title);
            if slug.is_empty() {
                return Err(format!("\"{title}\" has no letter or digit to make a reference of"));
            }
            let to = match rule.parent.as_deref() {
                Some(parent) => format!("{parent}/{slug}"),
                None => format!("{comp}/{slug}"),
            };
            let tagged = std::fs::read_to_string(&rule.loc.file).is_ok_and(|text| has_id_tag(&text, rule.loc.line));
            if !tagged && to != from && crate::verify::find_rule(model, &to).is_some() {
                return Err(format!("`{to}` is already a rule"));
            }
            let file = Path::new(&rule.loc.file);
            let text = writes.read(file)?;
            let tagged = has_id_tag(&text, rule.loc.line);
            writes.put(file, file.display().to_string(), retitled(&text, file, rule.loc.line, &title)?);
            // An `@id:` or `@spec:` tag is the id: the new title leaves the reference where it was.
            if tagged { from.to_string() } else { to }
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
        moves = ledger_moves(model, root, from, &to)?;
        for spec in specs {
            let text = writes.read(spec)?;
            let here = component_of(model, spec);
            let new = rewrite_references(&text, here.as_deref(), from, &to);
            if new != text {
                writes.put(spec, spec.display().to_string(), new);
            }
        }
        let exempt: Vec<_> = model.components.values().flat_map(|c| &c.exempt).collect();
        for f in files.iter().filter(|f| !crate::is_spec_name(f) && !exempt.iter().any(|e| crate::coverage::path_matches(&e.path, f))) {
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
            // A TOML or Markdown spec file may already have had its references rewritten.
            let text = writes.read(&path).unwrap_or(text);
            let new = rewrite_marks(&text, from, &to);
            if new != text {
                writes.put(&path, f.clone(), new);
            }
        }
    }
    report.rewritten = writes.apply()?;
    let store = crate::ledger::store::open(root)?;
    for (src, dst) in moves {
        store.move_prefix(&src, &dst)?;
        report.moved.push(format!("{src} -> {dst}"));
    }
    Ok(report)
}

/// The new content of each file a command rewrites, written only once every change is known: a
/// refused command leaves every file as it was.
#[derive(Default)]
pub(crate) struct Writes(Vec<(PathBuf, String, String)>);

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

    /// Each file, the name it is shown by and its new content.
    pub fn iter(&self) -> impl Iterator<Item = &(PathBuf, String, String)> {
        self.0.iter()
    }

    /// Writes every file, and returns their names.
    pub fn apply(self) -> Result<Vec<String>, String> {
        self.0.into_iter().map(|(path, shown, text)| {
            std::fs::write(&path, text).map_err(|e| format!("{shown}: {e}"))?;
            Ok(shown)
        }).collect()
    }

    pub fn put(&mut self, path: &Path, shown: String, text: String) {
        let key = Self::key(path);
        match self.0.iter_mut().find(|(k, _, _)| *k == key) {
            Some(planned) => planned.2 = text,
            None => self.0.push((key, shown, text)),
        }
    }
}

/// Whether the rule written at `line` has an `@id:` tag, or is a feature with a `@spec:` tag: its
/// reference does not follow its title.
fn has_id_tag(text: &str, line: u32) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    lines[..(line as usize - 1).min(lines.len())].iter().rev().map(|l| l.trim()).take_while(|l| l.is_empty() || l.starts_with('@') || l.starts_with('#')).any(|l| l.split_whitespace().any(|t| t.starts_with("@id:") || t.starts_with("@spec:")))
}

/// `text` with `title` as the title of the `Scenario`, `Rule` or `Feature` written at `line` of `file`.
fn retitled(text: &str, file: &Path, line: u32, title: &str) -> Result<String, String> {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let at = line as usize - 1;
    let old = lines.get(at).ok_or_else(|| format!("{}:{line}: no such line", file.display()))?;
    let colon = old.find(':').ok_or_else(|| format!("{}:{line}: no rule title here", file.display()))?;
    let ending = if old.ends_with("\r\n") { "\r\n" } else if old.ends_with('\n') { "\n" } else { "" };
    let new = format!("{} {title}{ending}", &old[..=colon]);
    lines[at] = &new;
    Ok(lines.concat())
}

/// The component a spec file is, from the model.
fn component_of(model: &Model, file: &Path) -> Option<String> {
    model.components.values().find(|c| c.files.iter().any(|f| Path::new(f) == file)).map(|c| c.id.clone())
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
/// components; and the checks every convention keeps on the rule and its children. Refused, before
/// anything is written, when any destination already exists.
fn ledger_moves(model: &Model, root: &Path, from: &str, to: &str) -> Result<Vec<(String, String)>, String> {
    let store = crate::ledger::store::open(root)?;
    let (from_comp, old) = from.split_once('/').expect("component/rule");
    let (to_comp, new) = to.split_once('/').ok_or_else(|| format!("`{to}` is not a rule reference"))?;
    let mut moves = vec![];
    for kind in ["methods", "composition", "conventions"] {
        for (a, b) in [(old.to_string(), new.to_string()), (format!("{old}.json"), format!("{new}.json"))] {
            let (src, dst) = (format!("{from_comp}/{kind}/{a}"), format!("{to_comp}/{kind}/{b}"));
            if store.exists(&src)? {
                moves.push((src, dst));
            }
        }
    }
    // A convention's check on the rule is kept under the convention, named by the rule.
    for (c, r) in crate::conventions::all(model) {
        for method in r.methods().into_iter().flatten() {
            for (a, b) in [(from.to_string(), to.to_string()), (format!("{from}.json"), format!("{to}.json"))] {
                let (src, dst) = (format!("{}/conventions/{}/{method}/{a}", c.id, r.id), format!("{}/conventions/{}/{method}/{b}", c.id, r.id));
                if store.exists(&src)? && !moves.iter().any(|(s, _)| *s == src) {
                    moves.push((src, dst));
                }
            }
        }
    }
    for (_, dst) in &moves {
        if store.exists(dst)? {
            return Err(format!("{} already exists", store.shown(dst)));
        }
    }
    Ok(moves)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn references_follow_the_rule_and_its_children() {
        let spec = "Feature: Shop\n\n  Scenario: Receipt\n    When a basket is paid, see [[price]], [[price/heavy]], [[prices]] and [[shop/price/heavy]]\n    Then x\n";
        let got = rewrite_references(spec, Some("shop"), "shop/price", "shop/cost");
        assert!(got.contains("see [[cost]], [[cost/heavy]], [[prices]] and [[shop/cost/heavy]]"), "{got}");
        let elsewhere = rewrite_references("Feature: Other\n  # [[price]] [[shop/price]]\n", Some("other"), "shop/price", "shop/cost");
        assert_eq!(elsewhere, "Feature: Other\n  # [[price]] [[shop/cost]]\n");
        let toml = "[term.plan]\nsays = \"see [[shop/price]]\"\n";
        assert_eq!(rewrite_references(toml, None, "shop/price", "shop/cost"), "[term.plan]\nsays = \"see [[shop/cost]]\"\n");
    }

    #[test]
    fn a_short_reference_names_the_component_when_the_rule_moves_to_another() {
        let spec = "Feature: Shop\n  # see [[price]] and [[price/heavy]] and [[shop/price]]\n";
        assert_eq!(
            rewrite_references(spec, Some("shop"), "shop/price", "pay/price"),
            "Feature: Shop\n  # see [[pay/price]] and [[pay/price/heavy]] and [[pay/price]]\n"
        );
        assert_eq!(rewrite_references("Feature: Pay\n  # [[shop/price]]\n", Some("pay"), "shop/price", "pay/price"), "Feature: Pay\n  # [[pay/price]]\n");
    }

    #[test]
    fn marks_follow_the_rule_and_keep_the_rest_of_the_line() {
        let text = "// spe\x63: shop/price/heavy\nlet spec: x = 1;\n# implements: shop/price shop/prices\n/* spe\x63: shop/pricey */\n";
        assert_eq!(
            rewrite_marks(text, "shop/price", "shop/cost"),
            "// spe\x63: shop/cost/heavy\nlet spec: x = 1;\n# implements: shop/cost shop/prices\n/* spe\x63: shop/pricey */\n"
        );
    }

    #[test]
    fn titles_are_rewritten_in_place() {
        let text = "Feature: Shop\n\n  @unit\n  Scenario Outline: Old one\n    When a\n";
        assert_eq!(retitled(text, Path::new("shop.feature"), 4, "New two").unwrap(), "Feature: Shop\n\n  @unit\n  Scenario Outline: New two\n    When a\n");
        assert_eq!(retitled("Feature: Shop\r\n\r\n  Rule: Old\r\n", Path::new("shop.feature"), 3, "New").unwrap(), "Feature: Shop\r\n\r\n  Rule: New\r\n");
        assert_eq!(retitled("@spec:shop.price\nFeature: Old", Path::new("shop.feature"), 2, "New").unwrap(), "@spec:shop.price\nFeature: New");
        assert!(retitled("Feature: Shop\n", Path::new("shop.feature"), 5, "New").is_err());
    }

    /// The methods a fixture declares.
    pub const PROJECT: &str = "[runner.unit]\npath = \"run.sh\"\n";

    /// A component with a parent rule and one child.
    pub const SHOP: &str = "@unit\nFeature: Shop\n\n  Rule: Price\n    When: a basket is checked out\n    Then: shipping is charged\n\n    Scenario: Heavy\n      When the parcel weighs over 30 kg\n      Then shipping costs 12 €\n";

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

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
    #[test]
    fn a_rename_keeps_fingerprints_and_moves_the_ledger() {
        let root = crate::verify::tests::repo("rename-keeps", &[
            ("specs/probata.toml", PROJECT),
            ("specs/shop.feature", SHOP),
            ("run.sh", "#!/bin/sh\n"),
            ("src/price.rs", "// implements: shop/price\nfn price() {}\n"),
            ("tests/heavy.rs", "// spe\x63: shop/price/heavy\n#[test] fn heavy() {}\n"),
            (".probata/ledger/shop/methods/price/heavy/unit.json", LEDGER),
        ]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/price/heavy");
        let composed = composition(&root, &specs, "shop/price");
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        assert_eq!(report.to, "shop/shipping-cost");
        assert_eq!(std::fs::read_to_string(root.join("tests/heavy.rs")).unwrap(), "// spe\x63: shop/shipping-cost/heavy\n#[test] fn heavy() {}\n");
        assert_eq!(std::fs::read_to_string(root.join("src/price.rs")).unwrap(), "// implements: shop/shipping-cost\nfn price() {}\n");
        assert!(std::fs::read_to_string(root.join("specs/shop.feature")).unwrap().contains("  Rule: Shipping cost\n"));
        let ledger = crate::ledger::store::open(&root).unwrap();
        assert!(ledger.read("shop/methods/shipping-cost/heavy/unit.json").unwrap().is_some());
        assert!(!ledger.exists("shop/methods/price").unwrap());
        assert_eq!(fingerprints(&root, &specs, "shop/shipping-cost/heavy"), before);
        assert_eq!(composition(&root, &specs, "shop/shipping-cost"), composed, "the parent was renamed");
        let ws = crate::load(&specs, &root);
        rename(&ws.model, &ws.files, &root, &files, "shop/shipping-cost/heavy", Target::Title("Bulky".into())).unwrap();
        assert_eq!(fingerprints(&root, &specs, "shop/shipping-cost/bulky"), before);
        assert_eq!(composition(&root, &specs, "shop/shipping-cost"), composed, "the child was renamed");
        std::fs::remove_dir_all(root).unwrap();
    }

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
    #[test]
    fn a_rule_with_an_id_tag_keeps_its_reference_when_it_is_retitled() {
        let feature = "@unit\nFeature: Shop\n\n  @id:price\n  Scenario: Price\n    When a basket is checked out\n    Then shipping is charged\n\n  Scenario: Receipt\n    When a basket is paid, see [[price]]\n    Then a receipt is sent\n";
        let root = crate::verify::tests::repo("rename-id-tag", &[
            ("specs/probata.toml", PROJECT),
            ("specs/shop.feature", feature),
            ("run.sh", "#!/bin/sh\n"),
            ("tests/price.rs", "// spe\x63: shop/price\n"),
            (".probata/ledger/shop/methods/price/unit.json", LEDGER),
        ]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/price");
        let receipt = fingerprints(&root, &specs, "shop/receipt");
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        assert_eq!((report.from.as_str(), report.to.as_str()), ("shop/price", "shop/price"));
        assert!(report.moved.is_empty(), "{report:?}");
        assert_eq!(std::fs::read_to_string(root.join("specs/shop.feature")).unwrap(), feature.replace("Scenario: Price", "Scenario: Shipping cost"));
        assert_eq!(std::fs::read_to_string(root.join("tests/price.rs")).unwrap(), "// spe\x63: shop/price\n");
        assert!(crate::ledger::store::open(&root).unwrap().read("shop/methods/price/unit.json").unwrap().is_some());
        assert_eq!(fingerprints(&root, &specs, "shop/price"), before);
        assert_eq!(fingerprints(&root, &specs, "shop/receipt"), receipt);
        // Another scenario titled like the new one is no collision: the id does not follow the title.
        let ws = crate::load(&specs, &root);
        rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Receipt".into())).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
    #[test]
    fn a_feature_with_a_spec_tag_is_retitled_and_keeps_its_reference() {
        let feature = "@spec:shop.price\n@unit\nFeature: Price\n  When: a basket is checked out\n  Then: shipping is charged\n\n  Scenario: Heavy\n    When the parcel weighs over 30 kg\n    Then shipping costs 12 €\n";
        let root = crate::verify::tests::repo("rename-spec-tag", &[
            ("specs/probata.toml", PROJECT),
            ("specs/price.feature", feature),
            ("run.sh", "#!/bin/sh\n"),
            ("tests/heavy.rs", "// spe\x63: shop/price/heavy\n"),
            (".probata/ledger/shop/methods/price/heavy/unit.json", LEDGER),
        ]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/price/heavy");
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        assert_eq!(report.to, "shop/price");
        assert_eq!(std::fs::read_to_string(root.join("specs/price.feature")).unwrap(), feature.replace("Feature: Price", "Feature: Shipping cost"));
        assert_eq!(std::fs::read_to_string(root.join("tests/heavy.rs")).unwrap(), "// spe\x63: shop/price/heavy\n");
        assert!(crate::ledger::store::open(&root).unwrap().read("shop/methods/price/heavy/unit.json").unwrap().is_some());
        assert_eq!(fingerprints(&root, &specs, "shop/price/heavy"), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
    #[test]
    fn a_moved_rule_is_relinked_by_reference() {
        let moved = "@unit\nFeature: Shop\n\n  Scenario: Heavy\n    When the parcel weighs over 30 kg\n    Then shipping costs 12 €\n\n  Rule: Price\n    When: a basket is checked out\n    Then: shipping is charged\n";
        let root = crate::verify::tests::repo("rename-moved", &[
            ("specs/probata.toml", PROJECT),
            ("specs/shop.feature", moved),
            ("tests/heavy.rs", "// spe\x63: shop/price/heavy\n"),
        ]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let err = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Reference("shop/heavy".into())).err();
        assert_eq!(err.as_deref(), Some("`shop/price` is still a rule: give the new title with --title"));
        rename(&ws.model, &ws.files, &root, &files, "shop/price/heavy", Target::Reference("shop/heavy".into())).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("tests/heavy.rs")).unwrap(), "// spe\x63: shop/heavy\n");
        std::fs::remove_dir_all(root).unwrap();
    }

    const GUARD: &str = "@unit\nFeature: New\n\n  Scenario: Safe\n    When a caller asks whether an action is allowed\n    Then nothing is allowed\n";

    fn guard(name: &str, extra: &[(&str, &str)]) -> PathBuf {
        let mut files = vec![
            ("specs/probata.toml", PROJECT),
            ("specs/guard.feature", GUARD),
            ("src/safe.rs", "// implements: old/safe\nfn allowed() -> bool { false }\n"),
            ("tests/safe.rs", "// spe\x63: old/safe\n"),
            (".probata/ledger/old/methods/safe/unit.json", LEDGER),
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

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
    #[test]
    fn a_rule_moves_to_another_component_with_its_marks_and_results() {
        let root = guard("rename-component", &[]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "old/safe", Target::Reference("new/safe".into())).unwrap();
        assert_eq!(report.moved, ["old/methods/safe -> new/methods/safe"]);
        assert_eq!(std::fs::read_to_string(root.join("tests/safe.rs")).unwrap(), "// spe\x63: new/safe\n");
        assert_eq!(std::fs::read_to_string(root.join("src/safe.rs")).unwrap(), "// implements: new/safe\nfn allowed() -> bool { false }\n");
        let ledger = crate::ledger::store::open(&root).unwrap();
        assert!(ledger.read("new/methods/safe/unit.json").unwrap().is_some());
        assert!(!ledger.exists("old/methods/safe").unwrap());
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

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/a-refused-rename-writes-nothing
    #[test]
    fn a_refused_rename_writes_nothing() {
        let root = guard("rename-collision", &[(".probata/ledger/new/methods/safe/unit.json", "{\"format\":1,\"entries\":[{\"fingerprint\":\"f\",\"verdict\":\"met\",\"evidence\":[]}]}")]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let before = tree(&root);
        let err = rename(&ws.model, &ws.files, &root, &files, "old/safe", Target::Reference("new/safe".into())).unwrap_err();
        assert!(err.ends_with("new/methods/safe already exists"), "{err}");
        assert_eq!(tree(&root), before);
        std::fs::remove_dir_all(&root).unwrap();
        let root = crate::verify::tests::repo("rename-title-collision", &[
            ("specs/probata.toml", PROJECT),
            ("specs/shop.feature", SHOP),
            ("tests/heavy.rs", "// spe\x63: shop/price/heavy\n"),
            (".probata/ledger/shop/methods/price/heavy/unit.json", LEDGER),
            (".probata/ledger/shop/methods/cost/heavy/unit.json", LEDGER),
        ]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let before = tree(&root);
        let err = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Cost".into())).unwrap_err();
        assert!(err.ends_with("shop/methods/cost already exists"), "{err}");
        assert_eq!(tree(&root), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    const CITING: &str = "@unit\nFeature: Shop\n\n  Scenario: Price\n    When a basket is checked out\n    Then shipping is charged\n\n  Scenario: Receipt\n    When a basket is paid, see [[price]]\n    Then a receipt names the charge of [[shop/price]]\n";

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
    #[test]
    fn rewriting_a_reference_to_a_renamed_rule_keeps_the_meaning_of_the_rule_that_cites_it() {
        let root = crate::verify::tests::repo("rename-citing", &[
            ("specs/probata.toml", PROJECT),
            ("specs/shop.feature", CITING),
            ("specs/shop.toml", "[term.charge]\nsays = \"What [[price]] gives.\"\n"),
            ("specs/pay/pay.feature", "@unit\nFeature: Pay\n\n  Scenario: Charge\n    When the card is charged as in [[shop/price]]\n    Then it is charged once, not as [[price]]\n"),
            ("run.sh", "#!/bin/sh\n"),
            ("tests/receipt.rs", "// spe\x63: shop/receipt\n#[test] fn receipt() {}\n"),
        ]);
        let specs = vec![root.join("specs")];
        let before = fingerprints(&root, &specs, "shop/receipt");
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        let report = rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        let spec = std::fs::read_to_string(root.join("specs/shop.feature")).unwrap();
        assert!(spec.contains("see [[shipping-cost]]") && spec.contains("charge of [[shop/shipping-cost]]"), "{spec}");
        let toml = std::fs::read_to_string(root.join("specs/shop.toml")).unwrap();
        assert_eq!(toml, "[term.charge]\nsays = \"What [[shipping-cost]] gives.\"\n");
        let pay = std::fs::read_to_string(root.join("specs/pay/pay.feature")).unwrap();
        assert!(pay.contains("as in [[shop/shipping-cost]]") && pay.contains("not as [[price]]"), "{pay}");
        assert_eq!(report.rewritten.len(), 3, "{report:?}");
        assert_eq!(fingerprints(&root, &specs, "shop/receipt"), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
    #[test]
    fn a_sample_in_an_exempt_file_keeps_its_reference_and_a_file_that_is_not_utf8_refuses_the_rename() {
        let root = crate::verify::tests::repo("rename-exempt", &[
            ("specs/probata.toml", PROJECT),
            ("specs/shop.feature", CITING),
            ("specs/shop.toml", "exempt = [\"docs/\"]\n"),
            ("docs/guide.md", "// spe\x63: shop/price\n"),
            ("tests/price.rs", "// spe\x63: shop/price\n"),
        ]);
        let specs = vec![root.join("specs")];
        let ws = crate::load(&specs, &root);
        let files = crate::folder::files(&root).unwrap();
        rename(&ws.model, &ws.files, &root, &files, "shop/price", Target::Title("Shipping cost".into())).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("docs/guide.md")).unwrap(), "// spe\x63: shop/price\n");
        assert_eq!(std::fs::read_to_string(root.join("tests/price.rs")).unwrap(), "// spe\x63: shop/shipping-cost\n");
        std::fs::remove_dir_all(&root).unwrap();

        let root = crate::verify::tests::repo("rename-latin1", &[("specs/probata.toml", PROJECT), ("specs/shop.feature", CITING)]);
        std::fs::write(root.join("tests.c"), b"/* spe\x63: shop/price caf\xe9 */\n").unwrap();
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
