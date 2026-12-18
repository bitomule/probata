// implements: language
//! Second pass, once every file is read: `[[references]]` in texts, dependencies between
//! components, and the history of ADRs.

use std::collections::{BTreeMap, BTreeSet};

use crate::diag::{Diagnostic, Pos};
use crate::model::{Component, Model};
use crate::rules::PValue;

/// `[[component/rule]]`-style references inside an explanation text.
pub fn text_refs(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else { break };
        out.push(after[..close].trim().to_string());
        rest = &after[close + 2..];
    }
    out
}

/// `text` with the inside of each `[[…]]` left out: a reference is read by what it points to, not by
/// how it is spelled, so renaming the target does not change the meaning of the rule that cites it.
pub fn blank_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else { break };
        out.push_str(&rest[..open + 2]);
        out.push_str("]]");
        rest = &after[close + 2..];
    }
    out.push_str(rest);
    out
}

/// Every string of `value` through [`blank_references`].
pub fn blank_references_in(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => *text = blank_references(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(blank_references_in),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(blank_references_in),
        _ => {}
    }
}

/// Every explanation text of a component, with the line to report it at: what its terms say and
/// the text properties of its rules. ADR bodies are opaque Markdown, including code samples with
/// [[brackets]].
fn explanations(comp: &Component) -> Vec<(&str, &str, u32)> {
    fn texts<'a>(v: &'a PValue, out: &mut Vec<&'a str>) {
        match v {
            PValue::Text(t) => out.push(t),
            PValue::List(items) => items.iter().for_each(|i| texts(i, out)),
            _ => {}
        }
    }
    let mut out: Vec<(&str, &str, u32)> = vec![];
    for t in &comp.terms {
        out.push((&t.says, &t.loc.file, t.loc.line));
    }
    for r in &comp.rules {
        for p in r.props.iter().filter(|p| p.name != "rests on") {
            let mut found = vec![];
            texts(&p.value, &mut found);
            out.extend(found.into_iter().map(|t| (t, r.loc.file.as_str(), p.line)));
        }
    }
    out
}

/// Resolves a reference from `comp`: `id`, `Machine/event`, `component/id` or
/// `component/Machine/event`. Returns the full reference.
pub fn resolve_ref(model: &Model, comp: &Component, r: &str) -> Result<String, String> {
    let parts: Vec<&str> = r.split('/').collect();
    let (c, rest): (&Component, &[&str]) = match parts.as_slice() {
        [first, tail @ ..] if !tail.is_empty() && model.components.contains_key(*first) => (&model.components[*first], tail),
        _ => (comp, &parts[..]),
    };
    let found = match rest {
        [id] => {
            c.terms.iter().any(|x| x.id == *id)
                || c.rules.iter().any(|x| x.id == *id)
                || c.machines.iter().any(|x| x.id == *id)
                || c.decisions.iter().any(|x| x.id == *id)
        }
        [owner, event] if owner.starts_with(|ch: char| ch.is_ascii_uppercase()) => {
            c.machines.iter().find(|m| m.id == *owner).is_some_and(|m| m.transitions.iter().any(|t| t.event == *event))
        }
        _ => c.rules.iter().any(|x| x.id == rest.join("/")),
    };
    if found { Ok(format!("{}/{}", c.id, rest.join("/"))) } else { Err(format!("`[[{r}]]` names nothing declared in `{}`", c.id)) }
}

/// Names (`comp/name`) this component cites from other components in its texts, with where.
fn cross_refs(comp: &Component) -> Vec<(String, String, u32)> {
    let mut refs: Vec<(String, String, u32)> = vec![];
    for (text, file, line) in explanations(comp) {
        for r in text_refs(text) {
            let first = r.split('/').next().unwrap_or_default();
            let local = comp.rules.iter().any(|x| x.id == first) || comp.machines.iter().any(|x| x.id == first);
            if !local {
                refs.push((r, file.to_string(), line));
            }
        }
    }
    refs.retain(|(n, _, _)| n.contains('/'));
    refs
}

