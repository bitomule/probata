# Runtime and storage contract

Use the [CLI reference](../reference.md) for flags, rendering, diagnostic codes
and the classic and typed commands. This chapter defines the additions for
[project methods](../method-protocol.md). Treat the two execution models as
distinct when loading a mixed workspace.

## Workspace

Use a supplied root for project-relative paths. For default project discovery
choose the specs directory when present, otherwise the project itself. Explicit
paths replace this selection. Recursively collect regular .probata files, skipping
dot directories, target and node_modules. Sort and deduplicate paths, read UTF-8
and retain the complete source snapshots. Collect diagnostics in file and position
order. Keep JSON stdout parseable. With PROBATA_TIMING set to a nonempty value
other than 0, emit phase durations and cumulative milliseconds on stderr.

For coverage and validation, enumerate Git's tracked paths including intent-to-add,
then read working tree bytes. Never count an exempt file's sample references.
An index cache must be observationally equivalent to rescanning, including unstaged
changes, deletions and new method names. Test selection is per exact (reference,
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
4. `validate --json` returns an object with status clean or pending and items,
   each carrying kind, subject, state, read and method when applicable. Return
   0 for no blocking items, 1 for pending and 2 for unreadable input. It never
   executes method runners. The older typed providers may still describe/check.
   `verify` resolves and executes pending checks and reports remaining work.
   `--all` includes current passes. A pending method review still gives exit 1.
   In mixed projects use validate or status --strict to gate the whole project,
   since classic verify only reports execution. Never interpret advice as a pass.
5. The ledger, status, graph and read commands must agree on each rule's state.
   A failed method cannot be masked by a successful method. On retry avoid
   rerunning a current success. If the review fingerprint remains identical,
   restoring execution can reuse an existing review.

## Fingerprints and compatibility

H is the first 32 lowercase hex digits of BLAKE3 over bytes. For structured
data hash compact UTF-8 JSON with no trailing newline. Preserve array and
declaration order. Sort maps of file paths and method names lexicographically.
Preserve runner settings in declaration order. File content uses raw bytes.
Use H("abc") = 6437b3ac38465133ffb63b75273a8db5 and H(empty) =
af1349b9f5f9a1a6a0404dea36dcc949 as sanity checks.

The meaning of a method rule is H of the following object, substituting the
rule's id, title and ordered name/value properties. Strip source locations.
Bare names become JSON strings.

```json
{"id":"buy","trigger":null,"does":[],"says":null,"because":null,"decides":null,"cases":[],"otherwise":null,"examples":[],"judged":null,"facts":[],"title":"Buy","props":[{"name":"when","value":"Pay"},{"name":"then","value":"Deliver"},{"name":"verify","value":["unit","flow"]}]}
```

* For a method rule with decision links, include the normalized links in
  the rule meaning and hash the ordered pair of the rule digest and the
  ordered list of decision digests before deriving execution or review.
* Execution hashes the array `["probata.methods/1",checkId,meaning,runnerPath,settings,hashes]`.
  Include all settings, including inputs and timeout. Hashes maps paths to H of
  marked files, component-owned files after exclusions, tracked files matching
  runner inputs and selectors, and the runner executable.
* Review hashes `["method-review/1",reference,meaning,selection,tests]`. Selection
  maps each automated method to `[runnerPath,config,H(executable)]`, with the
  three host settings removed. Tests maps the union of marked paths and selector inputs to their hashes.
  Changes to test selection or tests demand fresh review. Production or timeout
  changes only reopen execution unless the same file also contains linked tests.
* Under `.probata/ledger/<component>/` use `methods/<rule>/<method>.json` and
  `adequate/<rule>.json`. Each document has format 1 and entries newest first,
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

## Compatibility surfaces

Retain the classic test-file and typed rule histories, adequate and judged
records, identifiers, event and case semantics of reference sections 14–15.
Classic tests are selected through a used runner. Resolve mav parameters without
shell interpolation. Query Bazel labels once per file and reuse each target
within a run. A classic judged rule may rely on capture combinations, a video,
agent evidence or a person's decision. For typed rules implement the independent
[describe/check/run protocol](../extension-protocol.md). Never require a typed
extension to implement method batching or change its declared adequacy policy.

Classic and typed pass histories are success-only and do not have the full
method rerun safeguards. Tool settings and executable changes can evade old
fingerprints. These are compatibility risks to test during migration. Do not
derive a new green verdict from an unfamiliar fingerprint. Reverify instead.
Import/export of method results uses the trusted report contract in the method protocol.
An extension is trusted code and runs with the caller's permissions.
