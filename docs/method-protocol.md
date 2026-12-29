<!-- spec: protocol/projects-can-connect-independent-tools-and-check-their-results/exchange-checks-with-independent-tools -->

# Runner protocol · probata.methods/1

This is the draft wire contract for [the protocol rules](../specs/protocol/protocol.feature).
The host owns references, discovery, pending work, persistence and review.
A runner maps checks to tasks and executes those tasks. Any executable language
works.

## Starting without code

```toml
# probata.toml
[runner.make]
```

```gherkin
Feature: Orders

  Scenario: Protect checkout
    When a visitor opens checkout without a session
    Then require sign in and return to the same cart afterwards
```

`check` must accept this project before anything can run its tests. What runs them is
an installed extension or an executable of the project, each with one name: the folder of the extension
or the `[runner.<name>]` of the executable. A rule with no tag uses the only one there
is. When there are several, a tag on the rule or its feature names one (`@make`), and a rule
cannot name two. For example, a project that already has a Makefile
can write a small executable of its own that speaks this protocol and runs it.
The judgments (`agent`, `person`, `capture`, `video`) and the `manual` reminder are built in and
never reach a runner.

```toml
# probata.toml
[runner.make]
path = "tools/probata-make"
command = ["make", "test-unit"]
inputs = ["Makefile", "src/**"]
timeout = "10min"
```

The author of a test links it to its rule in a comment. The mark names the rule
and nothing else: the rule says what runs its tests. Put `spec: orders/protect-checkout`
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

`validate --list` discovers links locally and calls no runner; `validate` calls the runners. Group
pending linked checks by runner, or include valid ones with `--all`. Pass a
nonempty array to each resolver. The field `method` holds the name of the runner, `bazel` or
`make`, and a check id is the rule and that name in brackets. Within a runner a check id uniquely identifies
one rule. The file set is distinct and sorted. Lines are one-based. The runner
gets user settings as JSON, excluding `inputs`, `selectors` and `timeout`. Treat the ids
as opaque and echo them exactly.

```json
{"protocol":"probata.methods/1","request":"resolve","method":"make",
 "config":{"command":["make","test-unit"]},
 "checks":[{"id":"orders/protect-checkout[make]","rule":"orders/protect-checkout",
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
 {"id":"unit-auth","satisfies":["orders/protect-checkout[make]"],
  "inputs":["Makefile"],"payload":{"target":"auth"}}]}
```

### Checks of a convention

A convention is a rule that says `Applies to: <adr>`: it holds for every rule that rests on that
ADR (reference §5, *Conventions*). What runs its tests makes one check per such rule, its
subject. The host sends it in the same `checks` array, with the same fields, and two more:

```json
{"id":"style/tests-give-the-time[lint]@shop/hold","rule":"style/tests-give-the-time",
 "files":["tests/hold_test.rs"],"links":[{"file":"tests/hold_test.rs","line":3}],
 "convention":{"rule":"style/tests-give-the-time","applies_to":"shop/hold-payments"},
 "subject":{"rule":"shop/hold","tests":[{"file":"tests/hold_test.rs","line":3}],
  "code":["src/hold.rs"]}}
```

- `id` is `<convention>[<runner>]@<subject>`; treat it as opaque, as any id.
- `rule` is the convention, the rule the check proves.
- `convention` names the convention and the ADR it applies to.
- `subject` is what the check looks at: `rule`, the rule it is checked on; `tests`, every `spec:`
  mark that cites that rule or a rule under it, with the file and the line of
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
{"protocol":"probata.methods/1","request":"run","method":"make",
 "config":{"command":["make","test-unit"]},
 "checks":[{"id":"orders/protect-checkout[make]","rule":"orders/protect-checkout",
 "files":["tests/auth.py"],"links":[{"file":"tests/auth.py","line":7}]}],
 "task":{"id":"unit-auth","satisfies":["orders/protect-checkout[make]"],
 "inputs":["Makefile"],"payload":{"target":"auth"}}}
```

```json
{"protocol":"probata.methods/1","results":[
 {"id":"orders/protect-checkout[make]","passed":true,
  "detail":"auth tests passed","artifacts":["reports/auth.xml"]}]}
```

A run request also carries `limits.execution`, the runner's `timeout` in
seconds, and, during `probata validate`, `pass`: a folder that lasts the whole
verification, where an extension can keep what it already ran so a target that
two tasks share runs once. The host empties it before the pass and removes it
after.

### Targets

A runner whose tests are made of targets with a fingerprint of their own, such as the ones of a build tool, can
share what passed. Its answer to `run` then carries `targets`, beside `results` or `evidence`:

```json
{"protocol":"probata.methods/1","results":[],
 "targets":[{"id":"//shop:pay_test","fingerprint":"0c1f6d1e8a3b4f6a9e2d7c5b","passed":true}]}