fn check_dependencies(model: &Model, comp: &Component, out: &mut Vec<Diagnostic>) {
    let mut err = |file: &str, line: u32, code: &'static str, msg: String, warn: bool| {
        let pos = Pos { line, col: 1 };
        let mut d = if warn { Diagnostic::warning(pos, code, msg) } else { Diagnostic::error(pos, code, msg) };
        d.file = file.to_string();
        out.push(d);
    };
    for d in &comp.depends {
        if !model.components.contains_key(&d.component) {
            let known: Vec<&str> = model.components.keys().map(String::as_str).filter(|c| *c != comp.id).collect();
            err(&d.loc.file, d.loc.line, "P092", format!("there is no component `{}` (known: {})", d.component, known.join(", ")), false);
        }
    }
    let mut refs = cross_refs(comp);
    // `rests on other/decision`, `applies to other/decision` and `superseded by other/decision` need
    // `depends on other` (one naming no component is reported by its own check).
    let known = |l: &&crate::model::Link| l.path.split('/').next().is_some_and(|c| model.components.contains_key(c));
    for r in &comp.rules {
        for l in r.rests_on.iter().chain(&r.applies_to).filter(known) {
            refs.push((l.path.clone(), r.loc.file.clone(), l.line));
        }
        let line = r.props.iter().find(|p| p.name == "crosses").map_or(r.loc.line, |p| p.line);
        for entry in crate::boundaries::crosses(r).into_iter().filter(|e| e.split('/').count() == 3) {
            if entry.split('/').next().is_some_and(|c| model.components.contains_key(c)) {
                refs.push((entry, r.loc.file.clone(), line));
            }
        }
    }
    for d in &comp.decisions {
        // An inferred reverse edge places no new dependency on the old file.
        let me = format!("{}/{}", comp.id, d.id);
        let explicit = d.superseded_by.iter().filter(|l| !derived_link(model, &me, &l.path));
        for l in d.supersedes.iter().chain(explicit).filter(known) {
            refs.push((l.path.clone(), d.loc.file.clone(), l.line));
        }
    }
    for (name, file, line) in &refs {
        let other = name.split('/').next().unwrap_or_default();
        if other != comp.id && !comp.depends.iter().any(|d| d.component == other) {
            err(file, *line, "P091", format!("`{name}` belongs to `{other}`: add `{other}` to `depends` in the component's TOML file ({})", comp.id), false);
        }
    }
    for d in &comp.depends {
        let used = refs.iter().any(|(n, _, _)| n.split('/').next() == Some(d.component.as_str()));
        if !used && model.components.contains_key(&d.component) {
            err(&d.loc.file, d.loc.line, "W106", format!("`depends on {}` is never used: nothing here cites it", d.component), true);
        }
    }
}

/// The decision a `rests on` or `superseded by` names, if it names one.
pub fn find_decision<'a>(model: &'a Model, reference: &str) -> Option<&'a crate::model::Decision> {
    let [c, d] = reference.split('/').collect::<Vec<_>>()[..] else { return None };
    model.components.get(c)?.decisions.iter().find(|x| x.id == d)
}

/// Resolve append-only replacements after all files have loaded. Store immediate
/// successors, so a client can follow the whole history without editing old ADRs.
pub fn resolve_adrs(model: &mut Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    let mut successors = BTreeMap::new();
    for comp in model.components.values() {
        for d in &comp.decisions {
            let Some(link) = &d.supersedes else { continue };
            let me = format!("{}/{}", comp.id, d.id);
            let mut reject = |msg: String| {
                let mut error = Diagnostic::error(Pos { line: link.line, col: 1 }, "P095", msg);
                error.file = d.loc.file.clone();
                out.push(error);
            };
            let old = &link.path;
            match find_decision(model, old) {
                None => reject(format!("ADR `{me}` supersedes unknown decision `{old}`")),
                Some(_) if *old == me => reject(format!("ADR `{me}` cannot supersede itself")),
                Some(prior) if prior.status == "rejected" || prior.status == "superseded" => {
                    reject(format!("ADR `{me}` cannot supersede `{old}` because it is already {}", prior.status));
                }
                Some(_) => {
                    if let Some(first) = successors.get(old) {
                        reject(format!("ADR `{me}` conflicts with `{first}`: both replace `{old}`"));
                    } else {
                        successors.insert(old.clone(), me);
                    }
                }
            }
        }
    }
    let mut visited = BTreeSet::new();
    for start in successors.keys() {
        let mut current = start;
        let mut chain = BTreeSet::new();
        while let Some(next) = successors.get(current) {
            if !chain.insert(current) {
                let d = find_decision(model, current).unwrap();
                let mut error = Diagnostic::error(Pos { line: d.loc.line, col: 1 }, "P095",
                    format!("cyclic ADR replacement at `{current}`"));
                error.file = d.loc.file.clone();
                out.push(error);
                break;
            }
            if !visited.insert(current) {
                break;
            }
            current = next;
        }
    }
    for comp in model.components.values_mut() {
        for d in &mut comp.decisions {
            if let Some(path) = successors.remove(&format!("{}/{}", comp.id, d.id)) {
                d.status = "superseded".into();
                d.superseded_by = Some(crate::model::Link { path, line: d.loc.line });
            }
        }
    }
    out
}

