//! The files of a project folder and the bytes they are read as. The same folder gives the same
//! files and bytes on every system, with or without a git repository.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// Where a file counts as text: no NUL byte in its first 8000 bytes, as git decides.
const SNIFF: usize = 8000;

/// The ignore file of Probata: gitignore syntax, read in every folder of the project.
pub const IGNORE_FILE: &str = ".probataignore";

/// What an operating system or an editor leaves in a folder and differs between machines. These
/// names do not count unless a `.probataignore` of the folder, or of one above it, names them
/// with `!`.
pub const DEFAULT_EXCLUSIONS: [&str; 9] = [".DS_Store", "Thumbs.db", "desktop.ini", ".idea/", ".vscode/", "*.swp", "*.swo", "*~", ".#*"];

/// The folder of Probata's own state, at any depth: ledger, runs and locks are not project files.
pub const STATE_DIR: &str = ".probata";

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

/// A spec's text as every source reads it: its bytes normalized, and valid UTF-8.
pub fn spec_text(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(normalized(bytes)).map_err(|e| format!("not valid UTF-8 ({e})"))
}

/// A proposed text as a source reads it: the same normalization a file on disk gets.
pub fn proposed_text(text: &str) -> String {
    String::from_utf8(normalized(text.as_bytes().to_vec())).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Decides from the text of ignore files which files the walk of a root skips, for a file that is
/// not on disk (a proposed one, one of a commit). Same order as [`files`]: every `.probataignore`
/// first, the deeper folder first, and only then the `.gitignore` files in the same order.
pub struct Ignores<'a> {
    text: Box<dyn Fn(&Path, &str) -> Option<String> + 'a>,
    folders: std::cell::RefCell<HashMap<(PathBuf, String), Option<Gitignore>>>,
}

impl<'a> Ignores<'a> {
    /// `text(folder, name)` is the text of the ignore file `name` of `folder`, a path relative to the root.
    pub fn new(text: impl Fn(&Path, &str) -> Option<String> + 'a) -> Self {
        Ignores { text: Box::new(text), folders: Default::default() }
    }

    fn matcher(&self, folder: &Path, name: &str) -> Option<Gitignore> {
        let mut folders = self.folders.borrow_mut();
        folders
            .entry((folder.to_path_buf(), name.to_string()))
            .or_insert_with(|| {
                let text = (self.text)(folder, name)?;
                let mut builder = GitignoreBuilder::new(if folder.as_os_str().is_empty() { Path::new(".") } else { folder });
                text.lines().for_each(|line| {
                    let _ = builder.add_line(None, line);
                });
                builder.build().ok()
            })
            .clone()
    }

    /// Whether the walk skips the file `rel`, a path relative to the root. As in git, nothing below
    /// an ignored folder comes back, whatever a later line says.
    pub fn skips(&self, rel: &Path) -> bool {
        let mut at = PathBuf::new();
        let parts: Vec<_> = rel.components().collect();
        for (i, part) in parts.iter().enumerate() {
            at.push(part);
            if self.ignored(&at, i + 1 < parts.len()) {
                return true;
            }
        }
        false
    }

    fn ignored(&self, entry: &Path, is_dir: bool) -> bool {
        for name in [IGNORE_FILE, ".gitignore"] {
            for folder in entry.ancestors().skip(1) {
                let Some(matcher) = self.matcher(folder, name) else { continue };
                let verdict = matcher.matched(entry, is_dir);
                if verdict.is_whitelist() {
                    return false;
                }
                if verdict.is_ignore() {
                    return true;
                }
            }
        }
        false
    }
}

/// The normalized bytes of the file `f` of `root`.
pub fn read(root: &Path, f: &str) -> std::io::Result<Vec<u8>> {
    std::fs::read(root.join(f)).map(normalized)
}

/// The `.probataignore` files above a default exclusion: whether one of them names it with `!`.
struct Reinclusions {
    root: PathBuf,
    defaults: Gitignore,
    folders: Mutex<HashMap<PathBuf, Option<Gitignore>>>,
}

impl Reinclusions {
    fn new(root: &Path) -> Self {
        let mut builder = GitignoreBuilder::new("/");
        for line in DEFAULT_EXCLUSIONS {
            let _ = builder.add_line(None, line);
        }
        Reinclusions { root: root.to_path_buf(), defaults: builder.build().unwrap_or_else(|_| Gitignore::empty()), folders: Mutex::new(HashMap::new()) }
    }

    fn kept(&self, path: &Path, is_dir: bool) -> bool {
        let Some(name) = path.file_name() else { return true };
        if !self.defaults.matched(Path::new("/").join(name), is_dir).is_ignore() {
            return true;
        }
        let mut folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        let mut at = path.parent();
        while let Some(folder) = at.filter(|f| f.starts_with(&self.root)) {
            let matcher = folders.entry(folder.to_path_buf()).or_insert_with(|| {
                let file = folder.join(IGNORE_FILE);
                let mut builder = GitignoreBuilder::new(folder);
                (file.is_file() && builder.add(&file).is_none()).then(|| builder.build().ok()).flatten()
            });
            if let Some(matcher) = matcher {
                let verdict = matcher.matched(path, is_dir);
                if verdict.is_whitelist() {
                    return true;
                }
                if verdict.is_ignore() {
                    return false;
                }
            }
            at = folder.parent();
        }
        false
    }
}

