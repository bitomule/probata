<!-- spec: library/programs-can-use-probata-as-a-library/every-operation-without-the-command-line -->

# Probata as a library

The `probata` crate is a library first. The command line and the language server are its `cli`
feature, on by default; a program that only needs the library leaves them out:

```toml
probata = { git = "https://github.com/bitomule/probata", tag = "v0.14.0", default-features = false }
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

## Operations

| Call | What it does |
|---|---|
| `ws.check()` | The diagnostics `probata check` prints, with the warning about runners that run the same (`W113`). |
| `ws.validate(&root, Validation::List)` | Every item not valid, as `probata validate --list` lists them. Runs nothing. |
| `probata::pending(&root, &specs)` | The same items without reading the project first, from the last validation of this clone and what changed since. `None` when that is not enough: read the project and validate it. |
| `ws.validate(&root, Validation::Run { all, component, report })` / `ws.validate(&root, Validation::Import(report))` | Runs the pending runs of the tests (every run with `all`), adds the line of each green one to the ledger, then lists what is left in the whole project, as `probata validate` does. With `component`, only that component's checks run: they are not a complete run, so their results stay in this clone and the complete run is still listed. `Import` records a trusted CI report. |
| `probata::merge::Merge::of(&root, "origin/main")`, then `merge.pending(&specs)` and `merge.run(&specs, all)` | What merging a revision into `HEAD` would leave not valid, and its pending runs in a temporary checkout, as `probata validate --merge-with` does ([reference §10](reference.md#before-a-merge)). An error when they conflict. |
| `ws.checks(&root)` | Every check, valid ones included: its subject, method (the runner or the judgment), kind, state (a check whose run has not passed is `waiting`), who judges it, its evidence files, the fingerprint its result is recorded at (for a test, the content of the run that proves it), what that rests on (`inputs`) and whether the remote's ledger holds it (`shared`); a check of a convention also gives `on`, the rule it is checked on. It reads the remote's ledger as the clone last fetched it. Runs nothing. |
| `ws.judge(&root, &JudgeArgs { … })` | Records a validator's judgement. For a convention judged on each rule that rests on its decision, `on` names that rule. `JudgeArgs` implements `Default`. |
| `ws.status(&root)` | Every rule as passed, failed, stale or not verified; a convention also gives each of its checks (`checks`) with the rule it is on. |
| `ws.graph(&root, base)` / `ws.views(&root, only, base)` | `probata.graph/0` and `probata.views/0`, marked against a baseline when given. |
| `probata::baseline(&source, &spec_paths, "main")` and `ws.diff(&root, &base)` | What changed by meaning: new, changed, renamed, moved, removed and unchanged, and what it reopens. |
| `ws.context(&root, &scope)` | `probata.context/0` for some paths, a component, one rule (`Scope::Rule`) or what changed. |
| `probata::editor::completions(&model, path, text, at)` and `probata::editor::symbol(&model, path, text, at)` | What an editor shows at a position of a `.feature` file: the completions, and the Markdown and defining line of what is under it. `text` is what is on screen, `path` the file's name as the model has it and `at` a line and a column counted from one, in characters, as diagnostics give them. A client filters the completions by what is already typed. The language server answers with these. |
| `probata::conventions::subjects(&model, component, rule)` / `applying_to(&model, component, rule)` | The rules a convention is checked on, and the conventions that apply to a rule, from the specs alone. |
| `ws.rename(&root, "c/rule", target)` | Renames a rule, rewriting its marks and moving its ledger files. |
| `probata::ledger::sharing(&root)` | What `status` says about the ledger: files not shared yet, a remote not read yet. `validate`, `judge` and `rename` share what they write by themselves; `probata::ledger::store::set_offline(true)` keeps it in the clone. |
| `probata::ledger::store::close(&root)` | Forgets the ledger of a project the process keeps in memory: for a program that goes on after it is done with it. |

`validate` (unless `Validation::List`), `judge` and `rename` write to the project; the others only read. What a validation read is kept in the git folder for the next one ([reference §14](reference.md), *The ledger in git*).