fn derived_link(model: &Model, prior: &str, target: &str) -> bool {
    find_decision(model, target).and_then(|next| next.supersedes.as_ref())
        .is_some_and(|link| link.path == prior)
}

/// A rule rests on decisions that exist (P096); one resting on a superseded decision is warned
/// (W110), since the decision it was judged against no longer stands. A convention applies to a
/// decision that exists (P096), that stands (W110) and that some rule rests on (W117).
fn check_decisions(model: &Model, out: &mut Vec<Diagnostic>) {
    let diag = |out: &mut Vec<Diagnostic>, file: &str, line: u32, code: &'static str, msg: String| {
        let at = Pos { line, col: 1 };
        let mut d = if code.starts_with('W') { Diagnostic::warning(at, code, msg) } else { Diagnostic::error(at, code, msg) };
        d.file = file.to_string();
        out.push(d);
    };
    for comp in model.components.values() {
        for r in &comp.rules {
            for l in &r.rests_on {
                match find_decision(model, &l.path) {
                    None => diag(out, &r.loc.file, l.line, "P096", format!("`rests on {}` names no decision", l.path)),
                    Some(d) if d.status == "superseded" => {
                        let instead = d.superseded_by.as_ref().map(|s| format!(": rest on `{}` instead", s.path)).unwrap_or_default();
                        diag(out, &r.loc.file, l.line, "W110", format!("rule `{}` rests on `{}`, which is {}{instead}", r.id, l.path, d.status))
                    }
                    Some(_) => {}
                }
            }
            if let Some(l) = &r.applies_to {
                match find_decision(model, &l.path) {
                    None => diag(out, &r.loc.file, l.line, "P096", format!("`applies to {}` names no decision", l.path)),
                    Some(d) if d.status == "superseded" => {
                        let instead = d.superseded_by.as_ref().map(|s| format!(": apply it to `{}` instead", s.path)).unwrap_or_default();
                        diag(out, &r.loc.file, l.line, "W110", format!("convention `{}` applies to `{}`, which is {}{instead}", r.id, l.path, d.status))
                    }
                    Some(_) if crate::conventions::subjects(model, comp, r).is_empty() => {
                        let message = format!("convention `{}` applies to `{}`, and no rule rests on it: it has nothing to check and cannot pass", r.id, l.path);
                        diag(out, &r.loc.file, l.line, "W117", message)
                    }
                    Some(_) => {}
                }
            }
        }
    }
}

pub fn check(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    check_decisions(model, &mut out);
    for comp in model.components.values() {
        check_dependencies(model, comp, &mut out);
        for (text, file, line) in explanations(comp) {
            for r in text_refs(text) {
                if let Err(msg) = resolve_ref(model, comp, &r) {
                    let mut d = Diagnostic::error(Pos { line, col: 1 }, "P093", msg);
                    d.file = file.to_string();
                    out.push(d);
                }
            }
        }
    }
    out.extend(unused(model));
    out
}

