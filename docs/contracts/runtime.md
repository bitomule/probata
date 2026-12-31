# Runtime and storage contract

If this prose and the [conformance corpus](conformance/README.md) differ, the corpus rules; the prose only explains it.

Use the [CLI reference](../reference.md) for flags, rendering and diagnostic
codes. This chapter defines how [runners](../method-protocol.md) run tests, and how results
are recorded and are merged.

## Workspace

Use a supplied root for project-relative paths. For default project discovery
choose the specs directory when present, otherwise the project itself. Explicit
paths replace this selection. Walk each path the way "Files and bytes" below walks a root (the
ignore files, the default exclusions and the `.probata` state folders apply) and collect the
spec files (`.feature`, `probata.toml`, a `<name>.toml` with a `<name>.feature` beside it, and an `adr/<id>.md` in
the folder of a feature), skipping dot directories, target and node_modules. A path that is a file is
itself. Sort and deduplicate paths, read each as "Files and bytes" says (a file that is not UTF-8 is
`P000`) and retain the complete source snapshots. A spec read from a git revision (`--against`) or
proposed by a library caller is read by the same rules: the files of the revision are the spec
files outside the folders named above, ignore files decide nothing for them (only the walk of a
folder on disk reads them), and the texts are normalized and checked for UTF-8 as above. Collect diagnostics in file and position
order. Keep JSON stdout parseable. With PROBATA_TIMING set to a nonempty value
other than 0, emit phase durations and cumulative milliseconds on stderr.

For coverage and validation, walk the root (never ask git) and read the bytes of the
files that count, as "Files and bytes" below says. Never count an exempt file's sample references.
Test selection is per exact reference: what runs the tests of a rule
comes from the rule, never from the mark. A mark with a method in brackets is an error (`C015`).
A `spec:` mark in a Markdown file cites the rule and is not a test. Keep every line for navigation and deduplicate files for hashing.
A marker never supplies a passing result. See the [projection contracts](projections.md)
for graph, context and revision comparisons.

## State machine for each rule

1. Produce one advisory item for manual, with state advice, spec location and
   the rule's expected outcome in read. Never invoke a tool or persist a verdict
   for it. A solely manual rule has state manual.
2. For the tests of a rule emit untested/missing when no exact link exists,
   or unrun/missing when nothing installed or declared runs the linked tests. Otherwise compute
   the state of the unit's component. The check is valid when the component's line
   in the ledger holds that state, or when this clone recorded a met result of the check
   at it. Emit a test item for unmet or incomplete. When the component, or the check, was
   recorded at another state emit stale. With no history emit missing. An unreadable required input, unmatched
   explicit glob or invalid ledger file is an operational error.
3. Adequacy, whether a unit's passing tests really check it, is never an item, never blocks and
   is never recorded. It is judged on demand for one unit with `judge --kind adequate`, only when
   the tests of the unit are valid: the command requires reasoning and a plausible
   nearest wrong implementation, prints the verdict, the review fingerprint and what it read, and
   writes nothing (exit 1 when the verdict is `unmet`). A client decides who asks for it and when.
   A `judgment` is recorded, its discussion separately under .probata/runs.
   A judgment is recorded at the fingerprint computed when it is recorded, from the files on disk
   at that moment, not from what the judge read: if a code, test or evidence file changed in between, the
   judgment still counts for the new content. A recording whose specs changed since they were read is
   refused (`specs changed during verification`). A unit that is stale or has no entry is judged like any
   other: the entry is added at the front and the older ones stay (up to sixty-four), and only the new
   fingerprint is met.
4. `validate --json` returns an object with status clean or pending, the checks
   it ran and items, each carrying kind, subject, state, read and, when
   applicable, method: the name of the runner or the judgment. Return 0 for no blocking items, 1 for pending or a failed check
   and 2 for unreadable input. It first resolves and executes pending checks;
   `--list` never executes runners and `--all` includes current passes.
   Never interpret advice as a pass.
5. The ledger, status, graph and read commands must agree on each rule's state.
   A failed test cannot be masked by a judgment that holds, nor the reverse. On retry avoid
   rerunning a current success.

## Files and bytes

