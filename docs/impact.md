# Incremental verification in 0.2

In your project, write the following in `specs/orders.feature`.

```gherkin
Feature: Orders

  Rule: Buyers can change an order

    Scenario: Cancel before dispatch
      When a buyer cancels a paid order before dispatch
      Then cancel the order and refund the payment
```

Beside it, `specs/orders.toml` lists what the component leaves out.

```toml
# specs/orders.toml
exempt = ["config/orders.json"]
```

A path is relative to the project root. Remove the example `exempt` if your
project has no such file. A project can start with no `probata.toml` and
install an extension that runs its tests later; `probata.toml` holds its settings if it needs any.

Put an implementation mark on its own comment line in the production file.
For example, a payment service used by two rules can name both, separated
by spaces. Every reference must exist in the loaded project.

```python
# implements: orders/cancel-before-dispatch
```

A component name applies to all of its rules. A parent applies to itself and
its descendants. Repeated links are combined. This is a whole-file association,
even if the comment is near a function: no language is parsed. Use the same comment style as test
marks. The scanner recognises comment prefixes, without parsing the host
language. A file belongs to the component its marks name; two components in one file is error `C002`, in `check` too. Exempt files are ignored. Binary files, specs, files over 4 MiB and
ignored files do not supply comment links. List files that cannot carry a comment
(JSON, lock files, licences) with `exempt`. A bare production link supplies no evidence.

Put a test mark by the test. In Python the mark is
`# spec: orders/cancel-before-dispatch`. Run the following from the project root.

```sh
probata check
probata coverage --json
probata graph
probata validate --list
probata validate
```

Validation lists missing links, tests that nothing can run and outstanding checks.
Run `validate` without `--list` only in a trusted checkout. It executes project tools. Passing tests
make a rule pass; whether they really check it is an adequate review a validator makes on demand,
which records nothing. A parent has a separate composition review of its direct children. Reviewers should read the validation skill.

## Marks by section in Markdown

In a Markdown file, a mark under a heading binds only that section: the text from the heading to the
next heading of the same level or a higher one, with its subsections.

```markdown
## Closing

<!-- spec: orders/cancel-before-dispatch -->
```

The section is named by the titles of its headings, as `docs/design.md#States > Closing`, in
`context`, `coverage` and the reasons a check reopens. A `spec:` mark cites the rule: the section is no test, the rule does not own the document, and only the
judgments of that rule reopen when the section changes. An `implements:` mark makes the document part of the component, so it reopens its tests
too. Only `#` headings count, and a line inside a
fenced code block is never a heading. A mark before the first heading binds the whole file. Editing
another section of the document reopens nothing. A document of more than 500 lines whose `implements:` marks all
bind it whole is warned (`W118`).

## What changes a result

- A changed implementation input invalidates the affected execution results.
  The parent design
  review depends on the children's contracts. Descendant failures still affect
  the overall parent status.
- A direct runner includes test sources, files that `implements:` the rule, its parent or its component, the runner and its configured inputs, and the boundary and contract of the components it `depends on`. A package also
  adds its own files and the files its selectors match. A file that nothing
  claims is no input: a check without `implements:` marks rests only on its
  tests, its runner and what its patterns match.
- Marks and explicit runner inputs remain additive. An annotation cannot
  narrow a directory already declared as a common input.
- The author must include indirect or runtime dependencies. A file with an
  incorrect but valid association may give incomplete selection. Inspect
  `probata coverage` for files without a spec. Compare with full runs before
  relying on incremental checks. Bazel target resolution does not infer a
  complete production dependency graph in this release.

## Client data

`coverage --json` exposes direct `implements` links separately from citations.
`graph` exposes effective `implementation_files` and `parent` on rules. The file's `implemented_by`
in `context --json` lists its `implements:` marks. Local review
notes in graph output can contain private text. Inspect an export before sharing.
