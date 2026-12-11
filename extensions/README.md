# Extensions

Generic extensions a project can copy into its specs and adjust. Each one adds a typed fact to
rules and says where that fact's evidence lives; `probata check` validates every use like a core
fact, the LSP completes it, and `probata coverage` links the files it finds to the rule (and fails
with `C007` when a pattern finds nothing, so a renamed test never goes unnoticed).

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

- `fact <name> { field: Type; … }`: the fact rules state. Fields are typed like shape fields; `T?`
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

rule summary-shows-total {
  says "The checkout summary shows the total with shipping before paying.";
  snapshot test: "SummaryViewTests";
}
```

`uses` names the extension (`uses snapshot-testing;` when it is declared in the same component);
an extension of another component also needs `depends on` that component. Inside a rule, the fact
is its name followed by `field: value` pairs. Mistakes are diagnostics: a fact no used extension
declares (`P101`), an unknown, repeated or missing field (`P102`), a value of the wrong type
(`P086`), a bad `uses` (`P103`), a malformed extension (`P100`). See the
[reference](../docs/reference.md) for the details.

Still to come (decision 15): extensions that add judges (`judged by <x>`) and read tool results
into the verifier contract.
