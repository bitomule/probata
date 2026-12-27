// implements: clients
//! What an editor asks about a position of a `.feature` file: the completions there, and the
//! explanation and definition of what is under it. It answers from a model and the text on screen,
//! reading no file. `probata lsp` and programs that link the library share it.
//!
//! A position is a [`Pos`]: line and column counted from one, the column in characters, as
//! diagnostics give them.

use std::path::Path;

use crate::diag::Pos;
use crate::model::{Loc, Model};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// The text to insert.
    pub label: String,
    /// What it is: `keyword`, `rule`, `verification method`, a decision's title and so on.
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct Symbol {
    /// Markdown describing the declaration.
    pub markdown: String,
    /// The line that declares it.
    /// None for what no file declares: `@agent`, `@manual`.
    pub definition: Option<Loc>,
}

/// What can be written at `at` in `text`, the content of the file `path` of the model. A file that
/// is not a `.feature` gets nothing.
pub fn completions(model: &Model, path: &Path, text: &str, at: Pos) -> Vec<Completion> {
    if !is_feature(path) {
        return vec![];
    }
    let (line, col) = from_zero(at);
    feature_completion(model, path, text, line, col).into_iter().map(|(label, detail)| Completion { label, detail }).collect()
}

/// What is under `at` in `text`, if it names a declaration.
pub fn symbol(model: &Model, path: &Path, text: &str, at: Pos) -> Option<Symbol> {
    if !is_feature(path) {
        return None;
    }
    let (line, col) = from_zero(at);
    feature_symbol(model, path, text, line, col).map(|(markdown, definition)| Symbol { markdown, definition })
}

fn from_zero(at: Pos) -> (u32, u32) {
    (at.line.saturating_sub(1), at.col.saturating_sub(1))
}

fn line_of(text: &str, line: u32) -> &str {
    text.lines().nth(line as usize).unwrap_or("")
}

// ---------- model lookups ----------

/// What a name refers to: (markdown, location).
fn describe(model: &Model, comp: &str, name: &str) -> Option<(String, Loc)> {
    // A local `Machine/event` reads as this component's.
    let full;
    let name = match name.split_once('/') {
        Some((first, _)) if !model.components.contains_key(first) => {
            full = format!("{comp}/{name}");
            full.as_str()
        }
        _ => name,
    };
    // `comp/Machine/event`: the transition.
    if let [c, m, e] = name.split('/').collect::<Vec<_>>().as_slice() {
        if let Some(mach) = model.components.get(*c).and_then(|c| c.machines.iter().find(|x| x.id == *m)) {
            let ts: Vec<String> = mach
                .transitions
                .iter()
                .filter(|t| t.event == *e)
                .map(|t| format!("`{} -> {}`{}", t.from.join(" | "), t.to, t.guard.as_ref().map(|g| format!(" [{g}]")).unwrap_or_default()))
                .collect();
            let first = mach.transitions.iter().find(|t| t.event == *e)?;
            return Some((format!("**transition** `{name}`\n\n{}", ts.join("\n\n")), first.loc.clone()));
        }
    }
    let (cid, local) = match name.split_once('/') {
        Some((c, n)) => (c, n),
        None => (comp, name),
    };
    let c = model.components.get(cid)?;
    if let Some(t) = c.terms.iter().find(|x| x.id == local) {
        return Some((format!("**term** `{}/{}`\n\n{}", c.id, t.id, t.says), t.loc.clone()));
    }
    if let Some(m) = c.machines.iter().find(|x| x.id == local) {
        let st: Vec<String> = m.states.iter().map(|s| format!("{}{}{}", s.id, if s.initial { "*" } else { "" }, if s.is_final { "!" } else { "" })).collect();
        return Some((format!("**machine** `{}/{}`\n\n{}", c.id, m.id, st.join(", ")), m.loc.clone()));
    }
    if let Some(r) = c.rules.iter().find(|x| x.id == local) {
        let mut md = format!("**rule** `{}/{}`\n\n", c.id, r.id);
        md.push_str(&r.title);
        let props = crate::rules::props_json(&r.props);
        for key in ["when", "then"] {
            let value = crate::rules::step_text(&props, key);
            if !value.is_empty() {
                md.push_str(&format!("\n\n**{key}** {value}"));
            }
        }
        if let Some(methods) = r.methods() {
            md.push_str(&format!("\n\n**verify** {}", methods.collect::<Vec<_>>().join(", ")));
        }
        return Some((md, r.loc.clone()));
    }
    if let Some(d) = c.decisions.iter().find(|x| x.id == local) {
        return Some((format!("**ADR** `{}/{}` ({})\n\n{}", c.id, d.id, d.status, d.title), d.loc.clone()));
    }
    // A machine state.
    for m in &c.machines {
        if let Some(s) = m.states.iter().find(|s| s.id == local) {
            return Some((format!("**state** `{}` of machine `{}/{}`", s.id, c.id, m.id), m.loc.clone()));
        }
    }
    None
}

