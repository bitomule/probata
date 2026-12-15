//! The part of a test file an adequacy judgement rests on: the function a `spec:` mark names, the
//! helpers of the same file it names, called or passed as a value (and the helpers they name), and
//! everything of the file outside its functions (imports, constants, fixtures). Only where that is
//! reliable: a file whose functions cannot all be delimited, a function that takes fixtures by name,
//! or a test that uses a macro the file defines is used whole.

use std::collections::BTreeSet;

/// One function of a file: its name and the lines it spans, from its first attribute or decorator
/// to its last line, 0-based and inclusive.
#[derive(Debug, Clone, PartialEq)]
struct Function {
    name: String,
    start: usize,
    end: usize,
    params: String,
    macro_rules: bool,
}

const KEYWORDS: [&str; 5] = ["fn", "func", "def", "function", "macro_rules!"];

/// The extensions of the languages whose functions end where their braces balance.
pub const BRACED: &[&str] = &["rs", "swift", "go", "js", "mjs", "ts", "tsx", "jsx", "kt", "java", "c", "cc", "cpp", "h", "m"];

/// The extensions of the languages whose functions end where their indentation does.
pub const INDENTED: &[&str] = &["py"];

fn braces(path: &str) -> Option<bool> {
    let ext = path.rsplit_once('.').map(|x| x.1)?;
    if BRACED.contains(&ext) {
        Some(true)
    } else if INDENTED.contains(&ext) {
        Some(false)
    } else {
        None
    }
}

/// `fn name`, `pub async fn name`, `def name`, `func name`, `function name`, `macro_rules! name`.
fn declared(line: &str) -> Option<(String, String, bool)> {
    let words: Vec<&str> = line.split(|c: char| c.is_whitespace()).filter(|w| !w.is_empty()).collect();
    let at = words.iter().position(|w| KEYWORDS.contains(w))?;
    if words[..at].iter().any(|w| !matches!(*w, "pub" | "pub(crate)" | "async" | "static" | "private" | "public" | "export" | "unsafe" | "const" | "override" | "@objc" | "fileprivate" | "internal" | "suspend")) {
        return None;
    }
    let macro_rules = words[at] == "macro_rules!";
    let rest = words.get(at + 1)?;
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if name.is_empty() {
        return None;
    }
    let params = line.split_once('(').map(|x| x.1).unwrap_or_default();
    let params = params.split_once(')').map_or(params, |x| x.0).to_string();
    Some((name, params, macro_rules))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The last line of a brace-delimited body opening at or after `from`, counting braces outside
/// strings and `//` comments; `None` when they never balance.
fn brace_end(lines: &[&str], from: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut opened = false;
    for (i, line) in lines.iter().enumerate().skip(from) {
        let mut quote: Option<char> = None;
        let mut prev = ' ';
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match quote {
                Some(q) if c == q && prev != '\\' => quote = None,
                Some(_) => {}
                None if c == '"' || c == '`' => quote = Some(c),
                None if c == '/' && chars.peek() == Some(&'/') => break,
                None if c == '{' => {
                    depth += 1;
                    opened = true;
                }
                None if c == '}' => depth -= 1,
                None => {}
            }
            prev = c;
        }
        if depth < 0 {
            return None;
        }
        if opened && depth == 0 {
            return Some(i);
        }
    }
    None
}

/// Every function of a file, or `None` when one of them cannot be delimited.
fn functions(path: &str, lines: &[&str]) -> Option<Vec<Function>> {
    let brace = braces(path)?;
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let Some((name, params, macro_rules)) = declared(lines[i]) else {
            i += 1;
            continue;
        };
        let mut start = i;
        while start > 0 && matches!(lines[start - 1].trim_start().chars().next(), Some('#' | '@')) && !lines[start - 1].trim_start().starts_with("# ") {
            start -= 1;
        }
        let end = if brace {
            brace_end(lines, i)?
        } else {
            let base = indent(lines[i]);
            let mut end = i;
            for (j, l) in lines.iter().enumerate().skip(i + 1) {
                if l.trim().is_empty() {
                    continue;
                }
                if indent(l) <= base {
                    break;
                }
                end = j;
            }
            end
        };
        out.push(Function { name, start, end, params, macro_rules });
        i = if brace { end + 1 } else { i + 1 };
    }
    Some(out)
}

/// What a mark at `mark_line` (1-based) makes an adequacy judgement rest on: the marked function
/// with its same-file helpers and the file's lines outside every function. `None` means the whole
/// file: no function follows the mark within eight lines, the file's functions cannot all be
/// delimited, the function takes fixtures by name, or a kept function names a macro the file
/// defines, whose expansion can name helpers the source never spells out.
pub fn slice(path: &str, text: &str, mark_line: u32) -> Option<(String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let fns = functions(path, &lines)?;
    let at = mark_line as usize;
    let marked = fns.iter().position(|f| f.start >= at && f.start < at + 8)?;
    if braces(path) == Some(false) && fns[marked].params.split(',').map(str::trim).any(|p| !p.is_empty() && p != "self") {
        return None;
    }
    let mut keep: BTreeSet<usize> = BTreeSet::new();
    let mut queue = vec![marked];
    let mut seen = BTreeSet::new();
    while let Some(k) = queue.pop() {
        if !seen.insert(k) {
            continue;
        }
        let f = &fns[k];
        if f.macro_rules {
            return None;
        }
        keep.extend(f.start..=f.end);
        let body = lines[f.start..=f.end].join("\n");
        queue.extend(fns.iter().enumerate().filter(|(_, g)| names(&body, &g.name)).map(|(j, _)| j));
    }
    let inside: BTreeSet<usize> = fns.iter().flat_map(|f| f.start..=f.end).collect();
    let common: Vec<&str> = lines.iter().enumerate().filter(|(i, _)| !inside.contains(i)).map(|(_, l)| *l).collect();
    let mut part: Vec<&str> = keep.iter().map(|i| lines[*i]).collect();
    part.push("");
    part.extend(common);
    Some((fns[marked].name.clone(), part.join("\n")))
}

