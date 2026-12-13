// implements: discovery
//! Implementation links share the content-addressed scanner with test marks.
//! The private discriminator cannot be a method (method names are kebab-case).
use crate::coverage::Mark;
use crate::model::Model;
use std::collections::{BTreeMap, BTreeSet};

pub const IMPLEMENTATION: &str = "@implements";
pub type Index = BTreeMap<String, BTreeSet<String>>;

pub fn scan(file: &str, text: &str) -> Vec<Mark> {
    let mut links = vec![];
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_start();
        let Some(rest) = ["//!", "//", "#", "--", "/*!", "/*", "*", "<!--", ";"]
            .iter()
            .find_map(|prefix| {
                line.strip_prefix(prefix)?
                    .trim_start()
                    .strip_prefix("implements:")
            })
        else {
            continue;
        };
        let rest = rest
            .trim_end()
            .trim_end_matches("*/")
            .trim_end_matches("-->")
            .trim();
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
