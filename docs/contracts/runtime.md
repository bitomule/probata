# Runtime and storage contract

Use the [CLI reference](../reference.md) for flags, rendering and diagnostic
codes. This chapter defines how [project methods](../method-protocol.md) run,
are recorded and are merged.

## Workspace

Use a supplied root for project-relative paths. For default project discovery
choose the specs directory when present, otherwise the project itself. Explicit
paths replace this selection. Recursively collect regular .probata files, skipping
dot directories, target and node_modules. Sort and deduplicate paths, read UTF-8
and retain the complete source snapshots. Collect diagnostics in file and position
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

1. Walk the root. Skip `.git`. Do not follow symbolic links; a link to a regular file counts, any other
   entry does not. A file matched by a `.gitignore` or a `.probataignore` (gitignore syntax) at or
   below the root does not count. The user's global git ignore, `.git/info/exclude` and ignore files
   above the root are not read, because they differ between machines. A file that is not on disk
   does not count, whatever git holds.
2. Name each file by its path from the root with `/` as separator, whatever the system, and sort the
   paths by their UTF-8 bytes.
3. Read each file as bytes. A file is text unless its first 8000 bytes hold a NUL byte, as git decides.
   In text, every `\r\n` is read as `\n`; a lone `\r` stays. A binary file is read as it is. Spec files
   are read the same way, and one that is not UTF-8 is `P000`.

```normalization
"a\r\nb\r\n"  ->  "a\nb\n"
"a\rb\r\r\n"  ->  "a\rb\r\n"
"\0a\r\n"      ->  "\0a\r\n"
```

`git ls-files` is never asked. To validate an old commit, deploy it (`git worktree add <folder> <rev>`)
and validate that folder.

## Fingerprints and compatibility

H is the first 32 lowercase hex digits of BLAKE3 over bytes. J is the canonical JSON
text of a value: UTF-8, compact, with no trailing newline, the keys of every object sorted
at every depth and arrays in their order. Characters outside ASCII are written as they are. File content uses the bytes "Files and bytes" gives.
Use H("abc") = 6437b3ac38465133ffb63b75273a8db5 and H(empty) =
af1349b9f5f9a1a6a0404dea36dcc949 as sanity checks.

Every ledger entry, whatever its kind, has one fingerprint: H(J(list)), where list holds one
`[role, id, digest]` for each thing the result rests on, each role and id once, sorted by role,
then id, then digest. In a `child` the id is written `""`, after which the list is sorted, so renaming a
child keeps its parent's review. The ledger stores the same list in `inputs`, with the real ids.

### The meaning of a unit

* A **rule**'s own meaning is H(J) of its model without source locations, `id`, `title` and
  `parent`, so a rename keeps what was proven: `has_children`, `props` (each property as `name` and
  `value`, in the order written, `rests on` among them; bare names are JSON strings) when it has any, and `rests_on` (the ADRs as
  `component/adr`) when it has any. `scope` is not part of it: the files a scope matches are.
* The digest of role `meaning` starts as the rule's own meaning m and then takes, in this order and only
  where the rule has them: the `given` steps of its parents, outermost first, m = H(J([m, steps]));
  its ADRs, m = H(J([m, [digest of each ADR]])); its assets, m = H(J([m, "assets", {path: H(file)}])).
* An **ADR** is H(J) of `status`, `title`, `body`, `supersedes` and `superseded_by`, `null` when absent.
* A machine **event** is H(J([transitions, methods])): each transition of the event as `[from, to, guard]`
  and the methods the machine lists in `verify`.

### The digest of a file

H of its bytes, after removing from its text the reference each `spec:` and `implements:` mark
names (not the word before it nor the `[method]` after it): which rule a file marks is a link, not its
content. A file that is not UTF-8 is hashed as it is.

### What each entry rests on