/// Everything a `[[…]]` reference can name from `comp`: local names bare, others qualified.
fn reference_targets(model: &Model, comp: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for c in model.components.values() {
        let q = |id: &str| if c.id == comp { id.to_string() } else { format!("{}/{id}", c.id) };
        for r in &c.rules {
            out.push((q(&r.id), "rule".to_string()));
        }
        for t in &c.terms {
            out.push((q(&t.id), "term".to_string()));
        }
        for m in &c.machines {
            out.push((q(&m.id), "machine".to_string()));
            let mut events: Vec<&str> = m.transitions.iter().map(|t| t.event.as_str()).collect();
            events.dedup();
            for e in events {
                out.push((q(&format!("{}/{e}", m.id)), "transition".to_string()));
            }
        }
    }
    out
}

// ---------- feature files ----------

fn is_feature(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "feature")
}

/// The component a feature file is, or the one its `@spec:` tag names.
fn component_of_file<'m>(model: &'m Model, path: &Path) -> Option<&'m str> {
    model.components.values().find(|c| c.files.iter().any(|f| Path::new(f) == path)).map(|c| c.id.as_str())
}

/// The keys a description may carry.
const FEATURE_KEYS: [&str; 6] = ["Rests on:", "Applies to:", "Criteria:", "Crosses:", "Assets:", "Evidence:"];

/// Where the cursor is in a `.feature` file.
#[derive(Debug, PartialEq)]
enum Spot {
    /// In a tag line: the tag typed so far, without `@`.
    Tag(String),
    /// In a description, at the start of a line: what is typed, and whether the description is a `Rule`'s.
    Key { typed: String, rule: bool },
    /// In a description after `Key:`: the key in lowercase and what is typed after it.
    Value { key: String, typed: String },
    /// Inside `[[` in a text: what a reference can name.
    Reference,
    /// Anywhere else: steps, titles, tables.
    Prose,
}

const STEPS: [&str; 6] = ["Given ", "When ", "Then ", "And ", "But ", "* "];
const HEADERS: [&str; 8] = ["Feature:", "Rule:", "Scenario:", "Scenario Outline:", "Scenario Template:", "Example:", "Background:", "Examples:"];

