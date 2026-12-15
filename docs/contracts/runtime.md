# Runtime and storage contract

Use the [CLI reference](../reference.md) for flags, rendering and diagnostic
codes. This chapter defines how [project methods](../method-protocol.md) run,
are recorded and are merged.

## Workspace

Use a supplied root for project-relative paths. For default project discovery
choose the specs directory when present, otherwise the project itself. Explicit
paths replace this selection. Walk each path the way "Files and bytes" below walks a root (the
ignore files, the default exclusions and the `.probata` state folders apply) and collect the
regular .probata files, skipping dot directories, target and node_modules. A path that is a file is
itself. Sort and deduplicate paths, read each as "Files and bytes" says (a file that is not UTF-8 is
`P000`) and retain the complete source snapshots. A spec read from a git revision (`--against`) or
proposed by a library caller is read by the same rules: the files of the revision are the ones
the walk would find, the ignore files of that revision decide, and the texts are normalized and
checked for UTF-8 as above. Collect diagnostics in file and position
order. Keep JSON stdout parseable. With PROBATA_TIMING set to a nonempty value
other than 0, emit phase durations and cumulative milliseconds on stderr.

For coverage and validation, walk the root (never ask git) and read the bytes of the
files that count, as "Files and bytes" below says. Never count an exempt file's sample references.
Test selection is per exact (reference,
method) pair. Keep every line for navigation and deduplicate files for hashing.
A marker never supplies a passing result. See the [projection contracts](projections.md)
for graph, context and revision comparisons.

## State machine for each method rule

1. Produce one advisory item for manual, with state advice, spec location and
   the rule's expected outcome in read. Never invoke a tool or persist a verdict
   for it. A solely manual rule has state manual.
2. For each automated method emit untested/missing when no exact link exists,
   or unrun/missing when no runner exists for linked tests. Otherwise compute
   the current execution fingerprint. A current met entry is valid. Emit a test
   item for unmet or incomplete. With history but no matching fingerprint emit
   stale. With no history emit missing. An unreadable required input, unmatched
   explicit glob or invalid method ledger is an operational error.
3. Only when every automated method is valid, look up the joint review. Emit
   one adequate item until the exact fingerprint has a met verdict. Include
   the rule, runner locations and linked tests in read. Reject early judgement
   even when the caller supplied a reason. Require reasoning and a plausible
   nearest wrong implementation for adequacy. Persist the discussion separately
   under .probata/runs. A client decides who acts on this request.
4. `validate --json` returns an object with status clean or pending, the checks
   it ran and items, each carrying kind, subject, state, read and method when
   applicable. Return 0 for no blocking items, 1 for pending or a failed check
   and 2 for unreadable input. It first resolves and executes pending checks;
   `--list` never executes method runners and `--all` includes current passes.
   A pending method review still gives exit 1. Never interpret advice as a pass.
5. The ledger, status, graph and read commands must agree on each rule's state.
   A failed method cannot be masked by a successful method. On retry avoid
   rerunning a current success. If the review fingerprint remains identical,
   restoring execution can reuse an existing review.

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

Every ledger entry, whatever its kind, has one fingerprint: H(J(list)), where list holds one
`[role, id, digest]` for each thing the result rests on, each role and id once. First write the id of a
`child` as `""`; then sort the list by role, then id, then digest, each compared by its UTF-8 bytes.
Renaming a child so keeps its parent's review. The ledger stores the same list in `inputs`, with the real ids.

The conformance corpus (`docs/contracts/conformance/`) is part of this contract. It holds inputs
and the results every client must compute: canonical JSON, the files of a folder, the marks of a text
and the file as its digest takes it, the text of test functions and, for whole projects, the fingerprint
and the inputs of each ledger entry for each role below. Where this chapter does not fix a detail, the
corpus does; a client that disagrees with a case is wrong. Probata passes it in its own tests, and a
test fails when the code tells apart a role, a language, a form of mark or a source of ignores that no
case of the corpus holds.

### The meaning of a unit