* A **check** (`methods/<unit>/<method>.json`) of a method with a runner:
  * `meaning` `rule`, above.
  * `method` `<method>`: H(J(["probata.methods/1", path, config])), the runner's path and all its
    settings as written, `inputs`, `selectors`, `timeout` and `hang` included. For a method of an
    installed package the config is `{"uses": "<package>/<capability>"}`.
  * The digest of each file, by role: `test` (marks the unit for this method), `owned` (the component's),
    `implementation` (marked `implements:` the unit), `scope` (matches a scope of the unit, its parents or
    its component), `runner-input` (matches `inputs` or `selectors`) and `runner` (the executable). For a
    package also `package` (its files) and `shared` (files outside `.probata/` other than specs that match the package's
    selectors, or that no other component owns; when the unit has `implements:` marks, only those no
    unit's marks assign). When the runner sets `suite`, `suite`: every file counted under no
    other role, but the specs and `.probata/`.
  * For each component this one `depends on`: `boundary` `<component>/<boundary>`, H(J) of the boundary's
    properties as an object, and `contract`, the digest of the contract file it names.
* A **judgment** (the same file, for a `judged` method): `meaning` `rule`; `method` `<method>`,
  H(J(["judgment/1", kind, by])); `criteria` `rule`, H(J) of the list of criteria; `evidence`, each file
  its patterns match; and, for an `agent` or a `person` kind, `code`, each file that implements the unit
  (or that its component owns, when none does) or matches its scopes.
* An **adequate** review (`adequate/<unit>.json`): `meaning` `rule`; `selection` `<method>` for each
  automated method, H(J([path, config, digest of the executable])) with `inputs`, `selectors`, `timeout` and
  `hang` left out of the config, or H(J([uses, run])) for a package; and its tests. A test counts as `test-function`
  `file#function`, H(J) of the text of the marked function, its same-file helpers and the lines outside
  every function, where `src/functions.rs` can delimit them, and otherwise as `test`, the digest of the
  file. `selection-file` holds the files that match `selectors` and mark nothing.
  So a change of production code or of a timeout reopens the check and not the review.
* A **composition** review (`composition/<rule>.json`) of a parent: `parent` `rule` and one `child`
  `<component>/<rule>` per direct child. Each digest is the whole 64 digits of BLAKE3 over
  J([meaning, adrs]): meaning is `{"props": {name: value}}`, without title or parent, and adrs is, for each ADR the
  rule rests on, `{"ref", "digest"}`. Code and tests never reopen it.

### Worked example

Probata's own tests read this section, so it cannot drift from the code. The project, as a map from path to
content (one letter of `spec:` is escaped so that this page marks nothing):

```project
{
 "run.sh": "#!/bin/sh\n",
 "specs/shop.probata": "component shop {\n  owns \"src/\"\n}\n\nadr trust {\n  title: \"Deliver fast\"\n  body: \"Buyers come back.\"\n}\n\nmethod unit;\nmethod review judged agent;\nrunner unit \"run.sh\" { timeout: \"10min\" filter: \"fast\" }\n\nrule \"Buy\" {\n  when: \"Pay\"\n  then: \"Deliver\"\n  verify: [unit]\n  rests on: [\"trust\"]\n\n  rule \"Refund\" {\n    given: \"A paid order\"\n    when: \"Return\"\n    then: \"Pay back\"\n    verify: [review]\n    criteria: [\"Once\"]\n  }\n}\n\nmachine Order {\n  verify: [unit];\n  states placed*, paid;\n  pay: placed -> paid;\n}\n",
 "src/buy.rs": "pub fn buy() -> u32 { 1 }\n",
 "tests/buy.rs": "// spe\u0063: shop/buy [unit]\n#[test]\nfn buys() {\n    assert_eq!(shop::buy(), 1);\n}\n"
}
```

Each line gives a name, its digest and the value whose J is hashed:

```fingerprints
rule shop/buy = dd2151c44a3ad886357f16201025cf03 {"has_children":true,"props":[{"name":"when","value":"Pay"},{"name":"then","value":"Deliver"},{"name":"verify","value":["unit"]},{"name":"rests on","value":["trust"]}],"rests_on":["shop/trust"]}
rule shop/buy/refund = 2a8c65d67af5839caa604df220178eac {"has_children":false,"props":[{"name":"given","value":"A paid order"},{"name":"when","value":"Return"},{"name":"then","value":"Pay back"},{"name":"verify","value":["review"]},{"name":"criteria","value":["Once"]}]}
adr shop/trust = 49798df1772072773c5df0d8a54eba56 {"body":"Buyers come back.","status":"accepted","superseded_by":null,"supersedes":null,"title":"Deliver fast"}
event shop/Order/pay = b8379e9765332550866973da51b3b951 [[[["placed"],"paid",null]],["unit"]]
meaning of shop/buy = 48f78b51deca5f0f7148cd4ae0ad6e5c ["dd2151c44a3ad886357f16201025cf03",["49798df1772072773c5df0d8a54eba56"]]
check shop/buy[unit]: method unit = f6aa521a7ee0910acf5eef1f06f6f187 ["probata.methods/1","run.sh",{"filter":"fast","timeout":"10min"}]
check shop/buy[unit] = 787b05d8fc749e3b37a3ef2c56ae3345 [["meaning","rule","48f78b51deca5f0f7148cd4ae0ad6e5c"],["method","unit","f6aa521a7ee0910acf5eef1f06f6f187"],["owned","src/buy.rs","0b46f316e1f1bbc10c543447f845ffd1"],["runner","run.sh","bc1f407a11c9377c8b9b13f956b279c8"],["test","tests/buy.rs","115dc2e6ff3ecc212471fd03d3e3be9a"]]
adequate shop/buy: selection unit = 0eb43a01636fdba46050bdde1ddf9532 ["run.sh",{"filter":"fast"},"bc1f407a11c9377c8b9b13f956b279c8"]
adequate shop/buy: test-function tests/buy.rs#buys = 85ffe0c4f0d4c954eb4d5b76c05b4192 "#[test]\nfn buys() {\n    assert_eq!(shop::buy(), 1);\n}\n\n// spe\u0063:  [unit]"
adequate shop/buy = 18722ab6f1398abf0b9e187b202036a9 [["meaning","rule","48f78b51deca5f0f7148cd4ae0ad6e5c"],["selection","unit","0eb43a01636fdba46050bdde1ddf9532"],["test-function","tests/buy.rs#buys","85ffe0c4f0d4c954eb4d5b76c05b4192"]]
judgment shop/buy/refund[review]: method review = acac82d068cfb51b3e6329a315acdc1d ["judgment/1","agent","agent"]
judgment shop/buy/refund[review]: criteria rule = 02c3e5ea08a6c4a3df23cc63943e81a1 ["Once"]
judgment shop/buy/refund[review] = 21ea36a5fbc2d030d9f3a80b22853792 [["code","src/buy.rs","0b46f316e1f1bbc10c543447f845ffd1"],["criteria","rule","02c3e5ea08a6c4a3df23cc63943e81a1"],["meaning","rule","2a8c65d67af5839caa604df220178eac"],["method","review","acac82d068cfb51b3e6329a315acdc1d"]]
composition shop/buy: parent rule = 28850568f8f3b3c00cc21a2c080f446209d20618d3404fe5049ef5fa1ac0ec72 [{"props":{"rests on":["trust"],"then":"Deliver","verify":["unit"],"when":"Pay"}},[{"digest":"49798df1772072773c5df0d8a54eba56","ref":"shop/trust"}]]
composition shop/buy: child shop/buy/refund = b24b0014a6d18ff4c27d04c9c42b45414c41a2f971458757ef22e82ca4213f75 [{"props":{"criteria":["Once"],"given":"A paid order","then":"Pay back","verify":["review"],"when":"Return"}},[]]
composition shop/buy = 1822012607a90ee8182c77a3d9a75fcd [["child","","b24b0014a6d18ff4c27d04c9c42b45414c41a2f971458757ef22e82ca4213f75"],["parent","rule","28850568f8f3b3c00cc21a2c080f446209d20618d3404fe5049ef5fa1ac0ec72"]]
```

### The ledger files

* Under `.probata/ledger/<component>/` use `methods/<rule>/<method>.json` and
  `adequate/<rule>.json`, and `composition/<rule>.json` for a parent rule. Each document has format 1 and entries newest first,
  each containing fingerprint, verdict and evidence (an array of blake3: prefixed
  artifact hashes, empty when absent). Reject unknown fields and invalid method
  verdicts. Replace a same-key verdict locally. Write via a sibling temporary
  file and rename. Retain up to eight distinct fingerprints. Merge alternating
  newest first from ours then theirs. For equal keys union evidence and prefer
  unmet over incomplete over met. Never resolve an unreadable side by erasing it.
  See [ledger rules](../../specs/ledger.probata) and the Git integration test.
* A previous completed method result is marked incomplete before forced resolution.
  Verify the enumerated spec paths and their content before and after the task.
  Rebuild links and input digests before recording results. This guards against
  stale credit during a run. It does not provide a multi-writer transaction.

## Trust

Import/export of method results uses the trusted report contract in the method protocol.
A method runner is trusted code and runs with the caller's permissions.