```

`id` has no spaces, and `fingerprint` is 24 lowercase hexadecimal digits that change with anything the target
depends on and do not depend on where the clone is. Name only targets that ran, or whose pass was already
recorded: one that was skipped or could not be built has no outcome. The host keeps each pass in the
ledger, takes out the fingerprint of a failure, and refuses the whole answer when a target is malformed or comes twice.

The next `run` request carries `passed`, a table of each target of that runner, or of any that runs the same extension, to the fingerprints it passed at. A
target whose present fingerprint is there need not run. Without passes the field is absent. Both fields are
optional: a runner that ignores them works as before.

`validate --list --targets <expression>` sends the run command a request with `"request":"targets"`, the
`config`, and the expression as `select`. The runner answers with `targets`, the ones the expression chooses with their
present fingerprint and no `passed`, and runs no test. A runner that cannot answers with an `error`.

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
the verdict. No video requirement follows from a runner's name.

## Applying evidence

Before the checks of each runner, read the ledger again and, without `--all`,
leave out those another run has passed since this one chose what to run. A
retry marks any previous completed result incomplete before resolving. Recheck
the spec snapshot and recompute linked files and fingerprints after execution.
If a checked input changed, withhold credit. Keep one verdict per reported
check in this clone, and write the state of a component to the ledger once every check of it passes. See [runtime](contracts/runtime.md) for fingerprints. A rule passes once
all its tests pass and its judgments hold. Whether the tests together prove it is an
adequate review made on demand, refused before every test passes, printed and
never recorded. One test might prove denial and another the return
path. Neither a tool exit code nor a claimed link can supply that verdict. The
client chooses who reviews and when.

Run `tools/protocol_test.sh /absolute/path/to/probata` for a standalone
example with several runners, including invalid plans and two digest vectors. Use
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

The report is written for a completed set of checks that have a runner, even
if some tests fail or reviews are pending. A pending review still gives exit 1.
Collect the report even on failure. Without --all the export may include
current cached results. Missing links and tests without a runner still
block validation and have no report entry. The report never carries approvals.
A retry interrupted before a complete result prevents a new complete export.

```json
{"protocol":"probata.results/1","results":[
  {"id":"cart/buy[make]","fingerprint":"f1fa187d567b25d01113239c",
   "passed":true,"artifacts":[{"path":"reports/receipt.txt",
   "digest":"blake3:6437b3ac38465133ffb63b75273a8db5"}]}
]}
```

The fingerprint here is illustrative. Import using
`probata validate --import /tmp/probata-ci.json` in the matching project.
Do not combine import with --all or --report. The host rejects unknown fields,
reports over 16 MiB, incompatible versions, unknown, repeated or omitted checks,
invalid artifact paths or digests and stale inputs before updating any result.
The checks of one component share its state as their fingerprint.
Each outcome replaces the local execution verdict at that fingerprint. No test
runner starts on import. Existing typed schemas can still require describe.
The transport is an explicit trust boundary. Matching fingerprints establish
input equivalence, not authenticity or recency. Accept reports only from a
trusted job. A client must enforce provenance and choose which attempt to import.
Standalone JUnit XML lacks Probata's input fingerprints. Run `probata validate --report`
inside the CI job to produce a bound report instead.

## Automatic delivery

A plain `probata validate` publishes completed results under
`.probata/runs/results.json`, including failures and cases awaiting review.
The location is ignored by Git. Read this file to collect a CI result or
display a run in a client. The optional --report flag writes an additional
copy for compatibility. Media remain with the producer. To preserve selected
artifacts archive them separately with the report. An interrupted attempt
leaves no complete report. No upload, retention policy or media copy is implicit.

## Installed capabilities

```toml
probata install path/to/extensions/bazel
```

An installed extension runs the tests of every rule, or of those tagged with its name
when there is more than one; nothing in `probata.toml` declares it. See
extensions/bazel/extension.json for a complete descriptor. Before installation
a marked test is unrun. Once installed, the host reads
extensions/NAME/extension.json and checks the package name, version and protocol.
An extension offers exactly one capability: one with several is refused. It supplies three executable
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
descriptor name build inputs that also reopen its checks. A descriptor and
its capability may carry a `description`, which `probata extensions` shows.

A `[runner.<extension>]` table gives an installed extension its
settings. It needs no `path`; one it gives must be the extension's run command (`P119` otherwise):

```toml
# probata.toml
[runner.bazel]
timeout = "20min"
```

A `[runner.<name>]` with the name of no extension names, with its `path`, any executable that speaks the
same protocol and answers `run` with its results directly, with no evidence
operation.

`probata install <folder>` checks a descriptor (name, version, protocol, every
capability's commands and limits) and copies the folder to `extensions/<name>`, leaving out the files that carry spec marks (the package's own tests) unless they are commands;
it refuses to replace an installed one without `--replace` and runs none of its
commands. It checks the copy, staged beside its place, before swapping it in, so
a link it refuses or a hidden command it leaves out installs nothing. `probata extensions` lists what is installed, what each
says it does and the rules it runs.

