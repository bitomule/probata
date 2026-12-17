// implements: discovery
//! Sections of a Markdown file, found by their headings and without reading any other language:
//! an `implements:` mark under a heading binds that section only.
//!
//! Only `#` headings count (not underlined ones), and a line inside a fenced code block is never a
//! heading. A section is named by the titles of its headings, as `States > Closing`, and a file's
//! section as `docs/design.md#States > Closing`.

/// A heading of a Markdown file.
pub struct Heading {
    /// Its line, counted from zero.
    pub line: usize,
    pub level: usize,
    pub title: String,
}

/// Whether `file` is a Markdown file, which is the only kind whose marks bind a section.
pub fn is_markdown(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// The file and the section a path names: `docs/design.md#States` is a section, anything else a
/// file.
pub fn split(path: &str) -> (&str, Option<&str>) {
    match path.split_once('#') {
        Some((file, section)) if is_markdown(file) => (file, Some(section)),
        _ => (path, None),
    }
}

/// The path of a section of `file`.
pub fn join(file: &str, section: &str) -> String {
    format!("{file}#{section}")
}

fn fence(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3).then_some((c, n))
}

fn heading(line: &str) -> Option<(usize, String)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let level = t.chars().take_while(|c| *c == '#').count();
    let rest = t[level..].trim_end();
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let title = rest.trim();
    let closed = title.trim_end_matches('#');
    let title = if closed.is_empty() || closed.ends_with([' ', '\t']) { closed.trim() } else { title };
    Some((level, title.to_string()))
}

/// Every heading of `text`, in order.
pub fn headings(text: &str) -> Vec<Heading> {
    let mut out = vec![];
    let mut open: Option<(char, usize)> = None;
    for (line, text) in text.lines().enumerate() {
        match (open, fence(text)) {
            (Some((c, n)), Some((d, m))) if c == d && m >= n && text.trim().chars().all(|x| x == c) => open = None,
            (Some(_), _) => {}
            (None, Some(f)) => open = Some(f),
            (None, None) => {
                if let Some((level, title)) = heading(text) {
                    out.push(Heading { line, level, title });
                }
            }
        }
    }
    out
}

/// The titles of the headings above each heading, the heading's own last.
fn paths(headings: &[Heading]) -> Vec<String> {
    let mut stack: Vec<&Heading> = vec![];
    headings
        .iter()
        .map(|h| {
            while stack.last().is_some_and(|top| top.level >= h.level) {
                stack.pop();
            }
            stack.push(h);
            stack.iter().map(|s| s.title.as_str()).collect::<Vec<_>>().join(" > ")
        })
        .collect()
}

/// The section a mark on `line` (counted from one) sits in: the innermost heading above it.
/// `None` before the first heading, where a mark binds the whole file.
pub fn of_line(text: &str, line: u32) -> Option<String> {
    let all = headings(text);
    let at = all.iter().rposition(|h| h.line + 1 <= line as usize)?;
    paths(&all).swap_remove(at).into()
}

/// The text of the section `name`, from its heading to the next heading of the same level or a
/// higher one, with its subsections. Sections that share a name are read together. `None` when
/// the file has no such section.
pub fn body(text: &str, name: &str) -> Option<String> {
    let all = headings(text);
    let names = paths(&all);
    let lines: Vec<&str> = text.lines().collect();
    let found: Vec<String> = all
        .iter()
        .enumerate()
        .filter(|(i, _)| names[*i] == name)
        .map(|(i, h)| {
            let end = all[i + 1..].iter().find(|n| n.level <= h.level).map_or(lines.len(), |n| n.line);
            lines[h.line..end].join("\n")
        })
        .collect();
    (!found.is_empty()).then(|| found.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "intro\n# Design\ntext\n## States\nstates\n### Closing\nclosing\n## Costs\ncosts\n# Notes\nnotes\n";

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section [unit]
    #[test]
    fn a_section_runs_to_the_next_heading_of_its_level_or_a_higher_one() {
        assert_eq!(body(DOC, "Design > States").unwrap(), "## States\nstates\n### Closing\nclosing");
        assert_eq!(body(DOC, "Design > States > Closing").unwrap(), "### Closing\nclosing");
        assert_eq!(body(DOC, "Design").unwrap(), "# Design\ntext\n## States\nstates\n### Closing\nclosing\n## Costs\ncosts");
        assert_eq!(body(DOC, "Notes").unwrap(), "# Notes\nnotes");
        assert!(body(DOC, "Design > Nothing").is_none());
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-under-a-heading-binds-that-section [unit]
    #[test]
    fn a_mark_sits_in_its_innermost_section() {
        assert_eq!(of_line(DOC, 7).as_deref(), Some("Design > States > Closing"));
        assert_eq!(of_line(DOC, 9).as_deref(), Some("Design > Costs"));
        assert_eq!(of_line(DOC, 4).as_deref(), Some("Design > States"));
        assert_eq!(of_line(DOC, 2).as_deref(), Some("Design"));
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-mark-before-the-first-heading-binds-the-whole-file [unit]
    #[test]
    fn a_mark_before_the_first_heading_binds_the_file() {
        assert_eq!(of_line(DOC, 1), None);
        assert_eq!(of_line("no headings\nat all\n", 2), None);
    }

    // spec: discovery/a-mark-inside-a-markdown-section-binds-only-that-section/a-hash-inside-a-code-block-is-not-a-heading [unit]
    #[test]
    fn a_hash_in_a_code_block_is_not_a_heading() {
        let doc = "# A\n```sh\n# not a heading\n```\n~~~\n## nor this\n~~~\n## B\nb\n";
        let titles: Vec<_> = headings(doc).into_iter().map(|h| h.title).collect();
        assert_eq!(titles, ["A", "B"]);
        assert_eq!(body(doc, "A").unwrap(), doc.trim_end());
        assert_eq!(body(doc, "A > B").unwrap(), "## B\nb");
    }

    #[test]
    fn headings_follow_the_markdown_rules_for_hashes() {
        let doc = "#NoSpace\n####### seven\n    # indented\n#\n## Closed ##\n### C# notes\n";
        let found: Vec<_> = headings(doc).into_iter().map(|h| (h.level, h.title)).collect();
        assert_eq!(found, [(1, String::new()), (2, "Closed".into()), (3, "C# notes".into())]);
    }

    #[test]
    fn only_a_markdown_path_names_a_section() {
        assert_eq!(split("docs/a.md#States > Closing"), ("docs/a.md", Some("States > Closing")));
        assert_eq!(split("src/a#b.rs"), ("src/a#b.rs", None));
        assert_eq!(split("docs/a.md"), ("docs/a.md", None));
        assert_eq!(join("docs/a.md", "States"), "docs/a.md#States");
    }
}