Which files count and how their bytes are read are the same with or without a git repository:

1. Walk the root. An entry counts when it is a regular file or a link to one. Do not follow links to
   folders; a dead link, a socket and the like do not count. Never enter a folder named `.git`, nor one named `.probata` (Probata's own state: the ledger, the runs, a nested project's too), at any depth, and skip a file named `.git` (a worktree or a submodule has one).
2. An ignore file decides what is left out. Read the `.gitignore` and the `.probataignore` of every
   folder at or below the root (gitignore syntax), with or without a repository. Decide in two
   passes: first ask every `.probataignore` that applies to the entry, the deepest folder first;
   only when none of them has a line that matches, ask the `.gitignore` files, the deepest folder
   first. The first line that matches decides, a later line of one file outranking an earlier one,
   and `!` counts the entry. So any `.probataignore`, in whatever folder, outranks every
   `.gitignore`: `!x.log` in the root `.probataignore` counts `sub/x.log` although `sub/.gitignore`
   ignores `*.log`, and `y.log` in `down/low/.probataignore` ignores a file that `down/.gitignore`
   brings back with `!y.log`.
   As in git, nothing below an ignored folder counts, whatever a later line says. The user's global
   git ignore, `.git/info/exclude` and the ignore files above the root are not read, because they differ
   between machines.
3. Leftovers of a system or an editor do not count: `.DS_Store`, `Thumbs.db`, `desktop.ini`, `.idea/`,
   `.vscode/`, `*.swp`, `*.swo`, `*~` and `.#*`, matched by name. A `.probataignore` at or above the
   entry that names one with `!` counts it again (`!.idea/`), and another `.probataignore` below can
   ignore it again.
4. Name each file by its path from the root with `/` as separator, whatever the system, and sort the
   paths by their UTF-8 bytes. A name that is not valid UTF-8 is an error that stops the command (exit
   2): it would give other machines other fingerprints. A file that is not on disk does not
   count, whatever git holds.
5. Read each file as bytes. A file is text unless its first 8000 bytes hold a NUL byte, as git decides.
   In text, every `\r\n` is read as `\n`; a lone `\r` stays. A binary file is read as it is. Spec files
   are read the same way, and one that is not UTF-8 is `P000`.

```normalization
"a\r\nb\r\n"  ->  "a\nb\n"
"a\rb\r\r\n"  ->  "a\rb\r\n"
"\0a\r\n"      ->  "\0a\r\n"
```

`git ls-files` is never asked. To validate an old commit, deploy it (`git worktree add <folder> <rev>`)
and validate that folder. The corpus file `folders.json` holds folders and the files that count in each.

## Fingerprints and compatibility

Fingerprints exist for specs without errors: a spec with a diagnostic of severity error is refused
before anything is hashed, so a client never hashes a malformed `given`, an unresolved reference
or a duplicate name.

H is the first 32 lowercase hex digits of BLAKE3 over bytes. Use H("abc") = 6437b3ac38465133ffb63b75273a8db5
and H(empty) = af1349b9f5f9a1a6a0404dea36dcc949 as sanity checks. Where a digest is said to be
whole, it is the 64 digits.

J is the canonical JSON text of a value, byte for byte:

* UTF-8, with no space or newline between tokens and none at the end.
* The keys of every object, at every depth, sorted by their UTF-8 bytes. This is not the order of UTF-16
  units: U+FFFF (`EF BF BF`) comes before U+10000 (`F0 90 80 80`). Arrays keep their order.