fn spot(text: &str, line: u32, col: u32) -> Spot {
    let before: String = line_of(text, line).chars().take(col as usize).collect();
    let trimmed = before.trim_start();
    if before.rfind("[[").is_some_and(|o| before.rfind("]]").is_none_or(|c| c < o)) {
        return Spot::Reference;
    }
    if trimmed.starts_with('@') {
        let token = trimmed.rsplit(char::is_whitespace).next().unwrap_or("");
        return Spot::Tag(token.trim_start_matches('@').to_string());
    }
    if trimmed.starts_with(['|', '#']) || STEPS.iter().any(|k| trimmed.starts_with(k)) || HEADERS.iter().any(|h| trimmed.starts_with(h)) {
        return Spot::Prose;
    }
    // A description is the text between a title and its first step.
    let mut rule = false;
    let lines: Vec<&str> = text.lines().collect();
    let mut found = false;
    for l in lines[..(line as usize).min(lines.len())].iter().rev() {
        let t = l.trim();
        if STEPS.iter().any(|k| t.starts_with(k)) || t.starts_with('|') || t.starts_with("\"\"\"") {
            return Spot::Prose;
        }
        if let Some(h) = HEADERS.iter().find(|h| t.starts_with(**h)) {
            rule = *h == "Rule:";
            found = !matches!(*h, "Background:" | "Examples:");
            break;
        }
    }
    if !found {
        return Spot::Prose;
    }
    match trimmed.split_once(':') {
        Some((key, typed)) => Spot::Value { key: key.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase(), typed: typed.trim_start().to_string() },
        None => Spot::Key { typed: trimmed.to_string(), rule },
    }
}

/// The ADRs a feature may cite from `comp`: its own bare, those of what it depends on qualified.
fn decisions_for(model: &Model, comp: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for c in model.components.values() {
        let local = c.id == comp;
        if !local && !model.components.get(comp).is_some_and(|here| here.depends.iter().any(|d| d.component == c.id)) {
            continue;
        }
        for d in c.decisions.iter().filter(|d| d.status == "accepted") {
            out.push((if local { d.id.clone() } else { format!("{}/{}", c.id, d.id) }, d.title.clone()));
        }
    }
    out
}

/// Completions in a `.feature` file: (label, detail).
fn feature_completion(model: &Model, path: &Path, text: &str, line: u32, col: u32) -> Vec<(String, String)> {
    let comp = component_of_file(model, path).unwrap_or_default();
    let ways = || model.ways().into_iter().map(|way| (way.to_string(), way_detail(model, way).to_string()));
    match spot(text, line, col) {
        Spot::Tag(typed) => match typed.split_once(':') {
            Some(("decision", _)) => decisions_for(model, comp).into_iter().map(|(id, title)| (id, format!("decision: {title}"))).collect(),
            Some(("spec", _)) => model.components.keys().map(|c| (format!("{c}."), "component".to_string())).collect(),
            Some(_) => vec![],
            None => ways().chain(["decision:", "id:", "spec:"].map(|k| (k.to_string(), "keyword".to_string()))).collect(),
        },
        Spot::Key { rule, .. } => {
            let mut keys: Vec<&str> = FEATURE_KEYS.to_vec();
            if rule {
                keys.extend(["When:", "Then:"]);
            }
            keys.into_iter().map(|k| (k.to_string(), "keyword".to_string())).collect()
        }
        Spot::Reference => reference_targets(model, comp),
        Spot::Value { key, .. } if key == "rests on" || key == "applies to" => decisions_for(model, comp).into_iter().map(|(id, title)| (id, format!("decision: {title}"))).collect(),
        Spot::Value { key, .. } if key == "crosses" => {
            let mut out = vec![];
            for c in model.components.values().filter(|c| c.id == comp || model.components.get(comp).is_some_and(|h| h.depends.iter().any(|d| d.component == c.id))) {
                for b in &c.boundaries {
                    for (kind, name) in crate::boundaries::crossings(b) {
                        let id = if c.id == comp { format!("{}/{name}", b.id) } else { format!("{}/{}/{name}", c.id, b.id) };
                        out.push((id, format!("{kind} of boundary {}", b.id)));
                    }
                }
            }
            out
        }
        _ => vec![],
    }
}

fn way_detail(model: &Model, way: &str) -> &'static str {
    match way {
        crate::model::MANUAL => "reminder for a person",
        _ if model.judged.contains_key(way) => "judgment",
        _ => "runs the tests",
    }
}