/// Every file that counts under `root`, as paths relative to it, in byte order, and the folders
/// `enter` refuses not entered at all. The rules are those of [`files`].
pub fn walk(root: &Path, enter: impl Fn(&OsStr) -> bool + Send + Sync + 'static) -> Vec<Result<PathBuf, String>> {
    let reinclusions = Reinclusions::new(root);
    let walker = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .git_ignore(true)
        .require_git(false)
        .add_custom_ignore_filename(IGNORE_FILE)
        .hidden(false)
        .follow_links(false)
        .filter_entry(move |e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            let name = e.file_name();
            name != ".git" && !(is_dir && (name == STATE_DIR || !enter(name))) && reinclusions.kept(e.path(), is_dir)
        })
        .build();
    let mut out = vec![];
    for entry in walker {
        match entry {
            Err(e) => out.push(Err(format!("cannot read {}: {e}", root.display()))),
            Ok(entry) if std::fs::metadata(entry.path()).is_ok_and(|m| m.is_file()) => {
                if let Ok(rel) = entry.path().strip_prefix(root) {
                    out.push(Ok(rel.to_path_buf()));
                }
            }
            Ok(_) => {}
        }
    }
    out
}

/// The files that count under `root`, as `/` paths in byte order. Every file the walk finds counts,
/// except:
///
/// - what a `.gitignore` or a `.probataignore` at or below `root` ignores, with a `.gitignore` read
///   with no repository too. Every `.probataignore` outranks every `.gitignore`, wherever each is;
///   among files of one name the deeper folder decides first, and in one file a later line
///   outranks an earlier one, so a `!` line of any `.probataignore` counts again what a
///   `.gitignore` ignores. The user's global git ignore,
///   `.git/info/exclude` and the ignore files above `root` are not read: they differ between
///   machines;
/// - the names of [`DEFAULT_EXCLUSIONS`], unless a `.probataignore` names them with `!`;
/// - anything inside `.git` or inside a folder named [`STATE_DIR`], at any depth;
/// - any entry that is not a regular file or a link to one. Links to folders are not followed.
///
/// A name that is not valid UTF-8 is an error, not a skipped file: it would change the fingerprints
/// on the machines that cannot see it.
pub fn files(root: &Path) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for rel in walk(root, |_| true) {
        let rel = rel?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        let Some(parts) = parts else { return Err(format!("{} is not valid UTF-8", rel.display())) };
        out.push(parts.join("/"));
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of files that is removed when it goes out of scope, a failed test included.
    pub struct Tree(pub PathBuf);

    impl Tree {
        pub fn new(name: &str, files: &[(&str, &str)]) -> Tree {
            let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
            let root = base.join(format!("probata-folder-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let tree = Tree(root);
            for (path, text) in files {
                tree.put(path, text.as_bytes());
            }
            tree
        }

        pub fn put(&self, path: &str, bytes: &[u8]) {
            let p = self.0.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn counted(tree: &Tree) -> Vec<String> {
        files(&tree.0).unwrap()
    }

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

    #[test]
    fn a_folder_named_probata_is_state_at_any_depth() {
        let tree = Tree::new("state", &[
            ("src/a.rs", "a"),
            (".probata/ledger/x/adequate/r.json", "{}"),
            (".probata/runs/results.json", "{}"),
            ("examples/shop/.probata/ledger/shop/methods/r/unit.json", "{}"),
            ("examples/shop/src/b.rs", "b"),
            ("specs/shop.probata", "component shop;\n"),
        ]);
        assert_eq!(counted(&tree), ["examples/shop/src/b.rs", "specs/shop.probata", "src/a.rs"]);
    }

    #[test]
    fn probataignore_outranks_gitignore_in_one_folder_and_the_deeper_folder_decides() {
        let tree = Tree::new("precedence", &[
            (".gitignore", "*.log\nbuild/\n"),
            (".probataignore", "!keep.log\n*.tmp\n"),
            ("keep.log", ""),
            ("drop.log", ""),
            ("scratch.tmp", ""),
            ("build/out.txt", ""),
            ("sub/.gitignore", "!drop.log\n"),
            ("sub/drop.log", ""),
            ("sub/other.log", ""),
            ("deep/.probataignore", "*.rs\n"),
            ("deep/.gitignore", "!a.rs\n"),
            ("deep/a.rs", ""),
            ("deep/b.txt", ""),
        ]);
        assert_eq!(counted(&tree), [".gitignore", ".probataignore", "deep/.gitignore", "deep/.probataignore", "deep/b.txt", "keep.log", "sub/.gitignore", "sub/drop.log"]);
    }

    #[test]
    fn a_probataignore_line_with_a_bang_counts_again_what_gitignore_ignores() {
        let with = Tree::new("bang-with", &[(".gitignore", "x.txt\n"), (".probataignore", "!x.txt\n"), ("x.txt", "")]);
        let without = Tree::new("bang-without", &[(".gitignore", "x.txt\n"), ("x.txt", "")]);
        assert!(counted(&with).contains(&"x.txt".to_string()));
        assert!(!counted(&without).contains(&"x.txt".to_string()));
    }

    #[test]
    fn gitignore_counts_with_no_repository_and_the_files_above_the_root_do_not() {
        let tree = Tree::new("above", &[(".gitignore", "inner/\n"), ("inner/.gitignore", "*.skip\n"), ("inner/a.skip", ""), ("inner/b.txt", "")]);
        assert_eq!(files(&tree.0.join("inner")).unwrap(), [".gitignore", "b.txt"]);
    }

    #[test]
    fn what_a_machine_leaves_behind_does_not_count_unless_a_probataignore_says_so() {
        let leftovers = [".DS_Store", "Thumbs.db", ".idea/x.xml", ".vscode/s.json", "a.swp", "b~", ".#c", "sub/.DS_Store"];
        let mut all: Vec<(&str, &str)> = leftovers.iter().map(|n| (*n, "")).collect();
        all.push(("src/a.rs", ""));
        let tree = Tree::new("leftovers", &all);
        assert_eq!(counted(&tree), ["src/a.rs"]);
        tree.put(".probataignore", b"!.DS_Store\n!.idea/\n");
        assert_eq!(counted(&tree), [".DS_Store", ".idea/x.xml", ".probataignore", "src/a.rs", "sub/.DS_Store"]);
        tree.put("sub/.probataignore", b".DS_Store\n");
        assert!(!counted(&tree).contains(&"sub/.DS_Store".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_counts_and_a_link_to_a_folder_or_a_dead_link_does_not() {
        let tree = Tree::new("links", &[("real/a.txt", "a"), ("b.txt", "b")]);
        std::os::unix::fs::symlink(tree.0.join("b.txt"), tree.0.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(tree.0.join("real"), tree.0.join("dirlink")).unwrap();
        std::os::unix::fs::symlink(tree.0.join("missing"), tree.0.join("dead")).unwrap();
        assert_eq!(counted(&tree), ["b.txt", "link.txt", "real/a.txt"]);
    }

    /// APFS refuses such a name at creation, so the case can only exist where the file system allows it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_utf8_is_an_error_and_not_a_skipped_file() {
        use std::os::unix::ffi::OsStrExt;
        let tree = Tree::new("bytes", &[("a.txt", "a")]);
        std::fs::write(tree.0.join(std::ffi::OsStr::from_bytes(b"caf\xe9.txt")), "x").unwrap();
        let error = files(&tree.0).unwrap_err();
        assert!(error.contains("is not valid UTF-8"), "{error}");
    }

    #[test]
    fn the_ignore_decision_for_a_file_not_on_disk_is_the_walks() {
        let tree = Tree::new("ignores", &[
            (".gitignore", "*.log\nbuild/\n"),
            (".probataignore", "!keep.log\n"),
            ("sub/.gitignore", "!drop.log\n"),
            ("deep/.probataignore", "*.rs\n"),
            ("deep/.gitignore", "!a.rs\n"),
            ("up/.probataignore", "!x.log\n"),
            ("up/low/.gitignore", "*.log\n"),
            ("down/.gitignore", "*.log\n"),
            ("down/low/.probataignore", "y.log\n"),
        ]);
        let names = ["up/low/x.log", "up/low/z.log", "down/low/y.log", "down/low/z.log", "keep.log", "drop.log", "build/out.txt", "sub/drop.log", "sub/other.log", "deep/a.rs", "deep/b.txt", "plain.txt"];
        for name in names {
            tree.put(name, b"");
        }
        let walked = counted(&tree);
        let ignores = Ignores::new(|folder, file| std::fs::read_to_string(tree.0.join(folder).join(file)).ok());
        for name in names {
            assert_eq!(ignores.skips(Path::new(name)), !walked.contains(&name.to_string()), "{name}");
        }
    }

    #[test]
    fn any_probataignore_outranks_any_gitignore_whichever_folder_holds_each() {
        let tree = Tree::new("cross", &[
            ("up/.probataignore", "!x.log\n"),
            ("up/low/.gitignore", "*.log\n"),
            ("up/low/x.log", ""),
            ("up/low/z.log", ""),
            ("down/.gitignore", "!y.log\n"),
            ("down/low/.probataignore", "y.log\n"),
            ("down/low/y.log", ""),
        ]);
        let counted = counted(&tree);
        assert!(counted.contains(&"up/low/x.log".to_string()));
        assert!(!counted.contains(&"up/low/z.log".to_string()));
        assert!(!counted.contains(&"down/low/y.log".to_string()));
    }
}
