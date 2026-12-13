# Probata documentation

For version 0.2, see [implementation links and scopes](impact.md).

Start with the [principles and deletion inventory](principles.md) and
[boundary design](boundaries.md). See the [reconstruction map](contracts/rebuild.md) for Probata's own
specs, the [method protocol](method-protocol.md) for batched execution and
the [runtime contract](contracts/runtime.md) for evidence and joint review.

Probata is an open spec language and a spec engine: rules with their reason, typed vocabularies,
state machines, and links from code and tests. The reference tool, `probata`, parses, checks,
formats, measures coverage, runs the tests that cite a rule and keeps what verified each rule, and
hands views out as JSON; it never draws.

- [Guide](guide.md): a tutorial for writing your first specs, from a first component to rules,
  terms, kinds, dependencies between components, cases as named conditions and decision tables,
  examples, state machines, judgement, `spec:` marks, extensions, ownership and the deletion
  test, verifying rules and machine events (test runners, one round of validation, untested
  parts, adequate and judged judgements, incremental staleness), the ledger, the editor, and the
  everyday workflow.
- [Reference](reference.md): the complete reference: lexical rules, `[[references]]` in texts,
  every declaration and fact (including `depends on`, `extension` with its runners, and `uses`),
  types, literal units and inferred example types, namespaces, the formatter, every command with
  its flags and exit codes (`check`, `fmt`, `view`, `coverage`, `validate`, `verify`, `judge`,
  `status`, `merge-ledger`, `register-merge-driver`, `lsp`), `spec:` marks, coverage, the views
  JSON (`probata.views/0`), the ledger, its fingerprints and how branches join it, and every
  diagnostic code.
- [Extension protocol](extension-protocol.md): `probata.extension/1`, normative: how an
  executable offers rule types (`describe`), says whether a rule's evidence covers it (`check`) and
  runs it (`run`), and what Probata refuses.
- [Context](context.md): `probata.context/0`, normative: what `probata context` reports for some
  code (rules, how each is proven, states, decisions, contracts, what a change reopens) and how an
  agent tool, an editor panel or a CI comment uses it.
- [Validation skill](../skills/probata-validation/SKILL.md): how an agent who did not write the
  work validates it against its specs.

The example in `examples/shop/` passes `probata check` and is used throughout both documents;
`extensions/` holds generic extensions to copy into a project.