/// How a tag says a rule is proved, as hover says it. Only what a file declares has a definition.
fn way_symbol(model: &Model, word: &str) -> Option<(String, Option<Loc>)> {
    if !model.proves(word) {
        return None;
    }
    let detail = match (word, model.runners.get(word)) {
        (crate::model::MANUAL, _) => "Manual reminder. No recorded verdict.".to_string(),
        _ if model.judged.contains_key(word) => {
            let j = &model.judged[word];
            format!("Judgment: {} judged by {}. Record it with `probata judge --method {word} --by {}`.", j.kind, j.by, j.by)
        }
        (_, Some(runner)) => format!("Runner: `{}`", runner.path),
        _ => "Not installed.".to_string(),
    };
    Some((format!("**{}** `{word}`\n\n{detail}", way_detail(model, word)), model.methods.get(word).cloned()))
}

fn located(found: Option<(String, Loc)>) -> Option<(String, Option<Loc>)> {
    found.map(|(markdown, loc)| (markdown, Some(loc)))
}

/// What the tag or the `Rests on:` value under the cursor of a `.feature` file names.
fn feature_symbol(model: &Model, path: &Path, text: &str, line: u32, col: u32) -> Option<(String, Option<Loc>)> {
    let comp = component_of_file(model, path).unwrap_or_default();
    let row = line_of(text, line);
    let trimmed = row.trim_start();
    let chars: Vec<char> = row.chars().collect();
    let at = (col as usize).min(chars.len());
    // A `[[reference]]` in a text.
    let before: String = chars[..at].iter().collect();
    if let Some(open) = before.rfind("[[").filter(|o| before.rfind("]]").is_none_or(|c| c < *o)) {
        let after: String = chars[at..].iter().collect();
        let close = after.find("]]")?;
        let name = format!("{}{}", &before[open + 2..], &after[..close]);
        return located(describe(model, comp, name.trim()));
    }
    if trimmed.starts_with('@') {
        let start = chars[..at].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
        let end = chars[at..].iter().position(|c| c.is_whitespace()).map_or(chars.len(), |i| at + i);
        let token: String = chars[start..end].iter().collect();
        let token = token.trim_start_matches('@');
        return match token.split_once(':') {
            Some(("decision", id)) => located(describe(model, comp, id)),
            Some(("spec", spec)) => spec.split_once('.').and_then(|(c, name)| located(describe(model, c, name))),
            Some(_) => None,
            None => way_symbol(model, token),
        };
    }
    let (key, value) = trimmed.split_once(':')?;
    (key.trim().eq_ignore_ascii_case("rests on") || key.trim().eq_ignore_ascii_case("applies to")).then(|| located(describe(model, comp, value.trim()))).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Severity;

    const FEATURE: &str = "@unit\nFeature: Item\n\n  Scenario: Card\n    Prose here.\n    Rests on: keep\n    When w\n    Then x\n";

    fn feature_model() -> Model {
        let sources = [
            ("specs/probata.toml".to_string(), "[runner.unit]\n\n[runner.cli]\n".to_string()),
            ("specs/item.feature".to_string(), FEATURE.to_string()),
            ("specs/adr/keep.md".to_string(), "---\ntitle: Keep it\n---\nBecause.\n".to_string()),
            ("specs/item.toml".to_string(), "[boundary.api]\ntitle = \"The API\"\nconsumers = [{ outside = \"anyone\" }]\noperations = [\"charge\"]\ncompatibility = \"Additive\"\n".to_string()),
        ];
        let (model, diags) = crate::analyze(&sources);
        assert!(diags.iter().all(|d| d.severity != Severity::Error), "{diags:?}");
        model
    }

    fn at(model: &Model, text: &str) -> Vec<String> {
        let line = text.lines().count() as u32 - 1;
        let col = text.lines().last().unwrap().chars().count() as u32;
        feature_completion(model, Path::new("specs/item.feature"), text, line, col).into_iter().map(|(l, _)| l).collect()
    }

    // spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/contextual-completion
    #[test]
    fn feature_files_complete_tags_keys_and_decisions() {
        let model = feature_model();
        assert_eq!(at(&model, "Feature: Item\n\n  @"), ["agent", "capture", "cli", "manual", "person", "unit", "video", "decision:", "id:", "spec:"]);
        assert_eq!(at(&model, "Feature: Item\n\n  @unit @decision:"), ["keep"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Scenario: Card\n    "), ["Rests on:", "Applies to:", "Criteria:", "Crosses:", "Assets:", "Evidence:"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Rule: Group\n    "), ["Rests on:", "Applies to:", "Criteria:", "Crosses:", "Assets:", "Evidence:", "When:", "Then:"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Scenario: Card\n    Rests on: "), ["keep"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Scenario: Card\n    Crosses: "), ["api/charge"]);
        assert!(at(&model, "Feature: Item\n\n  Scenario: Card\n    When see [[").contains(&"card".to_string()));
        // After the first step the lines are steps, not a description.
        assert!(at(&model, "Feature: Item\n\n  Scenario: Card\n    When w\n    ").is_empty());
        assert!(at(&model, "Feature: Item\n\n  Scenario: Card\n    Then ").is_empty());
    }

    // spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/contextual-completion
    #[test]
    fn feature_files_hover_and_define_methods_and_decisions() {
        let model = feature_model();
        let path = Path::new("specs/item.feature");
        let (md, loc) = feature_symbol(&model, path, FEATURE, 0, 2).unwrap();
        assert!(md.contains("**runs the tests** `unit`"), "{md}");
        assert_eq!(loc.unwrap().file, "specs/probata.toml");
        let (md, loc) = feature_symbol(&model, path, FEATURE, 5, 16).unwrap();
        assert!(md.contains("Keep it"), "{md}");
        assert_eq!(loc.unwrap().file, "specs/adr/keep.md");
        assert!(feature_symbol(&model, path, FEATURE, 6, 6).is_none());
        let (md, loc) = feature_symbol(&model, path, &FEATURE.replace("@unit", "@agent"), 0, 2).unwrap();
        assert!(md.contains("`agent`") && loc.is_none(), "a built-in judgment is declared nowhere: {md}");
    }

    // spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/authors-can-discover-valid-fields-and-jump-to-their-definitions/the-same-help-for-a-program-that-links-the-library
    #[test]
    fn a_program_asks_about_the_text_on_screen() {
        let model = feature_model();
        let path = Path::new("specs/item.feature");
        let on_screen = "Feature: Item\n\n  @";
        let offered = completions(&model, path, on_screen, Pos { line: 3, col: 4 });
        assert_eq!(offered.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["agent", "capture", "cli", "manual", "person", "unit", "video", "decision:", "id:", "spec:"]);
        assert_eq!(offered[0].detail, "judgment");
        let under = symbol(&model, path, FEATURE, Pos { line: 6, col: 17 }).unwrap();
        assert!(under.markdown.contains("Keep it"), "{}", under.markdown);
        let at = under.definition.unwrap();
        assert_eq!((at.file.as_str(), at.line), ("specs/adr/keep.md", 1));
        let other = Path::new("specs/probata.toml");
        assert!(completions(&model, other, on_screen, Pos { line: 3, col: 4 }).is_empty());
        assert!(symbol(&model, other, FEATURE, Pos { line: 6, col: 17 }).is_none());
    }

    #[test]
    fn spots_are_found_by_the_text_before_the_cursor() {
        assert_eq!(spot("@unit @de", 0, 9), Spot::Tag("de".into()));
        assert_eq!(spot("Scenario: A\n  Rests", 1, 7), Spot::Key { typed: "Rests".into(), rule: false });
        assert_eq!(spot("Scenario: A\n  Rests on: x", 1, 13), Spot::Value { key: "rests on".into(), typed: "x".into() });
        assert_eq!(spot("Scenario: A\n  Given x\n  ", 2, 2), Spot::Prose);
    }
}
