# Project methods · probata.methods/1

This is the draft wire contract for [the protocol rules](../specs/protocol/protocol.feature).
The host owns references, discovery, pending work, persistence and review.
A runner maps checks to tasks and executes those tasks. Any executable language
works.

## Starting without code

```toml
# probata.toml
[method.unit]

[method.flow]
```

```gherkin
Feature: Orders

  @unit @flow
  Scenario: Protect checkout
    When a visitor opens checkout without a session
    Then require sign in and return to the same cart afterwards
```

`check` must accept this project without an installed runner. Only projects
declaring `manual` can use it. It is reserved for reminders and cannot have a
runner. Each other method can have one runner in the loaded project. It can
live in a separate spec. For example, a project that already has a Makefile
can write a small executable of its own that speaks this protocol and runs it.

```toml
# probata.toml
[runner.unit]
path = "tools/probata-make"
command = ["make", "test-unit"]
inputs = ["Makefile", "src/**"]
timeout = "10min"
```

The author of a test links the rule and method in a comment. A bare
reference or a directory name cannot choose the method. Put `spec: orders/protect-checkout [unit]`
after the language's comment opener. Keep scenarios, assertions and tool
steps in the test. The annotation is a claim for a reviewer to challenge.

## Transport

For each request the host starts a fresh executable from the project root,
with no shell. Only use trusted repositories and tools. One UTF-8 JSON object
goes to stdin, terminated by EOF. Write one JSON object to stdout, diagnostics
to stderr and exit 0. No prompts, banners or persistent state between calls.
The host rejects a missing or different protocol, output over 4 MiB, invalid
JSON, an `error` field, nonzero exit or timeout. Return `{"error":"reason"}`
for an execution problem. When no error string accompanies nonzero exit the
host can show the last five stderr lines. Resolve and run each have one hour by default, overridable with a positive whole duration in s, min or h.

## Resolve

`validate --list` discovers links locally and calls no runner; `validate` calls method runners. Group
pending linked checks by method, or include valid ones with `--all`. Pass a
nonempty array to each resolver. Within a method a check id uniquely identifies
one rule. The file set is distinct and sorted. Lines are one-based. The runner
gets user settings as JSON, excluding `inputs`, `selectors` and `timeout`. Treat the ids
as opaque and echo them exactly.

```json
{"protocol":"probata.methods/1","request":"resolve","method":"unit",
 "config":{"command":["make","test-unit"]},
 "checks":[{"id":"orders/protect-checkout[unit]","rule":"orders/protect-checkout",
 "files":["tests/auth.py"],"links":[{"file":"tests/auth.py","line":7}]}]}
```

Resolve must not run tests. Return a partition of the requested checks.
A task id must be unique within that response and nonblank. Every task must
satisfy at least one check. No omissions, additions or overlap are allowed.
The host validates the whole plan before running a task in the group. Optional
`inputs` defaults to []. Each path must already be a fingerprinted input of
**every** check assigned to that task. It cannot silently extend the input set.
`payload` is required and may be any JSON value. It is private to the runner.

```json
{"protocol":"probata.methods/1","tasks":[
 {"id":"unit-auth","satisfies":["orders/protect-checkout[unit]"],
  "inputs":["Makefile"],"payload":{"target":"auth"}}]}
```

### Checks of a convention

A convention is a rule that says `Applies to: <adr>`: it holds for every rule that rests on that
ADR (reference §5, *Conventions*). Each of its automated methods is one check per such rule, its
subject. The host sends it in the same `checks` array, with the same fields, and two more:

```json
{"id":"style/tests-give-the-time[lint]@shop/hold","rule":"style/tests-give-the-time",
 "files":["tests/hold_test.rs"],"links":[{"file":"tests/hold_test.rs","line":3}],
 "convention":{"rule":"style/tests-give-the-time","applies_to":"shop/hold-payments"},
 "subject":{"rule":"shop/hold","tests":[{"file":"tests/hold_test.rs","line":3}],
  "code":["src/hold.rs"]}}
```

- `id` is `<convention>[<method>]@<subject>`; treat it as opaque, as any id.
- `rule` is the convention, the rule the check proves.
- `convention` names the convention and the ADR it applies to.
- `subject` is what the check looks at: `rule`, the rule it is checked on; `tests`, every `spec:`
  mark that cites that rule or a rule under it, whatever its method, with the file and the line of
  the mark, sorted; and `code`, the files whose `implements:` marks name that rule, one of its
  parents or its component, sorted. Each list says why a file is there: a file that both cites the
  rule and says it implements it is in both.
