# Extensions

## Project methods (`probata.methods/1`)

A rule names methods and tests link themselves with a method annotation.
[Suite](suite/README.md) runs one command per batch with optional JUnit results.
[Bazel](bazel/README.md) maps linked files to targets and reads build events.
See the [wire contract](../docs/method-protocol.md) for both executables.
The type providers below use a separate interface.

## Executables that offer rule types (`probata.extension/1`)

| Folder | Type | Evidence | `check` decides | `run` |
|---|---|---|---|---|
| `e2e/` | `e2e`: `session`, `from`, `open` (text: the link itself), `expect`, `back to` | mav flows (`**/*.yaml`) | every property, from the flow's steps; `open` must also be an absolute link with a scheme | `mav run <flow> --param=…` |
| `unit/` | `unit`: `when`, `then`, optional `examples` (`[Text]`, for readers) | the files the `tests` setting matches | nothing: the text is for readers, assertions are not read, and the proof is the cited test passing | `bazel query` the targets, `bazel test` them |

A project declares one with `extension <name> "<path to the executable>" { settings }` and writes
`rule "Title": <type> { … }`; see the [protocol](../docs/extension-protocol.md) and
`examples/deeplink/`. Both are Python 3, standard library only; `python3 e2e/test_e2e.py` and
`python3 unit/test_unit.py` run their tests.

## Typed facts and runners declared in a spec

Generic extensions a project can copy into its specs and adjust. Each one adds a typed fact to
rules and says where that fact's evidence lives; `probata check` validates every use like a core
fact, the LSP completes it, and `probata coverage` links the files it finds to the rule (and fails
with `C007` when a pattern finds nothing, so a renamed test never goes unnoticed). An extension can
also declare a **runner** that runs the tests citing a rule (see [Runners](#runners-extensions-that-run-tests)).

| File | Fact | Evidence |
|---|---|---|
| `snapshot-testing.probata` | `snapshot test: "CardTests", name: "testReserved";` | Reference images a snapshot test recorded: `**/__Snapshots__/{test}/{name}.*.png` |
| `maestro.probata` | `flow file: "buyer_completes_purchase";` | End-to-end UI flows, one YAML file per flow: `.maestro/**/{file}.yaml` |
| `golden-files.probata` | `golden spec: "CheckoutSpec", scenario: "pays";` | Reviewed golden JSON references: `**/References/{spec}*{scenario}*.json` |

All three declare `component testing;`. Copy the ones you need into your specs (keep the
component, or rename it) and change the `evidence` pattern to where your project keeps those files.

## How an extension is written

```
component testing;

extension golden-files {
  says "A golden-file test: its reviewed reference files are frozen examples of the rule.";
  fact golden {
    spec: Text;
    scenario: Text?;
  }
  evidence "**/References/{spec}*{scenario}*.json";
}
```

- `fact <name> { field: Type; … }`: the fact rules state. Fields are `name: Type;` with the types of the reference (§7); `T?`
  (or a default) makes a field optional. The name cannot be a core rule fact (`does`, `case`,
  `evidence`…).
- `evidence "<pattern>";`: a path pattern with the globs of `owns`, where `{field}` is replaced by
  the field's value in each use. A field the use leaves out matches anything.
- `says "…";`: what it is, shown on hover and completion.

## Using one

```
component checkout;

depends on testing;
uses testing/snapshot-testing;

rule refund-window {
  does "let the buyer ask for a refund within 48 hours of delivery";
  snapshot test: "RefundTests";
}
```

`uses` names the extension (`uses snapshot-testing;` when it is declared in the same component);
an extension of another component also needs `depends on` that component. Inside a rule, the fact
is its name followed by `field: value` pairs. Mistakes are diagnostics: a fact no used extension
declares (`P101`), an unknown, repeated or missing field (`P102`), a value of the wrong type
(`P086`), a bad `uses` (`P103`), a malformed extension (`P100`). See the
[reference](../docs/reference.md) for the details.

The files an extension finds are the rule's evidence. For a judged rule they are what its judge
reads, with no `evidence` line: a rule's own `evidence` that names a file its extension fact
already finds is `C009`. A test still proves each case of a rule only by citing it by name with a
`spec:` mark.

## Runners: extensions that run tests

A spec never lists its tests. A test is a file that cites a rule, a part of a rule or a machine
event with a `spec:` mark, and an extension with a `runner` runs it for `probata verify`. The example shop declares one in its
`testing` component (`examples/shop/specs/testing.probata`):

```
extension bazel-tests {
  says "Tests that Bazel runs: a test file's target is found with bazel query and run with bazel test.";
  runner bazel;
  runs "tests/**/*.rs";
  command "bazelisk";
  timeout 10min;
}
```

and a component that wants its tests run declares `uses testing/bazel-tests;`. A runner of UI
flows run by mav looks like this:

```
extension mav-flows {
  says "UI flows that mav runs on a simulator.";
  runner mav;
  runs "flows/**/*.yaml";
  param udid "scripts/booted-simulator.sh";
  timeout 30min;
}
```

- `runner bazel;` or `runner mav;`, once. `bazel` asks `bazel query <file>` for the file's label,
  then `bazel query 'tests(rdeps(<package>/..., <label>))'` for the test targets that depend on it,
  and runs each with `bazel test` (a cached result answers at once). `mav` runs `mav run <flow>`.
- `runs "<glob>";`, required: which files are this runner's tests. Production code and evidence
  that cite a rule are not tests, so they never run.
- `command "<program>" "<arg>"…;`: the program and its leading arguments, `bazelisk` or `mav` by
  default (`command "mise" "exec" "--" "bazelisk";` when a tool manager provides it).
- `param <name> "<program>" "<arg>"…;` (mav only): a flow parameter whose value is the output of a
  command, passed as `--param=<name>=<value>`.
- `timeout <duration>;`: `s`, `min` or `h`, an hour by default.

A mistake in a runner is `P104`. `probata verify` writes one pass per test file to the ledger, and
`probata validate` lists the files with no pass at their current fingerprint; see the
[guide](../docs/guide.md#verifying-rules).

Still to come (decision 15): extensions that add judges (`judged by <x>`) and read tool results
into the verifier contract.
