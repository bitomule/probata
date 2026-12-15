//! `probata fmt`: one canonical layout, no options.
//!
//! - 2-space indent, one fact per line, `;` always, except in the forms written without it: a
//!   rule or an ADR (`rule "Title" { name: value … }`, one property per line), a runner
//!   declaration and a component block.
//! - Every block opens with `{` at the end of its line and closes with `}` on its own line,
//!   however short: lengthening a text never changes the shape of its block.
//! - Top-level blocks are separated by one blank line. Elsewhere a blank line the author left
//!   (one at most) is kept; none right after `{` or before `}`.
//! - Comments are kept: own-line ones before their statement, trailing ones after it.
//! - Columns are never aligned, so a change never touches neighbouring lines.

use crate::render;
use crate::syntax::{BLANK, File, Item, Stmt};

pub fn format(file: &File) -> String {
    let mut out = String::new();
    let mut prev_was_block = false;
    for (i, s) in file.stmts.iter().enumerate() {
        let is_block = s.body.is_some() || s.props.as_ref().is_some_and(|p| !p.is_empty() || matches!(s.keyword(), Some("rule" | "adr" | "boundary")));
        if i > 0 && (s.blank_before || is_block || prev_was_block) {
            out.push('\n');
        }
        stmt(file, s, 0, &mut out);
        prev_was_block = is_block;
    }
    if let Some((_, rest)) = file.dangling.iter().find(|(l, _)| *l == 0) {
        if !out.is_empty() {
            out.push('\n');
        }
        for c in rest {
            out.push_str(&comment(c));
            out.push('\n');
        }
    }
    out
}

fn comment(text: &str) -> String {
    if text.is_empty() { "#".to_string() } else { format!("# {text}") }
}

fn pad(depth: usize) -> String {
    "  ".repeat(depth)
}

fn trailing(s: &Stmt) -> String {
    s.trailing.as_deref().map(|t| format!("  {}", comment(t))).unwrap_or_default()
}

fn stmt(file: &File, s: &Stmt, depth: usize, out: &mut String) {
    let ind = pad(depth);
    for c in &s.leading {
        if c == BLANK {
            out.push('\n');
        } else {
            out.push_str(&format!("{ind}{}\n", comment(c)));
        }
    }
    let head = render::join(&s.head);
    let inner_dangling = file.dangling.iter().find(|(l, _)| *l == s.end_line && *l != 0).map(|(_, c)| c);
    // A rule, an ADR, or a runner with settings: `head {`, one `name: value` per line, `}`.
    if let Some(items) = s.props.as_ref().filter(|p| !p.is_empty() || matches!(s.keyword(), Some("rule" | "adr" | "boundary"))) {
        out.push_str(&format!("{ind}{head} {{\n"));
        let mut scopes = false;
        for child in s.body.iter().flatten().filter(|x|x.keyword()==Some("scope")) {
            scopes=true;
            stmt(file,child,depth+1,out);
        }
        if scopes && !items.is_empty() {out.push('\n');}
        props(items, depth + 1, out);
        for (i, child) in s.body.iter().flatten().filter(|x|x.keyword()!=Some("scope")).enumerate() {
            if i > 0 || scopes || !items.is_empty() { out.push('\n'); }
            stmt(file, child, depth + 1, out);
        }
        if let Some(cs) = inner_dangling {
            for c in cs {
                out.push_str(&format!("{}{}\n", pad(depth + 1), comment(c)));
            }
        }
        out.push_str(&format!("{ind}}}{}\n", trailing(s)));
        return;
    }
    let Some(body) = &s.body else {
        let end = if s.bare { "" } else { ";" };
        out.push_str(&format!("{ind}{head}{end}{}\n", trailing(s)));
        return;
    };
    out.push_str(&format!("{ind}{head} {{\n"));
    for (i, c) in body.iter().enumerate() {
        if i > 0 && c.blank_before {
            out.push('\n');
        }
        stmt(file, c, depth + 1, out);
    }
    if let Some(cs) = inner_dangling {
        for c in cs {
            out.push_str(&format!("{}{}\n", pad(depth + 1), comment(c)));
        }
    }
    out.push_str(&format!("{ind}}}{}\n", trailing(s)));
}