- `files` and `links` hold the subject's tests, as they hold a rule's tests in any other check.

These are the only fields added: a check of a rule carries none of them, and a runner of
`probata.methods/1` that does not know them reads every check as before. A runner meant for
conventions reads `subject`, and answers for each check as for any other: `passed` and `detail`.
A test that breaks the convention makes that check fail, for that subject only. Neither the
convention nor its subjects name a file: the host finds the files from the marks, so a runner
never searches the repository for them.

## Run

For each task repeat the same envelope with `request` set to `run`, include
the task as `task` and restrict `checks` to its members. An extension should
validate that the task still follows from its inputs before starting tools.

```json
{"protocol":"probata.methods/1","request":"run","method":"unit",
 "config":{"command":["make","test-unit"]},
 "checks":[{"id":"orders/protect-checkout[unit]","rule":"orders/protect-checkout",
 "files":["tests/auth.py"],"links":[{"file":"tests/auth.py","line":7}]}],
 "task":{"id":"unit-auth","satisfies":["orders/protect-checkout[unit]"],
 "inputs":["Makefile"],"payload":{"target":"auth"}}}
```

```json
{"protocol":"probata.methods/1","results":[
 {"id":"orders/protect-checkout[unit]","passed":true,
  "detail":"auth tests passed","artifacts":["reports/auth.xml"]}]}
```

A run request also carries `limits.execution`, the method's `timeout` in
seconds, and, during `probata validate`, `pass`: a folder that lasts the whole
verification, where an extension can keep what it already ran so a target that
two tasks share runs once. The host empties it before the pass and removes it
after.

By default the host stops a run that takes longer than `timeout`. A capability
that declares `"limits": ["execution"]` in its descriptor applies the timeout
itself, to the execution alone: a tool waiting in a queue does not use it up.
The host then bounds the whole call, queue included, by the runner's `hang`
setting, four hours by default. When the host stops a run it sends `SIGTERM`
to the executable's process group and `SIGKILL` 15 seconds later: an extension
that starts tools in their own sessions stops them on `SIGTERM`.

`passed` is a boolean and `detail` a required string. Failure of an assertion
is a normal result with `passed: false`. Infrastructure failure is an error.
An omitted result leaves its check pending. A duplicate or foreign id invalidates
the task's response. Optional `artifacts` defaults to []. If supplied, paths
must be relative readable files under the root, with no empty, dot or parent
segments and no symlink escape. Validate all reports before writing verdicts.
The ledger keeps digests. The runner owns any files it produces. Probata
streams these files without copying bytes by default. Use an ignored output
directory, such as .probata/runs/media, for ephemeral output. An existing
tracked output file remains tracked. Probata never stages, uploads, downloads
or deletes a recording. The graph exposes local availability separately from
the verdict. No video requirement follows from a method's name.

## Saying what tests read

A capability that declares `"reads": true` answers each passing result with `reads`: the
project-relative files and folders (`dir/`, `./` for the root) its tests depend on.

```json
{"id":"cart/buy[unit]","passed":true,"detail":"passed","artifacts":[],
 "reads":["cart/","cart/buy.rs","cart/buy_test.rs"]}
```

Only those reopen the check, with the rule, its decisions and contracts, the runner and the extension:
the code that says `implements:` the rule no longer does, nor do the capability's `selectors`. The host
keeps the list with the result and compares it on its own, without calling the extension. A folder
counts by the names it holds. A pass records nothing, and its check stays pending, when the list is
empty, leaves out a file that cites the rule, names anything that is not a file or folder of the project,
or names something that changed while the run lasted. A capability without `reads` behaves as before,
and its `reads` are ignored.

## Applying evidence

Before the checks of each method, read the ledger again and, without `--all`,
leave out those another run has passed since this one chose what to run. A
retry marks any previous completed result incomplete before resolving. Recheck
the spec snapshot and recompute linked files and fingerprints after execution.
If a checked input changed, withhold credit. Store one verdict per reported
check. See [runtime](contracts/runtime.md) for fingerprints. A rule passes once
all its automated methods pass. Whether their combined evidence proves it is an
adequate review made on demand, refused before every method passes, printed and
never recorded. The unit test might prove denial and the flow test the return
path. Neither a tool exit code nor a claimed link can supply that verdict. The
client chooses who reviews and when.

Run `tools/protocol_test.sh /absolute/path/to/probata` for a standalone
multi-method example, including invalid plans and two digest vectors. Use
[the Bazel adapter](../extensions/bazel/README.md) for target-level evidence.