* A string is written between `"` and escapes only these: `"` as `\"`, `\` as `\\`, U+0008 as `\b`,
  U+000C as `\f`, U+000A as `\n`, U+000D as `\r`, U+0009 as `\t`, and every other character below U+0020
  as `\u00xx` with lowercase hex digits. Every other character is written as it is: U+007F, `<`, `>`, `&`, `/`,
  U+2028, U+2029 and everything outside ASCII, astral planes included.
* A number is an integer in decimal digits, with `-` when negative and no `+`, no leading zero, no
  fraction and no exponent: no other number is ever hashed. `true`, `false` and `null` are lowercase.

The digest of a file is H of its bytes as "Files and bytes" gives them, after removing from its text the
reference of each `spec:` and `implements:` mark (see "The digest of a file").

Every entry has a fingerprint of its own: the content of a run ("Runs", below), and for any other H(J(list)), where list holds one
`[role, id, digest]` for each thing the result rests on, each role and id once. First write the id of a
`subject` as `""`; then sort the list by role, then id, then digest, each compared by its UTF-8 bytes.
Renaming a rule a convention is judged on so keeps that judgment. The ledger holds only fingerprints: each clone keeps the list, with the real ids, for `--why`.

The conformance corpus (`docs/contracts/conformance/`) is part of this contract. It holds inputs
and the results every client must compute: canonical JSON, the files of a folder, the marks of a text
and the file as its digest takes it, and, for whole projects, the fingerprint
and the inputs of each ledger entry, for each role below. Where this chapter does not fix a detail, the
corpus does; a client that disagrees with a case is wrong. Probata passes it in its own tests, and a
test fails when the code tells apart a role, a form of mark or a source of ignores that no
case of the corpus holds.

### The meaning of a unit

* A **rule**'s own meaning is H(J) of its model without source locations, `id`, `title` and
  `parent`, so a rename keeps what was proven: `has_children`, `props` (each property as `name` and
  `value`, in the model's fixed order: `given`, `when`, `then`, `verify` (only the judgments and `manual`: what runs the tests is no part of the meaning), `examples`, then the list properties in the order written, `rests on` among them; bare names are JSON strings, whole numbers are
  numbers, lists are arrays) when it has any, and `rests_on` (the ADRs as
  `component/adr`) when it has any.
  A text is the characters the spec holds: a step or a description line as the Gherkin reader gives
  it, with the keyword and the surrounding spaces taken off; a table as the text of its rows, one `| a | b |`
  line each with one space around every cell, whatever the alignment in the file; a TOML string as
  parsed; the body of an ADR with a line break on each side. Before hashing, each `[[…]]` in a
  text is written `[[]]`: a reference is read by what it points to, so renaming the rule it names does
  not reopen the rule that cites it. This holds for the steps of the parents that a rule takes in its
  meaning as for its own properties. The text of `[[…]]` is whatever lies between a `[[` and the next `]]`; a `[[` with
  no `]]` after it stays. The rewriting is made on each string of the value that is hashed: a property
  text as written, and, in the steps of a parent, each step text and each table cell on its own.
* The **steps** of a rule are its `given` list read in order. A text that is not a table makes a step
  `{"text": <the text>}`. A text that is a table is written after the step before it, as the `table` of that
  step: its rows of cells, each a list of strings. A text is a table when it has at least one line and
  every line, after the spaces around it are dropped, starts and ends with `|` and has
  at least two characters; each line then gives its cells, split on `|` between the first and the
  last character and trimmed. (A `given` that breaks this, a table first or two tables in a
  row or an item that is not a text, is `P120` and has no fingerprint.)
* The digest of role `meaning` starts as the rule's own meaning m and then takes, in this order and only
  where the rule has them: the steps of its parents, outermost first, all in one list,
  m = H(J([m, steps])); its ADRs, m = H(J([m, [digest of each ADR]])); its assets,
  m = H(J([m, "assets", {path: digest of the file}])), for each file any of its `assets` patterns matches
  (a pattern that matches none is an error that stops the command; a file that cannot be read has the
  digest `missing`, which holds every check of the rule back).
* An **ADR** is H(J) of `status`, `title`, `body`, `supersedes` and `superseded_by`, `null` when absent.
* A machine **event** is H(J([transitions, []])): each transition of the event as `[from, to, guard]`,
  and an empty list, since what runs its tests is no part of its meaning.

### The digest of a file

H of its bytes, after removing from its text the reference each `spec:` and `implements:` mark
names: which rule a file marks is a link, not its content. Remove, line by line:

* of a `spec:` mark (the line rules of reference §11), the reference word: the bytes from the first
  non-space character after `spec:` up to the end of the word as the mark reads it, without the comment
  closer or trailing punctuation that the mark leaves out. Not the word `spec:` before it, nor
  anything after it. A word with a character no reference has is not a mark and stays. A line with
  several marks loses each reference.
* of an `implements:` mark, everything after `implements:` and the spaces that follow it, up to the end
  of the line without trailing white space, a trailing `*/` or `-->` and the white space before them:
  all its references and the white space between them go together, so `implements: a b` and
  `implements: a` leave the same bytes.

An `implements:` mark is read on one line, never across lines. The line, after its leading white space,
starts with a comment opener (`//!`, `//`, `#`, `--`, `/*!`, `/*`, `*`, `<!--` or `;`, and more of
`/ * ! # - ;` after it) and then `implements:`; code before the comment makes it no mark, and only the first
`implements:` of a line counts. Its references are the words after it, up to the end of the line without
trailing white space and a trailing `*/` or `-->`, separated by any run of Unicode white space. A word with
a character other than an ASCII letter, a digit, `-` or `/` names nothing and is left out. The mark names
nothing when no word is left. The corpus case `implements-separator-and-line` holds these edges.