* A **rule**'s own meaning is H(J) of its model without source locations, `id`, `title` and
  `parent`, so a rename keeps what was proven: `has_children`, `props` (each property as `name` and
  `value`, in the order written, `rests on` among them; bare names are JSON strings, whole numbers are
  numbers, lists are arrays) when it has any, and `rests_on` (the ADRs as
  `component/adr`) when it has any. `scope` is not part of it: the files a scope matches are.
  A text is the characters the spec holds: a quoted text with `\"` and `\\` unescaped, a text between
  triple quotes exactly as written, newlines and indentation included. Before hashing, each `[[…]]` in a
  text is written `[[]]`: a reference is read by what it points to, so renaming the rule it names does
  not reopen the rule that cites it. This holds for the steps of the parents that a rule takes in its
  meaning as for its own properties.
* The **steps** of a rule are its `given` list read in order. A text that is not a table makes a step
  `{"text": <the text>}`. A text that is a table is written after the step before it, as the `table` of that
  step: its rows of cells, each a list of strings. A text is a table when, after dropping blank lines and
  the spaces around each line, it has at least one line and every line starts and ends with `|` and has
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
* A machine **event** is H(J([transitions, methods])): each transition of the event as `[from, to, guard]`
  and the methods the machine lists in `verify`.

### The digest of a file

H of its bytes, after removing from its text the reference each `spec:` and `implements:` mark
names: which rule a file marks is a link, not its content. Remove, line by line:

* of a `spec:` mark (the line rules of reference §11), the reference word: the bytes from the first
  non-space character after `spec:` up to the end of the word as the mark reads it, without the comment
  closer or trailing punctuation that the mark leaves out. Not the word `spec:` before it, nor the
  `[method]` after it. A word with a character no reference has is not a mark and stays. A line with
  several marks loses each reference.
* of an `implements:` mark, everything after `implements:` and the spaces that follow it, up to the end
  of the line without trailing white space, a trailing `*/` or `-->` and the white space before them:
  all its references and the white space between them go together, so `implements: a b` and
  `implements: a` leave the same bytes.

The removal is made in every file that is valid UTF-8, also one that coverage does not read marks in
because it has a NUL byte or is over 4 MiB. A file that is not UTF-8 is hashed as it is.

### What each entry rests on

