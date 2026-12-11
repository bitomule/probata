# Probata documentation

Probata is an open spec language and a spec engine: rules with their reason, typed vocabularies,
state machines, and links from code and tests. The reference tool, `probata`, parses, checks,
formats, measures coverage, keeps verdicts and hands views out as JSON; it never draws.

- [Guide](guide.md): a tutorial for writing your first specs, from a first component to rules,
  terms, kinds and shapes, dependencies between components, decisions with cases, examples, state
  machines, judgement, `spec:` marks, extensions, ownership and the deletion test, recording
  results, the editor, and the everyday workflow.
- [Reference](reference.md): the complete reference: lexical rules, `[[references]]` in texts,
  every declaration and fact (including `depends on`, `extension` and `uses`), types and literal
  units, namespaces, the formatter, every command with its flags and exit codes (`check`, `fmt`,
  `view`, `coverage`, `record`, `status`, `lsp`), `spec:` marks, coverage, the views JSON
  (`probata.views/0`), the results ledger and every diagnostic code.

The example in `examples/shop/` passes `probata check` and is used throughout both documents;
`extensions/` holds generic extensions to copy into a project.
