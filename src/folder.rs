//! The files of a project folder and the bytes they are read as. The same folder gives the same
//! files and bytes on every system, with or without a git repository.

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// Where a file counts as text: no NUL byte in its first 8000 bytes, as git decides.
pub(crate) const SNIFF: usize = 8000;

/// The ignore file of Probata: gitignore syntax, read in every folder of the project.
pub const IGNORE_FILE: &str = ".probataignore";

/// What an operating system or an editor leaves in a folder and differs between machines. These
/// names do not count unless a `.probataignore` of the folder, or of one above it, names them
/// with `!`.
pub const DEFAULT_EXCLUSIONS: [&str; 9] = [".DS_Store", "Thumbs.db", "desktop.ini", ".idea/", ".vscode/", "*.swp", "*.swo", "*~", ".#*"];

/// The folder of Probata's own state, at any depth: ledger, runs and locks are not project files.
pub const STATE_DIR: &str = ".probata";

/// Whether a file is binary: a NUL byte in its first 8000 bytes.
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(SNIFF)].contains(&0)
}

/// A file's bytes as fingerprints read them: a text file with each `\r\n` as `\n`, a binary
/// file as it is.
pub fn normalized(bytes: Vec<u8>) -> Vec<u8> {
    if !bytes.contains(&b'\r') || is_binary(&bytes) || !bytes.windows(2).any(|w| w == b"\r\n") {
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

/// The normalized bytes of the file `f` of `root`.
pub fn read(root: &Path, f: &str) -> std::io::Result<Vec<u8>> {
    std::fs::read(root.join(f)).map(normalized)
}

/// The text of the file `f` of `root`, normalized; none when it holds a NUL byte or its normalized
/// bytes are over `limit`. A binary file is told by its first bytes, without reading the rest.
pub fn text_within(root: &Path, f: &str, limit: usize) -> std::io::Result<Option<String>> {
    let mut file = std::fs::File::open(root.join(f))?;
    let size = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(size.min(SNIFF as u64) as usize);
    file.by_ref().take(SNIFF as u64).read_to_end(&mut bytes)?;
    // Normalizing at most halves a file.
    if bytes.contains(&0) || size > 2 * limit as u64 {
        return Ok(None);
    }
    file.read_to_end(&mut bytes)?;
    let bytes = normalized(bytes);
    if bytes.len() > limit || bytes.contains(&0) {
        return Ok(None);
    }
    Ok(Some(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())))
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

/// What one thread of a walk found, handed over when it ends.
struct Found<'a> {
    mine: Vec<Result<PathBuf, String>>,
    all: &'a Mutex<Vec<Result<PathBuf, String>>>,
}

impl Drop for Found<'_> {
    fn drop(&mut self) {
        self.all.lock().unwrap_or_else(|e| e.into_inner()).append(&mut self.mine);
    }
}

/// Every file that counts under `root`, as paths relative to it, in no order, and the folders
/// `enter` refuses not entered at all. The rules are those of [`files`].
pub fn walk(root: &Path, enter: impl Fn(&OsStr) -> bool + Send + Sync + 'static) -> Vec<Result<PathBuf, String>> {
    walk_where(root, move |path, is_dir| !is_dir || path.file_name().is_none_or(&enter))
}

/// `walk` of the files and folders `keep` accepts, given their path and whether they are a folder.
fn walk_where(root: &Path, keep: impl Fn(&Path, bool) -> bool + Send + Sync + 'static) -> Vec<Result<PathBuf, String>> {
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
            e.depth() == 0 || (name != ".git" && !(is_dir && name == STATE_DIR) && keep(e.path(), is_dir) && reinclusions.kept(e.path(), is_dir))
        })
        .build_parallel();
    let all = Mutex::new(vec![]);
    walker.run(|| {
        let mut found = Found { mine: vec![], all: &all };
        Box::new(move |entry| {
            match entry {
                Err(e) => found.mine.push(Err(format!("cannot read {}: {e}", root.display()))),
                Ok(entry) if is_file(&entry) => {
                    if let Ok(rel) = entry.path().strip_prefix(root) {
                        found.mine.push(Ok(rel.to_path_buf()));
                    }
                }
                Ok(_) => {}
            }
            ignore::WalkState::Continue
        })
    });
    all.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// Whether an entry is a regular file or a link to one.
fn is_file(entry: &ignore::DirEntry) -> bool {
    match entry.file_type() {
        Some(t) if t.is_file() => true,
        Some(t) if t.is_dir() => false,
        _ => std::fs::metadata(entry.path()).is_ok_and(|m| m.is_file()),
    }
}

/// Which of the files `names`, relative to `root`, count: what `files` answers for them, entering
/// only the folders that hold them.
pub(crate) fn counted(root: &Path, names: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    if names.is_empty() {
        return Ok(BTreeSet::new());
    }
    let wanted: BTreeSet<PathBuf> = names.iter().map(|n| root.join(n)).collect();
    let folders: BTreeSet<PathBuf> = wanted.iter().flat_map(|p| p.ancestors().skip(1)).map(Path::to_path_buf).collect();
    walk_where(root, move |path, is_dir| if is_dir { folders.contains(path) } else { wanted.contains(path) })
        .into_iter().map(|rel| name_of(&rel?)).collect()
}

/// A path relative to the root, as `/` text.
fn name_of(rel: &Path) -> Result<String, String> {
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    parts.map(|p| p.join("/")).ok_or_else(|| format!("{} is not valid UTF-8", rel.display()))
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
    let mut out = walk(root, |_| true).into_iter().map(|rel| name_of(&rel?)).collect::<Result<Vec<_>, _>>()?;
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
            (".probata/ledger/x/composition/r.json", "{}"),
            (".probata/runs/results.json", "{}"),
            ("examples/shop/.probata/ledger/shop/methods/r/unit.json", "{}"),
            ("examples/shop/src/b.rs", "b"),
            ("specs/shop.feature", "Feature: Shop\n"),
        ]);
        assert_eq!(counted(&tree), ["examples/shop/src/b.rs", "specs/shop.feature", "src/a.rs"]);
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
    fn asking_for_some_files_answers_what_the_whole_walk_does() {
        let tree = Tree::new("some", &[(".gitignore", "*.log\nout/\n"), ("sub/.probataignore", "!keep.log\n"), ("sub/keep.log", ""), ("sub/x.log", ""), ("out/a.rs", ""), ("a.rs", ""), (".DS_Store", ""), ("b.rs", "")]);
        let asked: BTreeSet<String> = ["sub/keep.log", "sub/x.log", "out/a.rs", "a.rs", ".DS_Store", "gone.rs", "sub"].map(String::from).into();
        let whole = counted(&tree);
        let expected: BTreeSet<String> = asked.iter().filter(|f| whole.contains(f)).cloned().collect();
        assert_eq!(super::counted(&tree.0, &asked).unwrap(), expected);
        assert_eq!(expected.len(), 2, "{expected:?}");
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