* A **check** (`methods/<unit>/<method>.json`) of a method with a runner:
  * `meaning` `rule`, above.
  * `method` `<method>`: H(J(["probata.methods/1", path, config])), the runner's path and all its
    settings as written, `inputs`, `selectors`, `timeout` and `hang` included. For a method of an
    installed package the config is `{"uses": "<package>/<capability>"}`.
  * The digest of each file, by role: `test` (marks the unit for this method; a mark in a file the
    component exempts is a sample and marks nothing), `owned` (the component's: its `owns` paths less its
    `owns not`; for `owns rest`, every file no other component owns that is not exempt and not a spec, less the component's
    own `owns not`),
    `implementation` (marked `implements:` the unit, or one of its parents), `scope` (matches a scope of the
    unit, its parents or its component), `runner-input` (matches `inputs` or `selectors`) and `runner` (the
    executable). For a package also `package` (its files) and `shared` (files other than specs that match the
    package's selectors, or that no other component owns; when the unit has `implements:` marks, only those no
    unit's marks assign). When the runner sets `suite`, `suite`: every file that counts under no
    other role of this entry, the files of its `contract` roles included, but the specs. A scope, an input or an asset that matches no file, a contract that is not
    a file that counts, and a file that cannot be read are errors that stop the command (exit 2).
  * For each component this one `depends on`: `boundary` `<component>/<boundary>`, H(J) of the boundary's
    properties as an object, and `contract`, the digest of the contract file it names.
* A **judgment** (the same file, for a `judged` method): `meaning` `rule`; `method` `<method>`,
  H(J(["judgment/1", kind, by])); `criteria` `rule`, H(J) of the list of criteria; `evidence`, each file
  its patterns match; and, for an `agent` or a `person` kind, `code`, each file that implements the unit
  (or that its component owns, when none does) or matches its scopes.
* An **adequate** review (`adequate/<unit>.json`): `meaning` `rule`; `selection` `<method>` for each
  automated method, H(J([path, config, digest of the executable])) with `inputs`, `selectors`, `timeout` and
  `hang` left out of the config, or H(J([uses, run])) for a package; and its tests. For each automated
  method, take the files that mark the unit for that method, and the files that match the runner's `selectors`
  (and a package's own files and selectors). For a marked file, each mark of the unit for that method in it
  counts as `test-function` `file#function`: H(J(text)), `text` being the string "The text of a test
  function" gives. When any of its marks cannot be sliced the file counts as `test`, the digest of the file;
  so does a file that is not UTF-8. A selected file that marks nothing is `selection-file`, its digest.
  So a change of production code or of a timeout reopens the check and not the review.
* A **composition** review (`composition/<rule>.json`) of a parent: `parent` `rule` and one `child`
  `<component>/<rule>` per direct child. Each digest is the whole 64 digits of BLAKE3 over
  J([meaning, adrs]): meaning is `{"props": {name: value}}`, without title or parent, and adrs is, for each ADR the
  rule rests on, `{"ref", "digest"}`. Code and tests never reopen it.

### The text of a test function

A mark of a test file says which function proves the unit. A client that wants the `test-function`
digests must cut that function out the way Probata does; this is the whole procedure. The cases of
`conformance/functions.json` give files, marks and the resulting text for each language.

Start from the file's text as it is hashed (normalized, with the reference of every mark removed, as
"The digest of a file" says; a file that is not UTF-8 has no function: it counts whole) and the 1-based
number `L` of the mark's line. Split the text at `\n`; a final newline makes no further line.

1. **The language** is the last extension of the path. `rs`, `swift`, `go`, `js`, `mjs`, `ts`, `tsx`,
   `jsx`, `kt`, `java`, `c`, `cc`, `cpp`, `h` and `m` are *braced*; `py` is *indented*. Any other file
   counts whole.
2. **A declaration** is a line that, split at whitespace into words, holds one of the words `fn`, `func`,
   `def`, `function` or `macro_rules!` (the first one found) after only these words: `pub`, `pub(crate)`,
   `async`, `static`, `private`, `public`, `export`, `unsafe`, `const`, `override`, `@objc`, `fileprivate`,
   `internal`, `suspend`. Its *name* is the longest run of letters, digits (any script) and `_` the next word
   starts with; a line with no next word, or whose next word does not start with such a character,
   declares nothing. (`fun`, a Java method and a C function have no such keyword: a file written in
   them counts whole, and so does an arrow function or a method of a class that follows none of the
   forms above.) Its *parameters* are the text between the first `(` of the line and the next `)`, or the
   rest of the line.
3. **Where a function starts**: at its declaration, moved up over each directly preceding line whose
   first character after the indentation is `#` or `@`, unless that line starts with `# ` (hash and space).
4. **Where a braced function ends**: scan the lines from the declaration. On each line read the
   characters left to right with a fresh quote state: outside a quote, `"` or a backtick opens a quote, `//`
   ends the line, `{` adds 1 to the depth and notes that a body opened, and `}` subtracts 1; inside a quote,
   the same character closes it unless the character before was `\` (single quotes open nothing). After a line,
   if the depth is below 0 the file cannot be delimited and counts whole; if a body opened and the depth is
   0, the function ends on that line; if the file ends first, it counts whole.
   **Where an indented function ends**: on the last non-blank line before the first non-blank line that
   is not indented deeper than the declaration (indentation is the bytes of leading white space; blank
   lines are skipped); a function with no deeper line ends on its declaration.
5. **The functions of the file**, in order: scan the lines from the first; a declaration starts a function,
   and the scan goes on after the end of a braced function (functions inside it are not found) or on the next
   line after an indented function's declaration (the functions inside it are found, and overlap it).
6. **The marked function** is the first function whose first line, counted from 0, is `L` or more and less
   than `L + 8`. With none, the file counts whole. In an indented file, a marked function whose parameters hold
   anything but nothing and `self` (a pytest fixture) makes the file count whole.
7. **The kept functions**: the marked one, and each function whose name appears in the text of a kept
   function (its lines joined with `\n`) as a whole word: an occurrence with no letter, digit or `_`
   before or after it. Every function of that name counts, and the helpers of a kept function go on in the
   same way. A kept `macro_rules!` makes the file count whole.
8. **The text** is the lines of the kept functions, each once, in file order, then an empty line, then the lines
   of the file that belong to no function (kept or not), in file order, all joined with `\n`.

### Worked example

Probata's own tests read this section, so it cannot drift from the code. The project, as a map from path to
content (one letter of `spec:` is escaped so that this page marks nothing):

```project
{
 "run.sh": "#!/bin/sh\n",
 "specs/shop.probata": "component shop {\n  owns \"src/\"\n}\n\nadr trust {\n  title: \"Deliver fast\"\n  body: \"Buyers come back.\"\n}\n\nmethod unit;\nmethod review judged agent;\nrunner unit \"run.sh\" { timeout: \"10min\" filter: \"fast\" }\n\nrule \"Buy\" {\n  given: [\"A basket\", \"\"\"\n    | sku | quantity |\n    | pen | 2        |\n  \"\"\"]\n  when: \"Pay\"\n  then: \"Deliver\"\n  verify: [unit]\n  rests on: [\"trust\"]\n\n  rule \"Refund\" {\n    given: [\"A paid order\"]\n    when: \"Return\"\n    then: \"Pay back\"\n    verify: [review]\n    criteria: [\"Once\"]\n  }\n}\n\nmachine Order {\n  verify: [unit];\n  states placed*, paid!;\n  pay: placed -> paid;\n}\n",
 "src/buy.rs": "pub fn buy() -> u32 { 1 }\n",
 "tests/buy.rs": "use shop::buy;\n\nfn assert_bought(n: u32) {\n    assert_eq!(n, 1);\n}\n\n// spe\u0063: shop/buy [unit]\n#[test]\nfn buys() {\n    assert_bought(buy());\n}\n\n#[test]\nfn buys_nothing_twice() {\n    assert_eq!(buy() + buy(), 2);\n}\n\n// spe\u0063: shop/Order/pay [unit]\n#[test]\nfn pays() {\n    assert!(true);\n}\n"
}
```

Each line gives a name, its digest and the value whose J is hashed:

```fingerprints
rule shop/buy = 057ab0c6c1eaae5d24dcc3321a1fe5f8 {"has_children":true,"props":[{"name":"given","value":["A basket","\n    | sku | quantity |\n    | pen | 2        |\n  "]},{"name":"when","value":"Pay"},{"name":"then","value":"Deliver"},{"name":"verify","value":["unit"]},{"name":"rests on","value":["trust"]}],"rests_on":["shop/trust"]}
rule shop/buy/refund = 5f65aa2da8d114ed29c060730bc85669 {"has_children":false,"props":[{"name":"given","value":["A paid order"]},{"name":"when","value":"Return"},{"name":"then","value":"Pay back"},{"name":"verify","value":["review"]},{"name":"criteria","value":["Once"]}]}
adr shop/trust = 49798df1772072773c5df0d8a54eba56 {"body":"Buyers come back.","status":"accepted","superseded_by":null,"supersedes":null,"title":"Deliver fast"}
event shop/Order/pay = b8379e9765332550866973da51b3b951 [[[["placed"],"paid",null]],["unit"]]
meaning of shop/buy = f1086840f65344517df5d9bdf899719d ["057ab0c6c1eaae5d24dcc3321a1fe5f8",["49798df1772072773c5df0d8a54eba56"]]
meaning of shop/buy/refund = 82415f4176f4f8b3385781eaf3f5daeb ["5f65aa2da8d114ed29c060730bc85669",[{"table":[["sku","quantity"],["pen","2"]],"text":"A basket"}]]
check shop/buy[unit]: method unit = f6aa521a7ee0910acf5eef1f06f6f187 ["probata.methods/1","run.sh",{"filter":"fast","timeout":"10min"}]
check shop/buy[unit] = 398541882ce1bb070a1e336778524c78 [["meaning","rule","f1086840f65344517df5d9bdf899719d"],["method","unit","f6aa521a7ee0910acf5eef1f06f6f187"],["owned","src/buy.rs","0b46f316e1f1bbc10c543447f845ffd1"],["runner","run.sh","bc1f407a11c9377c8b9b13f956b279c8"],["test","tests/buy.rs","7285bd05ecf94b7dbeb1ffaa86ef7491"]]
adequate shop/buy: selection unit = 0eb43a01636fdba46050bdde1ddf9532 ["run.sh",{"filter":"fast"},"bc1f407a11c9377c8b9b13f956b279c8"]
adequate shop/buy: test-function tests/buy.rs#buys = 73997fb9cdb12a75dfd691d9534e57e0 "fn assert_bought(n: u32) {\n    assert_eq!(n, 1);\n}\n#[test]\nfn buys() {\n    assert_bought(buy());\n}\n\nuse shop::buy;\n\n\n// spec:  [unit]\n\n\n// spec:  [unit]"
adequate shop/buy = 80314d568566792b7db8dbc2672f51a8 [["meaning","rule","f1086840f65344517df5d9bdf899719d"],["selection","unit","0eb43a01636fdba46050bdde1ddf9532"],["test-function","tests/buy.rs#buys","73997fb9cdb12a75dfd691d9534e57e0"]]
judgment shop/buy/refund[review]: method review = acac82d068cfb51b3e6329a315acdc1d ["judgment/1","agent","agent"]
judgment shop/buy/refund[review]: criteria rule = 02c3e5ea08a6c4a3df23cc63943e81a1 ["Once"]
judgment shop/buy/refund[review] = 7258727723e09629819b3c4948d87199 [["code","src/buy.rs","0b46f316e1f1bbc10c543447f845ffd1"],["criteria","rule","02c3e5ea08a6c4a3df23cc63943e81a1"],["meaning","rule","82415f4176f4f8b3385781eaf3f5daeb"],["method","review","acac82d068cfb51b3e6329a315acdc1d"]]
composition shop/buy: parent rule = 85a3cbe1d6ee7a28aee34f4f99af36f427c3a82c7ecf562135f4a64512937ed1 [{"props":{"given":["A basket","\n    | sku | quantity |\n    | pen | 2        |\n  "],"rests on":["trust"],"then":"Deliver","verify":["unit"],"when":"Pay"}},[{"digest":"49798df1772072773c5df0d8a54eba56","ref":"shop/trust"}]]
composition shop/buy: child shop/buy/refund = 5b21d604d520abd1dbf86671eb36d80c0b6cf422271ef3784147e4990aa07025 [{"props":{"criteria":["Once"],"given":["A paid order"],"then":"Pay back","verify":["review"],"when":"Return"}},[]]
composition shop/buy = 6a6f507f561a81a49adca74f42e304bf [["child","","5b21d604d520abd1dbf86671eb36d80c0b6cf422271ef3784147e4990aa07025"],["parent","rule","85a3cbe1d6ee7a28aee34f4f99af36f427c3a82c7ecf562135f4a64512937ed1"]]
```

### The ledger files

* Under `.probata/ledger/<component>/` use `methods/<rule>/<method>.json` and
  `adequate/<rule>.json`, and `composition/<rule>.json` for a parent rule; for an event, `<Machine>/<event>`
  takes the place of `<rule>`. Each document is `{"format": 1, "entries": [...]}`: any other field,
  another format or a document that is not JSON is not a ledger file, and the command that reads it fails.
  Each entry holds exactly these fields, and none other:
  * `fingerprint`: the string of the entry's fingerprint.
  * `verdict`: `met`, `unmet` or, for a method check only, `incomplete`; any other is refused.
  * `evidence`: an array of strings, empty when absent. For a method check, `blake3:<hash>` of each artifact
    the runner reported; for a capture or video judgment, `<path> <digest>` of each evidence file judged;
    empty for any other.
  * `inputs` (optional): `[{"role", "id", "digest"}, ...]`, each key a string and no other key, the list
    the fingerprint was computed from, in role and id order with the real ids. Only the newest entry keeps
    it; an older one drops it, and a writer leaves the field out when the list is empty.

  Entries are newest first. Replace a same-fingerprint verdict locally. Write via a sibling temporary
  file and rename. Retain up to eight distinct fingerprints. Merge alternating
  newest first from ours then theirs. Keep `inputs` on the newest entry of the result only. For equal
  keys union evidence and prefer unmet over incomplete over met. A reader of an adequate, composition or
  judgment file refuses `incomplete` as it refuses any other verdict that is not allowed there; a merge,
  which does not know what kind of file it joins, accepts all three verdicts. Never resolve an unreadable side by erasing it.
  Two units whose ledger paths differ only by letter case would share a file on some systems:
  `check` refuses them (`P127`).
  See [ledger rules](../../specs/ledger.probata) and the Git integration test.
* A previous completed method result is marked incomplete before forced resolution.
  Verify the enumerated spec paths and their content before and after the task.
  Rebuild links and input digests before recording results. This guards against
  stale credit during a run. It does not provide a multi-writer transaction.

## Trust

Import/export of method results uses the trusted report contract in the method protocol.
A method runner is trusted code and runs with the caller's permissions.
