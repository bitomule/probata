# Probata as a library

The `probata` crate is a library first. The command line and the language server are its `cli`
feature, on by default; a program that only needs the library leaves them out:

```toml
probata = { git = "https://github.com/bitomule/probata", tag = "v0.5.1", default-features = false }
```

## Reading

`probata::read(&source, &spec_paths, &root)` gives a `Workspace`: the model, its diagnostics and
the files read. The source is one of:

| Source | Reads |
|---|---|
| `Source::Folder` | The spec files on disk under the spec paths: `.feature`, `probata.toml`, `<name>.toml` and `adr/*.md`. |
| `Source::Commit("main")` | The same files at a git revision, through git; nothing is checked out. |
| `Source::Proposed { base, files }` | `base` with each `(name, Some(text))` replacing or adding that file and each `(name, None)` removing it. |

`Source::Commit` is for comparing specs with an earlier revision; a project is validated only from a folder.
The three give the same model, diagnostics and file names for the same texts: a file is named as
reading the folder names it, the spec path as given joined with the file's place under it.
A proposed file is read only if reading the folder would read it once written: under a spec path,
outside hidden, `target` and `node_modules` folders, and named as a spec file: `.feature`, `probata.toml`, a `.toml` beside a `.feature`, or an `adr/*.md`. Ignore files do not apply to a proposed file or to a revision: only reading a folder on disk applies them. Any other added
or replaced file is left out of the model and the files read, with a `W114` warning naming it.
Reading never starts a runner or an extension and never writes a file.

## Files

`probata::folder::files(&root)` lists the files that count under a folder and `probata::folder::normalized(bytes)`
gives the bytes a file is read as: see [Files and bytes](reference.md#files-and-bytes). Every operation
below reads the folder this way, with or without a git repository. To validate an old commit, check it
out with `git worktree add` and validate that folder.

A commit can also be read from a plain copy of its files. In a git work tree the ledger is the
repository's ref, so a copy that lands below one would read that repository's ledger. Keep the
copy's ledger in its own folder for as long as you read it:

```rust
let _ledger = probata::ledger::store::keep_in_folder(&copy)?;
let checks = probata::read(&Source::Folder, &[copy.join("specs")], &copy)?.checks(&copy)?;
```

The ledger of the copy is then `.probata/ledger/<key>`, with the keys of the ref's tree; put there
the files you want it to know. `probata::ledger::join_texts(ours, theirs)` joins two versions of one
file. The process forgets that ledger when the value is dropped.

## Operations

| Call | What it does |
|---|---|
| `ws.check()` | The diagnostics `probata check` prints, with the warning about methods that run the same (`W113`). |
| `ws.validate(&root, Validation::List)` | Every item not valid, as `probata validate --list` lists them. Runs nothing. |
| `ws.validate(&root, Validation::Run { all, component, report })` / `ws.validate(&root, Validation::Import(report))` | Runs the pending checks through their runners, every check with `all`, only those of one component with `component` (or records a trusted CI report), writes each pass to the ledger, then lists what is left in the whole project, as `probata validate` does. |
| `ws.checks(&root)` | Every check, valid ones included: its subject, method, kind, state, who judges it, its evidence files and the fingerprint its result is recorded at. Runs nothing. |
| `ws.judge(&root, &JudgeArgs { … })` | Records a validator's judgement. |
| `ws.status(&root)` | Every rule as passed, failed, stale or not verified. |
| `ws.graph(&root, base)` / `ws.views(&root, only, base)` | `probata.graph/0` and `probata.views/0`, marked against a baseline when given. |
| `probata::baseline(&source, &spec_paths, "main")` and `ws.diff(&root, &base)` | What changed by meaning: new, changed, renamed, moved, removed and unchanged, and what it reopens. |
| `ws.context(&root, &scope)` | `probata.context/0` for some paths, a component or what changed. |
| `ws.rename(&root, "c/rule", target)` | Renames a rule, rewriting its marks and moving its ledger files. |
| `probata::ledger::sharing(&root)` | What `status` says about the ledger: files not shared yet, a remote not read yet. `validate`, `judge` and `rename` share what they write by themselves; `probata::ledger::store::set_offline(true)` keeps it in the clone. |

`validate` (unless `Validation::List`), `judge` and `rename` write to the project; the others only read.

<!-- implements: repository -->