The removal is made in every file that is valid UTF-8, also one that coverage does not read marks in
because it has a NUL byte or is over 4 MiB. A file that is not UTF-8 is hashed as it is.

### What each entry rests on

* A **run apart** (a line `<runner> <fingerprint>`), one for each runner that declares `inputs` and has a test:
  * `method` `<runner>`: H(J(["probata.methods/1", path, uses, config])): the runner's path, `<package>/<capability>` for an installed
    package or `null`, and all its settings as written, `inputs`, `selectors`, `timeout` and `hang` included.
  * The digest of each file, by role: `test` (marks a unit of that runner, or a rule one of its conventions is checked on; a mark in a Markdown file is a citation, and one in a file the
    component exempts is a sample: neither is a test), `runner-input` (matches `inputs` or `selectors`), `runner` (the executable) and `global` (matches the `global` of `probata.toml`). For a package other than a `bazel/test` one also
    `package` (its files) and `selector` (files other than specs that match the package's selectors). A
    file that no role names is not an input. A pattern that matches no file and a file that cannot be read are errors
    that stop the command (exit 2).
* The **complete run** rests on the content of the project and has no list.
* A contract of a component another one depends on that is not a file that counts, or that cannot be read, stops the command (exit 2).
* A **judgment** (`methods/<unit>/<judgment>.json`, `<judgment>` being `agent`, `person`, `capture` or `video`): `meaning` `rule`; `method` `<judgment>`,
  H(J(["judgment/1", kind, by])); `criteria` `rule`, H(J) of the list of criteria; `instructions` `<path>`, the digest of the file that `instructions` names in `[judge.<judgment>]` (only when it names one); `evidence`, each file
  its patterns match; and, for an `agent` or a `person` kind, `code`, each file that says
  `implements:` the unit, one of its parents or its component; and `document`, each Markdown file, or section of one,
  with a `spec:` mark that names the unit itself. A document makes nothing else depend on it: no test rests on one.
  A convention's judgment on a rule takes the documents that cite the convention. A mark in a Markdown file under a heading binds that section: the input
  is `<file>#<titles of its headings joined by " > ">` and its digest is that of the section text, from its
  heading to the next heading of the same level or a higher one, with the references of marks left out.
  A mark before the first heading binds the file.
* An **adequate** review, made on demand and never recorded: `meaning` `rule`; `selection` `<runner>` for what
  runs its tests, H(J([path, config, digest of the executable])) with `inputs`, `selectors`, `timeout` and
  `hang` left out of the config, or H(J([uses, run, config])) for a package, `config` as above; and its tests. Take
  the files that mark the unit, and the files that match the runner's
  `selectors` (and a package's own files and selectors). A file that marks the unit counts as `test`, the
  digest of the file; a selected file that marks nothing is `selection-file`, its digest.
  So a change of production code or of a timeout reopens the tests and not the review.

### Worked example

Probata's own tests read this section, so it cannot drift from the code. The project, as a map from path to
content (one letter of `spec:` is escaped so that this page marks nothing):

```project
{
 "run.sh": "#!/bin/sh\n",
 "specs/probata.toml": "[runner.unit]\npath = \"run.sh\"\ntimeout = \"10min\"\nfilter = \"fast\"\n",
 "specs/shop/adr/trust.md": "---\ntitle: Deliver fast\n---\nBuyers come back.\n",
 "specs/shop/shop.feature": "Feature: Shop\n\n  @unit\n  Rule: Buy\n    Rests on: trust\n    When: Pay\n    Then: Deliver\n\n    Background:\n      Given A basket\n        | sku | quantity |\n        | pen | 2 |\n\n    @agent\n    Scenario: Refund\n      Criteria: Once\n      Given A paid order\n      When Return\n      Then Pay back\n",
 "specs/shop/shop.toml": "[machine.Order]\nverify = [\"unit\"]\nstates = [\"placed*\", \"paid!\"]\ntransitions = [{ event = \"pay\", from = \"placed\", to = \"paid\" }]\n",
 "src/buy.rs": "// implement\u0073: shop\npub fn buy() -> u32 { 1 }\n",
 "tests/buy.rs": "use shop::buy;\n\nfn assert_bought(n: u32) {\n    assert_eq!(n, 1);\n}\n\n// spe\u0063: shop/buy\n#[test]\nfn buys() {\n    assert_bought(buy());\n}\n\n#[test]\nfn buys_nothing_twice() {\n    assert_eq!(buy() + buy(), 2);\n}\n\n// spe\u0063: shop/Order/pay\n#[test]\nfn pays() {\n    assert!(true);\n}\n"
}
```

Each line gives a name, its digest and the value whose J is hashed:

```fingerprints
rule shop/buy = 66c45897491561e2c659eaa615afea75 {"has_children":true,"props":[{"name":"given","value":["A basket","| sku | quantity |\n| pen | 2 |"]},{"name":"when","value":"Pay"},{"name":"then","value":"Deliver"},{"name":"rests on","value":["trust"]}],"rests_on":["shop/trust"]}
rule shop/buy/refund = b3a81ed178f301c9f9a8c345a49fc41f {"has_children":false,"props":[{"name":"given","value":["A paid order"]},{"name":"when","value":"Return"},{"name":"then","value":"Pay back"},{"name":"verify","value":["agent"]},{"name":"criteria","value":["Once"]}]}
adr shop/trust = 55c608ba0b370424fd09e9acc3326cf0 {"body":"\nBuyers come back.\n","status":"accepted","superseded_by":null,"supersedes":null,"title":"Deliver fast"}
event shop/Order/pay = fc4d4877cb358db01656128f03302dce [[[["placed"],"paid",null]],[]]
meaning of shop/buy = 05750dcd074bd88a4452c416c4bd69b8 ["66c45897491561e2c659eaa615afea75",["55c608ba0b370424fd09e9acc3326cf0"]]
meaning of shop/buy/refund = aafdb109881a39aca4a7a68af49bd9ce ["b3a81ed178f301c9f9a8c345a49fc41f",[{"table":[["sku","quantity"],["pen","2"]],"text":"A basket"}]]
judgment shop/buy/refund[agent]: method agent = acac82d068cfb51b3e6329a315acdc1d ["judgment/1","agent","agent"]
judgment shop/buy/refund[agent]: criteria rule = 02c3e5ea08a6c4a3df23cc63943e81a1 ["Once"]
judgment shop/buy/refund[agent] = 89caa45096c20ffcd4b9fd8d2debfff6 [["code","src/buy.rs","67fb4415ae0f187e3b522162a8d12f5c"],["criteria","rule","02c3e5ea08a6c4a3df23cc63943e81a1"],["meaning","rule","aafdb109881a39aca4a7a68af49bd9ce"],["method","agent","acac82d068cfb51b3e6329a315acdc1d"]]
```

### The ledger files

* In a git work tree the files live in the tree of the ref `refs/probata/ledger`, below the root's
  path in the work tree; anywhere else under `<root>/.probata/ledger/`. Reading joins the local ref
  with the remote's copy `refs/probata/remotes/<remote>/ledger` without the network; a write commits
  with plumbing and a compare-and-swap of the ref, then fetches, joins file by file against the
  common base and pushes fast-forward, up to 3 more times, never forced (reference §14).
* `_runs/<xx>.txt` holds the runs that passed at a fingerprint that starts with the two digits `xx`, one line each, in byte order:
  the fingerprint alone for the complete run, or the name of the runner, one space and the fingerprint for a run apart. The fingerprint is
  lowercase hexadecimal, 32 digits or more. Any other text is not a ledger file.
  The fingerprint of the complete run is its content. In a git work tree that is the id of the tree a commit of everything there
  would give the project's folder: the files git tracks and the untracked ones it does not ignore, as they are on disk. When a repository inside
  has changes of its own, or no commit yet, it is the first 40 digits of BLAKE3 over that id, a line break and the digest of the files that count inside it. Anywhere else it is the digest of the files that count: the
  first 40 digits of BLAKE3 over `<path>`, a NUL and the 64 digits of BLAKE3 of the bytes of each, in byte order of the path, one line each
  without one at the end.
  A writer adds a line once every test of the run passes at it, and removes it when one fails there or the run starts again; a file with no
  line is removed. A failing or partial run is never written: its results stay in the clone
  (`probata/` in the git folder every worktree shares, `.probata/runs/local/` outside git), with no format other
  clients may rely on. Join two versions of a file against their common base: every line of both, without those of the base that either side removed.
* Versions before 0.14 kept what each component and target passed at in `_components/`, `_components-2/` and `_targets/`, and a file for each test under
  `methods/` and `conventions/`, named by its runner. Nothing reads them; a command that records removes them.
* Below `<component>/` use `methods/<rule>/<judgment>.json` for a judgment,
  and `conventions/<rule>/<judgment>/<component>/<rule>.json`
  for the judgment of a convention on a rule of a component; for an event, `<Machine>/<event>`
  takes the place of `<rule>`. Do not read `composition/<rule>.json`, the review of a parent rule that versions
  before 0.13 recorded, and leave it as it is. Each document is `{"format": 1, "entries": [...]}`: any other field,
  another format or a document that is not JSON is not a ledger file, and the command that reads it fails.
  Each entry holds exactly these fields, and none other:
  * `fingerprint`: the string of the entry's fingerprint.
  * `verdict`: `met` or `unmet`; versions before 0.14 also wrote `incomplete` for a test. Any other is refused.
  * `evidence`: an array of strings, empty when absent. For a capture or video judgment, `<path> <digest>` of each evidence file judged;
    empty for any other.
  * `inputs` (optional): `[{"role", "id", "digest"}, ...]`, each key a string and no other key, the list
    the fingerprint was computed from, as versions before 0.10 wrote it on the newest entry. A writer leaves it out: each
    clone keeps its own.

  Entries are newest first. Replace a same-fingerprint verdict locally. In a folder, write via a sibling temporary
  file and rename. Retain up to sixty-four distinct fingerprints. Join a file changed on both sides alternating
  newest first from ours then theirs. Keep `inputs` on the first entry of the result only, and give it the `inputs` of the first entry of
  that fingerprint from ours, then from theirs, that has some; a reader reads the `inputs` of the first entry of a file
  only, whatever the other entries hold. Leave out an entry of the common base that either side removed. For equal
  keys union evidence and prefer unmet over incomplete over met. In a judgment file `incomplete` never
  counts as `met`: `judge` stops with an error that names the file (exit 1), and it is fixed by hand, by removing
  the entry; a join,
  which does not know what kind of file it joins, accepts all three verdicts. Never resolve an unreadable side by erasing it:
  keep this clone's version and the other in the history of the ref.
  Two units whose ledger paths differ only by letter case would share a file on some systems:
  `check` refuses them (`P127`).
  See [ledger rules](../../specs/ledger/ledger.feature) and `tools/ledger_sync_test.sh`.
* Before each run the ledger is read again: without `--all`, a run another command passed at the same content is not repeated.
* The line of a run is removed before it starts over.
  Verify the enumerated spec paths and their content before and after each task.
  Work out the content again before recording: a run during which the project changed records nothing. This guards against
  stale credit during a run. It does not provide a multi-writer transaction.

## Trust

Import/export of results uses the trusted report contract in the runner protocol.
A runner is trusted code and runs with the caller's permissions.