/// `name: value` entries, one per line.
fn props(items: &[Item], depth: usize, out: &mut String) {
    let ind = pad(depth);
    for (i, it) in items.iter().enumerate() {
        if i > 0 && it.blank_before {
            out.push('\n');
        }
        for c in &it.leading {
            if c == BLANK {
                out.push('\n');
            } else {
                out.push_str(&format!("{ind}{}\n", comment(c)));
            }
        }
        let tail = it.trailing.as_deref().map(|t| format!("  {}", comment(t))).unwrap_or_default();
        out.push_str(&format!("{ind}{}: {}{tail}\n", it.name, render::join(&it.value)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Builder, Model};
    use crate::syntax::parse;

    fn fmt(src: &str) -> String {
        let f = parse(src);
        assert!(f.errors.is_empty(), "{:?}", f.errors);
        format(&f)
    }

    /// The model, without locations, as JSON: formatting must never change it.
    fn meaning(src: &str) -> serde_json::Value {
        fn strip(v: &mut serde_json::Value) {
            match v {
                serde_json::Value::Object(m) => {
                    m.remove("loc");
                    m.remove("files");
                    m.remove("file");
                    m.remove("line");
                    m.values_mut().for_each(strip);
                }
                serde_json::Value::Array(a) => a.iter_mut().for_each(strip),
                _ => {}
            }
        }
        let mut model = Model::default();
        let mut b = Builder::new(&mut model, "x.probata");
        b.file(&parse(src));
        let mut v = serde_json::to_value(&model).unwrap();
        strip(&mut v);
        v
    }

    #[test]
    fn messy_input_becomes_canonical() {
        let src = "component  disk-gate ;\nmachine Gate { states open*, shut! ;\n      close: open -> shut; }\nterm peak {\n\n says \"The most disk.\";\n}\n";
        let want = "component disk-gate;\n\nmachine Gate {\n  states open*, shut!;\n  close: open -> shut;\n}\n\nterm peak {\n  says \"The most disk.\";\n}\n";
        assert_eq!(fmt(src), want);
    }

    #[test]
    fn keeps_comments_and_one_blank_line() {
        let src = "# header\ncomponent x;\n\n\n\nowns a/;  # the code\nowns b/;\n\n# a machine\nmachine M {\n  states a*, b!;  # * initial\n\n\n  go: a -> b [when ready];\n  # nothing else\n}\n";
        let want = "# header\ncomponent x;\n\nowns a/;  # the code\nowns b/;\n\n# a machine\nmachine M {\n  states a*, b!;  # * initial\n\n  go: a -> b [when ready];\n  # nothing else\n}\n";
        assert_eq!(fmt(src), want);
    }

    #[test]
    // spec: formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/formatting-is-stable [unit]
    fn idempotent_and_meaning_preserving_on_examples() {
        // Relative to the working directory: the package root under Bazel's runfiles.
        let dir = std::path::PathBuf::from("examples");
        let mut n = 0;
        for f in crate::spec_files(&[dir]) {
            let src = std::fs::read_to_string(&f).unwrap();
            let once = fmt(&src);
            assert_eq!(fmt(&once), once, "not idempotent: {}", f.display());
            assert_eq!(meaning(&src), meaning(&once), "meaning changed: {}", f.display());
            n += 1;
        }
        assert!(n >= 1, "no example specs found");
    }

    #[test]
    fn forms_without_semicolons_become_canonical() {
        let src = "component  x {owns \"App/\"   owns not \"App/Gen/\"}\nmethod e2e;\nmethod unit;\nrunner e2e \"tools/e2e\"\nrunner unit \"tools/unit\" { test: [\"--config=testing\"] }\nrule \"Opens\"{when:\"app://x\" then:\"it opens\";\n\n\n verify:  [e2e,unit]  # both\n}\n";
        let want = "component x {\n  owns \"App/\"\n  owns not \"App/Gen/\"\n}\n\nmethod e2e;\nmethod unit;\nrunner e2e \"tools/e2e\"\n\nrunner unit \"tools/unit\" {\n  test: [\"--config=testing\"]\n}\n\nrule \"Opens\" {\n  when: \"app://x\"\n  then: \"it opens\"\n\n  verify: [e2e, unit]  # both\n}\n";
        assert_eq!(fmt(src), want);
        assert_eq!(fmt(want), want);
        assert_eq!(meaning(src), meaning(want));
    }

    #[test]
    fn a_comment_apart_stays_apart() {
        let src = "component x;\n\n# about the file\n\n# about plan\nterm plan {\n  says \"A plan.\";\n}\n";
        assert_eq!(fmt(src), src);
    }

    #[test]
    fn escapes_round_trip() {
        let src = "component x;\n\nterm r {\n  says \"say \\\"hi\\\" and \\\\ back\";\n}\n";
        assert_eq!(fmt(src), src);
    }
}
