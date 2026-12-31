<!-- spec: distribution/every-relative-link-of-the-documentation-leads-to-a-file/relative-links-resolve -->

# Probata documentation

For version 0.2, see [implementation links and scopes](impact.md).

Start with the [principles and deletion inventory](principles.md) and
[boundary design](boundaries.md). See the [reconstruction map](contracts/rebuild.md) for Probata's own
specs, the [runner protocol](method-protocol.md) for batched execution and
the [runtime contract](contracts/runtime.md) for evidence and judgements.

Probata is an open spec format and a spec engine: rules written as Gherkin scenarios with their
reason, vocabularies, state machines, and links from code and tests. The specs are `.feature`,
TOML and Markdown files. The reference tool, `probata`, reads and checks them, measures coverage,
runs the tests that cite a rule and keeps what verified each rule, and hands views out as JSON; it
never draws.

- [Guide](guide.md): a tutorial for writing your first specs, from a first component to rules,
  terms, kinds, dependencies between components, cases as named conditions and decision tables,
  examples, state machines, judgement, `spec:` marks, extensions, ownership and the deletion
  test, verifying rules and machine events (test runners, one round of validation, untested
  parts, judgments and on-demand adequate reviews, what a change asks for), the ledger, the editor, and the
  everyday workflow.
- [Reference](reference.md): the complete reference: the Gherkin, TOML and Markdown files, `[[references]]`
  in texts, every declaration (including `depends`, runners and judgments), rules,
  tags and description keys, machines, namespaces, every command with
  its flags and exit codes (`check`, `view`, `coverage`, `validate`, `judge`,
  `status`, `rename`, `migrate`, `extensions`, `install`, `lsp`), `spec:` marks, coverage, the views
  JSON (`probata.views/0`), the ledger in `refs/probata/ledger`, its fingerprints and how clones
  join it, and every
  diagnostic code.
- [Context](context.md): `probata.context/0`, normative: what `probata context` reports for some
  code (rules, how each is proven, states, decisions, contracts, what a change reopens) and how an
  agent tool, an editor panel or a CI comment uses it.
- [Validation skill](../skills/probata-validation/SKILL.md): how an agent who did not write the
  work validates it against its specs.
- [Authoring skill](../skills/probata-authoring/SKILL.md): how an agent writes and edits specs.

The example in `examples/shop/` passes `probata check` and is used throughout both documents (its specs
are Gherkin, with TOML and Markdown companions);
`extensions/` holds generic extensions to copy into a project.