## Selection and inputs

Both `inputs` and `selectors` accept arrays of project-relative patterns.
A matched selector affects both the test result and the review, since a
file such as BUILD.bazel can change which tests run. A plain input only
affects execution. A file that neither list matches, no mark claims and no
package owns is not an input. The host checks both lists against the files that count.
The runner receives neither list. Executable name, bytes, remaining settings,
linked files and any linked decisions also participate in the review.

## Trusted CI exchange · probata.results/1

In a trusted checkout export to a **new** file outside the files that count.

```sh
probata validate --all --report /tmp/probata-ci.json
```

The report is written for a completed set of configured method checks, even
if some tests fail or reviews are pending. A pending review still gives exit 1.
Collect the report even on failure. Without --all the export may include
current cached results. Missing links and methods without a runner still
block validation and have no report entry. The report never carries approvals.
A retry interrupted before a complete result prevents a new complete export.

```json
{"protocol":"probata.results/1","results":[
  {"id":"cart/buy[unit]","fingerprint":"f1fa187d567b25d01113239c634215af",
   "passed":true,"artifacts":[{"path":"reports/receipt.txt",
   "digest":"blake3:6437b3ac38465133ffb63b75273a8db5"}]}
]}
```

The fingerprint here is illustrative. Import using
`probata validate --import /tmp/probata-ci.json` in the matching project.
Do not combine import with --all or --report. The host rejects unknown fields,
reports over 16 MiB, incompatible versions, unknown, repeated or omitted checks,
invalid artifact paths or digests and stale inputs before updating any result.
Each outcome replaces the local execution verdict at that fingerprint. No test
runner starts on import. Existing typed schemas can still require describe.
The transport is an explicit trust boundary. Matching fingerprints establish
input equivalence, not authenticity or recency. Accept reports only from a
trusted job. A client must enforce provenance and choose which attempt to import.
Standalone JUnit XML lacks Probata's input fingerprints. Run `probata validate --report`
inside the CI job to produce a bound report instead.

## Automatic delivery

A plain `probata validate` publishes completed method results under
`.probata/runs/results.json`, including failures and cases awaiting review.
The location is ignored by Git. Read this file to collect a CI result or
display a run in a client. The optional --report flag writes an additional
copy for compatibility. Media remain with the producer. To preserve selected
artifacts archive them separately with the report. An interrupted attempt
leaves no complete report. No upload, retention policy or media copy is implicit.

## Installed capabilities

```toml
# probata.toml
[method.unit]
uses = "bazel/test"

[method.cli]
uses = "bazel/test"

[method.manual]
```

A binding selects a package capability by name. See
extensions/bazel/extension.json for a complete descriptor. Before installation
a marked test is unrun. Once installed, the host reads
extensions/NAME/extension.json, checks the package name, version and protocol
and requires the requested capability. Each capability supplies three executable
paths relative to its package, invoked from the project root without a shell.
A single executable can implement all three. No executable runs during discovery.
Do not install or run untrusted extensions.

Each request carries uses, the full capability id. Resolve returns the tasks
described above. Run returns an opaque evidence value alongside protocol.
The host sends the same task and checks to the evidence operation with this
value. Only its validated results may be credited. Validation of identifiers,
files and current fingerprints remains with the host. A package's version,
descriptor and commands are part of the fingerprint. Discovery uses a conservative
scope of tracked project files outside .probata/ and excludes the spec files
(`.feature` and their TOML and Markdown companions), whose rule meanings are tracked separately. The optional selectors in the
descriptor name build inputs that also reopen the checks of the method. A descriptor and
each capability may carry a `description`, which `probata extensions` shows.

A `runner` for a method that uses a capability gives that capability its
settings; it must name the capability's run command (`P119` otherwise):

```toml
# probata.toml
[method.unit]
uses = "bazel/test"

[runner.unit]
path = "extensions/bazel/probata-bazel"
timeout = "20min"
```

A `runner` for a method without `uses` names any executable that speaks the
same protocol and answers `run` with its results directly, with no evidence
operation.

`probata install <folder>` checks a descriptor (name, version, protocol, every
capability's commands and limits) and copies the folder to `extensions/<name>`, leaving out the files that carry spec marks (the package's own tests) unless they are commands;
it refuses to replace an installed one without `--replace` and runs none of its
commands. It checks the copy, staged beside its place, before swapping it in, so
a link it refuses or a hidden command it leaves out installs nothing. `probata extensions` lists what is installed, each capability's
`uses` name, what it says it does and the methods that use it.

<!-- implements: repository -->