/// Whether a body names a function or a macro as a whole word, called (`name(`, `name!(`) or as a
/// value (`for_each(name)`, `&name`, `"name"`).
fn names(body: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    body.match_indices(name).any(|(i, _)| !body[..i].chars().last().is_some_and(word) && !body[i + name.len()..].chars().next().is_some_and(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST: &str = "use crate::cart;\n\nconst LIMIT: u32 = 3;\n\nfn assert_total(t: u32) {\n    assert_eq!(t, LIMIT);\n}\n\n// spe\x63: shop/total [unit]\n#[test]\nfn total() {\n    assert_total(cart::total());\n}\n\n// spe\x63: shop/empty [unit]\n#[test]\nfn empty() {\n    let s = \"}\";\n    assert!(cart::empty(s));\n}\n";

    // spec: verification/results-say-what-they-rest-on/adequacy-follows-the-marked-test-function [unit]
    #[test]
    fn a_marked_function_brings_its_helpers_and_the_common_lines() {
        let (name, part) = slice("tests/cart.rs", RUST, 9).unwrap();
        assert_eq!(name, "total");
        assert!(part.contains("fn assert_total") && part.contains("fn total") && part.contains("const LIMIT"), "{part}");
        assert!(!part.contains("fn empty"), "{part}");
        let (name, part) = slice("tests/cart.rs", RUST, 15).unwrap();
        assert_eq!(name, "empty");
        assert!(!part.contains("fn assert_total") && !part.contains("fn total()"), "{part}");
    }

    // spec: verification/results-say-what-they-rest-on/the-slice-keeps-every-helper-a-test-names [unit]
    #[test]
    fn a_helper_passed_as_a_value_is_part_of_the_slice() {
        let src = "// spe\x63: c/r [unit]\n#[test]\nfn test() { [1].iter().for_each(check); }\nfn check(n: &i32) { assert_eq!(*n,1); }\n";
        let (name, part) = slice("t.rs", src, 1).unwrap();
        assert_eq!(name, "test");
        assert!(part.contains("fn check"), "{part}");
        let (_, without) = slice("t.rs", &src.replace("assert_eq!(*n,1);", ""), 1).unwrap();
        assert_ne!(part, without);
    }

    // spec: verification/results-say-what-they-rest-on/the-slice-keeps-every-helper-a-test-names [unit]
    #[test]
    fn every_definition_of_a_colliding_name_is_part_of_the_slice() {
        let src = "mod a {\n    pub fn check(n: i32) { assert_eq!(n, 1); }\n}\nmod b {\n    pub fn check(n: i32) { assert_eq!(n, 2); }\n}\n\n// spe\x63: c/r [unit]\n#[test]\nfn uses() {\n    a::check(1);\n}\n";
        let (_, part) = slice("t.rs", src, 8).unwrap();
        assert!(part.contains("assert_eq!(n, 1)") && part.contains("assert_eq!(n, 2)"), "{part}");
        let (_, without) = slice("t.rs", &src.replace("assert_eq!(n, 2);", ""), 8).unwrap();
        assert_ne!(part, without);
    }

    // spec: verification/results-say-what-they-rest-on/the-slice-keeps-every-helper-a-test-names [unit]
    #[test]
    fn a_test_that_uses_a_macro_of_its_file_counts_whole() {
        let src = "macro_rules! check {\n    ($n:expr) => { assert_eq!($n, 1) };\n}\n\n// spe\x63: c/r [unit]\n#[test]\nfn uses() {\n    check!(1);\n}\n\n// spe\x63: c/other [unit]\n#[test]\nfn other() {\n    assert!(true);\n}\n";
        assert_eq!(slice("t.rs", src, 5), None);
        let (name, part) = slice("t.rs", src, 11).unwrap();
        assert_eq!(name, "other");
        assert!(!part.contains("check!(1)") && !part.contains("macro_rules!"), "{part}");
    }

    // spec: verification/results-say-what-they-rest-on/adequacy-follows-the-marked-test-function [unit]
    #[test]
    fn the_whole_file_is_used_where_slicing_is_not_reliable() {
        assert_eq!(slice("tests/cart.rs", &RUST.replace("    assert_total(cart::total());\n}\n", "    assert_total(cart::total());\n"), 9), None);
        assert_eq!(slice("tests/cart.txt", RUST, 9), None);
        assert_eq!(slice("tests/cart.rs", "// spe\x63: shop/total [unit]\n\n\n\n\n\n\n\n\n\nfn late() {}\n", 1), None);
        let py = "import cart\n\n# spe\x63: shop/total [unit]\ndef test_total(basket):\n    assert cart.total(basket) == 3\n";
        assert_eq!(slice("tests/test_cart.py", py, 3), None);
        let py = "import cart\n\ndef check(t):\n    assert t == 3\n\n# spe\x63: shop/total [unit]\ndef test_total():\n    check(cart.total())\n\ndef test_other():\n    assert True\n";
        let (_, part) = slice("tests/test_cart.py", py, 6).unwrap();
        assert!(part.contains("def check") && !part.contains("test_other"), "{part}");
    }
}
