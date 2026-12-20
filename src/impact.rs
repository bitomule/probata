// implements: discovery
//! Implementation links share the content-addressed scanner with test marks.
//! The private discriminator cannot be a method (method names are kebab-case).
use crate::coverage::Mark;
use crate::model::Model;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const IMPLEMENTATION: &str = "@implements";
pub type Index = BTreeMap<String, BTreeSet<String>>;

/// What an `implements:` mark may follow, with more of the same characters allowed after it
/// (`///`, `/**`, `##`).
pub const OPENERS: &[&str] = &["//!", "//", "#", "--", "/*!", "/*", "*", "<!--", ";"];

/// The references of a line's `implements:` mark, and where they start in the line.
fn implements_refs(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let rest = OPENERS
        .iter()
        .find_map(|prefix| trimmed.strip_prefix(prefix)?.trim_start_matches(['/', '*', '!', '#', '-', ';']).trim_start().strip_prefix("implements:"))?;
    let rest = rest.trim_end();
    let rest = crate::coverage::MARK_CLOSERS.iter().fold(rest, |rest, closer| rest.trim_end_matches(closer)).trim();
    Some((rest.as_ptr() as usize - line.as_ptr() as usize, rest))
}

/// The byte range of the references a line's `implements:` mark names.
pub fn mark_spans(line: &str) -> Vec<(usize, usize)> {
    implements_refs(line).filter(|(_, r)| !r.is_empty()).map(|(s, r)| (s, s + r.len())).into_iter().collect()
}

pub fn scan(file: &str, text: &str) -> Vec<Mark> {
    let mut links = vec![];
    for (n, line) in text.lines().enumerate() {
        let Some((_, rest)) = implements_refs(line) else {
            continue;
        };
        let mut refs = rest.split_whitespace().peekable();
        if refs.peek().is_none() {
            refs = "!empty".split_whitespace().peekable();
        }
        for name in refs {
            // Invalid tokens are still indexed, so warm and cold diagnostics agree.
            let reference = if name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'/'))
            {
                name
            } else {
                "!invalid"
            };
            links.push(Mark {
                file: file.into(),
                line: n as u32 + 1,
                method: Some(IMPLEMENTATION.into()),
                reference: reference.into(),
            });
        }
    }
    links
}

/// What a mark binds: its file, or the section of a Markdown file it sits in
/// (`docs/design.md#States > Closing`). A mark before the first heading binds the file.
pub fn bound(root: &std::path::Path, m: &Mark, texts: &mut HashMap<String, String>) -> String {
    if !crate::sections::is_markdown(&m.file) {
        return m.file.clone();
    }
    let text = texts.entry(m.file.clone()).or_insert_with(|| {
        crate::folder::read(root, &m.file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    });
    bound_in(&m.file, text, m.line)
}

/// `bound` for a mark on `line` of `file`, whose text is `text`.
pub fn bound_in(file: &str, text: &str, line: u32) -> String {
    match crate::sections::is_markdown(file).then(|| crate::sections::of_line(text, line)).flatten() {
        Some(section) => crate::sections::join(file, &section),
        None => file.to_string(),
    }
}

/// Whether `file` is bound by an entry of `bound`: whole, or through one of its sections.
pub fn binds(bound: &BTreeSet<String>, file: &str) -> bool {
    bound.contains(file) || bound.iter().any(|b| crate::sections::split(b).0 == file)
}

pub fn resolve(model: &Model, m: &Mark) -> Result<(), String> {
    if model.components.contains_key(&m.reference)
        || crate::verify::find_rule(model, &m.reference).is_some()
    {
        Ok(())
    } else {
        Err(format!(
            "{}:{}: invalid implements reference `{}`: expected component or component/rule",
            m.file, m.line, m.reference
        ))
    }
}

pub fn expand(model: &Model, direct: &Index) -> Index {
    let mut out = Index::new();
    for c in model.components.values() {
        // Parents precede children in the model.
        for r in &c.rules {
            let id = format!("{}/{}", c.id, r.id);
            let mut files = match &r.parent {
                Some(parent) => out.get(parent),
                None => direct.get(&c.id),
            }
            .cloned()
            .unwrap_or_default();
            if let Some(extra) = direct.get(&id) {
                files.extend(extra.iter().cloned());
            }
            if !files.is_empty() {
                out.insert(id, files);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_implements_mark_opens_like_a_spec_mark() {
        for opener in ["//", "///", "//!", "/*", "/**", "/*!", "#", "##", "--", ";;", " *", "<!--"] {
            let line = format!("{opener} implements: shop/price");
            assert_eq!(scan("f", &line).len(), 1, "{opener}");
        }
        for not in ["let x = 1; // implements: shop/price", "implements: shop/price", "\"// implements: a/b\""] {
            assert!(scan("f", not).is_empty(), "{not}");
        }
    }
}
