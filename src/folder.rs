//! The files of a project folder and the bytes they are read as. The same folder gives the same
//! files and bytes on every system, with or without a git repository.

use std::path::Path;

/// Where a file counts as text: no NUL byte in its first 8000 bytes, as git decides.
const SNIFF: usize = 8000;

/// The ignore file of Probata: gitignore syntax, read in every folder of the project.
pub const IGNORE_FILE: &str = ".probataignore";

/// A file's bytes as fingerprints read them: a text file with each `\r\n` as `\n`, a binary
/// file as it is.
pub fn normalized(bytes: Vec<u8>) -> Vec<u8> {
    if bytes[..bytes.len().min(SNIFF)].contains(&0) || !bytes.windows(2).any(|w| w == b"\r\n") {
        return bytes;
    }
    let mut out = Vec::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        if !(b == b'\r' && bytes.get(i + 1) == Some(&b'\n')) {
            out.push(b);
        }
    }
    out
}

/// The normalized bytes of the file `f` of `root`.
pub fn read(root: &Path, f: &str) -> std::io::Result<Vec<u8>> {
    std::fs::read(root.join(f)).map(normalized)
}

/// The files that count under `root`, as `/` paths in byte order: every file the walk finds,
/// except what `.gitignore` or `.probataignore` files below `root` ignore (a `.gitignore` counts
/// with no repository too), anything inside `.git`, and any file that is not a regular file or a
/// link to one. The user's global git ignore, `.git/info/exclude` and the ignore files above
/// `root` are not read: they differ between machines.
pub fn files(root: &Path) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let walk = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .git_ignore(true)
        .require_git(false)
        .add_custom_ignore_filename(IGNORE_FILE)
        .hidden(false)
        .follow_links(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    for entry in walk {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", root.display()))?;
        if !std::fs::metadata(entry.path()).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else { continue };
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        let Some(parts) = parts else { return Err(format!("{} is not valid UTF-8", rel.display())) };
        out.push(parts.join("/"));
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::normalized;

    fn unescaped(quoted: &str) -> Vec<u8> {
        let mut out = vec![];
        let mut chars = quoted.trim().trim_matches('"').chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c as u8);
                continue;
            }
            out.push(match chars.next() {
                Some('r') => b'\r',
                Some('n') => b'\n',
                Some('0') => 0,
                other => panic!("unknown escape {other:?}"),
            });
        }
        out
    }

    #[test]
    fn the_examples_of_the_reference_are_what_the_code_reads() {
        let doc = include_str!("../docs/reference.md");
        let block = doc.split("```normalization\n").nth(1).and_then(|b| b.split("```").next()).expect("a normalization block");
        let examples: Vec<_> = block.lines().map(|l| l.split_once("->").expect("input -> output")).collect();
        assert!(examples.len() >= 3);
        for (input, output) in examples {
            assert_eq!(normalized(unescaped(input)), unescaped(output), "{input}");
        }
    }

    #[test]
    fn crlf_is_read_as_lf_in_text_and_left_in_binary() {
        assert_eq!(normalized(b"a\r\nb\r\n".to_vec()), b"a\nb\n");
        assert_eq!(normalized(b"a\rb\r\r\n".to_vec()), b"a\rb\r\n");
        assert_eq!(normalized(b"\0a\r\n".to_vec()), b"\0a\r\n");
    }
}