/// Terms nothing cites: things a reader is asked to learn that no rule uses.
fn unused(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    let mut cited: BTreeSet<String> = BTreeSet::new();
    for comp in model.components.values() {
        for (text, _, _) in explanations(comp) {
            cited.extend(text_refs(text).iter().filter_map(|r| resolve_ref(model, comp, r).ok()));
        }
    }
    for comp in model.components.values() {
        for t in &comp.terms {
            if !cited.contains(&format!("{}/{}", comp.id, t.id)) {
                let mut d = Diagnostic::warning(Pos { line: t.loc.line, col: 1 }, "W107", format!("term `{}` is cited by no `[[{}]]`: say where it applies, or drop it", t.id, t.id));
                d.file = t.loc.file.clone();
                out.push(d);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the files of one component `x` give, with the method `unit` declared.
    fn diags(files: &[(&str, &str)]) -> Vec<String> {
        let mut sources: Vec<(String, String)> = vec![("probata.toml".into(), "[method.unit]\n".into())];
        sources.extend(files.iter().map(|(n, t)| (n.to_string(), t.to_string())));
        let (_, diags) = crate::analyze(&sources);
        diags.iter().map(|d| format!("{}@{}: {}", d.code, d.pos.line, d.message)).collect()
    }

    #[test]
    fn references_in_text_are_checked() {
        let feature = "Feature: Veto\n\n  @unit\n  Scenario: Never\n    When w\n    Then refuse\n\n  @unit\n  Scenario: Monitor\n    When w\n    Then refuse like [[never]], [[Gate/close]] and [[veto/never]], not like [[never/nope]]\n";
        let toml = "[machine.Gate]\nverify = [\"unit\"]\nstates = [\"open*\", \"shut!\"]\ntransitions = [{ event = \"close\", from = \"open\", to = \"shut\" }]\n";
        assert_eq!(diags(&[("veto.feature", feature), ("veto.toml", toml)]), ["P093@11: `[[never/nope]]` names nothing declared in `veto`"]);
    }

    #[test]
    fn rules_rest_on_the_decisions_that_stand() {
        let feature = "Feature: X\n\n  @unit\n  Scenario: R\n    Rests on: new-way\n    When w\n    Then hold\n";
        let old = "---\ntitle: Pay at once\n---\nSimple.\n";
        let new = "---\ntitle: Hold the payment\nsupersedes: old-way\n---\nTrust.\n";
        let files = [("x.feature", feature), ("adr/old-way.md", old), ("adr/new-way.md", new)];
        assert_eq!(diags(&files), Vec::<String>::new());
        let bad = feature.replace("Rests on: new-way", "Rests on: old-way\n    Rests on: nope");
        assert_eq!(
            diags(&[("x.feature", &bad), files[1], files[2]]),
            [
                "W110@5: rule `r` rests on `x/old-way`, which is superseded: rest on `x/new-way` instead",
                "P096@5: `rests on x/nope` names no decision",
            ]
        );
    }

    #[test]
    fn every_diagnostic_code_is_documented_once() {
        let mut in_src: BTreeSet<String> = BTreeSet::new();
        for f in std::fs::read_dir("src").unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
            let text = std::fs::read_to_string(f.path()).unwrap();
            for (i, _) in text.match_indices('"') {
                let code = text.get(i + 1..i + 5).unwrap_or_default();
                let tail = text.get(i + 5..i + 6).unwrap_or_default();
                if tail == "\"" && code.starts_with(['P', 'W', 'C', 'G']) && code[1..].chars().all(|c| c.is_ascii_digit()) {
                    in_src.insert(code.to_string());
                }
            }
        }
        let doc = std::fs::read_to_string("docs/reference.md").unwrap();
        let from = doc.find("## 15. Diagnostics").unwrap();
        let table = &doc[from..from + doc[from..].find("\n## 16.").unwrap_or(doc.len() - from)];
        let mut in_doc: Vec<String> = table.lines().filter_map(|l| l.strip_prefix("| `")).filter_map(|l| l.split('`').next()).map(str::to_string).collect();
        in_doc.sort();
        let unique: BTreeSet<String> = in_doc.iter().cloned().collect();
        assert_eq!(unique.len(), in_doc.len(), "a code is documented twice");
        assert_eq!(unique, in_src);
    }

    #[test]
    fn a_term_no_text_cites_is_reported() {
        let feature = "Feature: X\n\n  @unit\n  Scenario: R\n    When w\n    Then make a [[plan]]\n";
        let toml = "[term.plan]\nsays = \"A plan.\"\n\n[term.unused]\nsays = \"Nothing cites it.\"\n";
        assert_eq!(diags(&[("x.feature", feature), ("x.toml", toml)]), ["W107@4: term `unused` is cited by no `[[unused]]`: say where it applies, or drop it"]);
    }
}
