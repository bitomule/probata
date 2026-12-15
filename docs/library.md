# Probata as a library

The `probata` crate is a library first. The command line and the language server are its `cli`
feature, on by default; a program that only needs the library leaves them out:

```toml
probata = { git = "https://github.com/bitomule/probata", tag = "v0.3.2", default-features = false }
```

## Reading

`probata::read(&source, &spec_paths, &root)` gives a `Workspace`: the model, its diagnostics and
the files read. The source is one of:

| Source | Reads |
|---|---|
| `Source::Folder` | The `.probata` files on disk under the spec paths. |
| `Source::Commit("main")` | The same files at a git revision, through git; nothing is checked out. |
| `Source::Proposed { base, files }` | `base` with each `(name, Some(text))` replacing or adding that file and each `(name, None)` removing it. |

The three give the same model, diagnostics and file names for the same texts: a file is named as
reading the folder names it, the spec path as given joined with the file's place under it.
A proposed file is read only if reading the folder would read it once written: under a spec path,
outside hidden, `target` and `node_modules` folders, with the `.probata` extension. Any other added
or replaced file is left out of the model and the files read, with a `W114` warning naming it.
Reading never starts a runner or an extension and never writes a file.

## A commit without a working folder

`probata::validate_at(&root, rev)` lists what `validate` would list for the folder of that commit.
It reads the specs (`specs/` when the commit has it, else every spec), the files, their marks, the
runner packages and the ledger from git's objects, so `root` may be a bare repository, or a folder
under one that does not exist on disk. `probata::open_at(&root, rev)` opens the commit once:

| Call | What it does |
|---|---|
| `snapshot.validate()` | The items, as `validate_at`. |
| `snapshot.fingerprint(subject, kind, method)` | The fingerprint of one result at that commit. |
| `snapshot.ledger()` / `probata::ledger_at(&root, rev)` | Every entry of the ledger: subject, kind, method, fingerprint, verdict and file. A method's result is `test` or `judgment` as it was recorded, or `unknown` when its entry does not say (recorded before Probata kept it). |

A folder and the commit it makes give the same items and fingerprints: both read what git stores,
a folder what `git add` would store of each versioned file, so `core.autocrlf`, `eol` and clean
filters such as Git LFS change nothing. Uncommitted changes are cleaned on a copy of the index with
a temporary object folder; this runs the clean filters git is configured with, as `git status`
does.

Nothing else on disk enters the model or a fingerprint. A link reads what it points at only when
git holds that, else nothing; a submodule is the commit it points at; a spec git ignores is not
read, and one git does not track yet refuses verification until it is added (`check` still reads
it); a runner package counts once added, and until then its checks say so. The one exception is a result just recorded and not added
yet, unless git ignores it.

A project with no spec files is refused, never listed as clean.

With errors in the specs, `validate`, `status`, `fingerprint`, `judge`, `verify`, `import`,
`graph` and `context` refuse, of a folder or a commit.

## Operations

| Call | What it does |
|---|---|
| `ws.check(Some(&versioned_files), &lint::Limits::default())` | The diagnostics `probata check` prints, with the warnings about validations that rest on too much (`W112`, `W113`). |
| `ws.validate(&root, Validation::List)` | Every item not valid, as `probata validate --list` lists them. Runs nothing. |
| `ws.validate(&root, Validation::Run { all, report })` / `ws.validate(&root, Validation::Import(report))` | Runs the pending checks through their runners, every check with `all` (or records a trusted CI report), writes each pass to the ledger, then lists what is left, as `probata validate` does. |
| `ws.judge(&root, &JudgeArgs { … })` | Records a validator's judgement. |
| `ws.fingerprint(&root, subject, kind, method)` | The fingerprint of a `test` or `judgment` result (naming its method), an `adequate` or a `composition` one. |
| `ws.status(&root)` | Every rule as passed, failed, stale or not verified. |
| `ws.graph(&root, base)` / `ws.views(&root, only, base)` | `probata.graph/0` and `probata.views/0`, marked against a baseline when given. |
| `probata::baseline(&source, &spec_paths, "main", &root)` and `ws.diff(&root, &base)` | What changed by meaning: new, changed, renamed, moved, removed and unchanged, and what it reopens. |
| `ws.context(&root, &scope)` | `probata.context/0` for some paths, a component or what changed. |
| `ws.rename(&root, "c/rule", target)` | Renames a rule, rewriting its marks and moving its ledger files. |
| `probata::format(text)` | The canonical text: comments, Unicode and meaning kept. |
| `probata::merge_ledger(ours, theirs)` | The join of two versions of one ledger file. |

`validate` (unless `Validation::List`), `judge` and `rename` write to the project; the others only read.
