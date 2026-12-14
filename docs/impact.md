# Incremental verification in 0.2

In a Git repository, write the following in `specs/orders.probata`.

```probata
component orders {
  scope "config/orders/"
}

method unit;

rule "Buyers can change an order" {
  rule "Cancel before dispatch" {
    when: "A buyer cancels a paid order before dispatch"
    then: "Cancel the order and refund the payment."
    verify: [unit]
  }
}
```

A path is relative to the project root. Remove the example scope if your
project has no such directory. A rule can declare additional `scope "path"`
entries before its properties. Descendants inherit all ancestor and component
scopes. Use scopes for resources or common inputs. Keep runner setup in another
file in the same specs directory if needed. A project can start with bare
methods and add a runner or installed capability later.

Put an implementation mark on its own comment line in the production file.
For example, a payment service used by two rules can name both, separated
by spaces. Every reference must exist in the loaded project.

```python
# implements: orders/cancel-before-dispatch
```

A component name applies to all of its rules. A parent applies to itself and
its descendants. Repeated links are combined. This is a whole-file association,
even if the comment is near a function. Use the same comment style as test
marks. The scanner recognises comment prefixes, without parsing the host
language. Exempt files are ignored. Binary files, specs, files over 4 MiB and
untracked files do not supply comment links. Declare a scope for those tracked
inputs that cannot carry a comment. A bare production link supplies no evidence.

Put a test mark by the test and add the files to Git. In Python the mark is
`# spec: orders/cancel-before-dispatch [unit]`. Use `git add -N` for new files
when you want to keep edits unstaged. Run the following from the project root.

```sh
probata check
probata coverage --json
probata graph
probata validate --list
probata validate
```

Validation lists missing links, methods without runners and outstanding checks.
Run `validate` without `--list` only in a trusted checkout. It executes project tools. Passing tests
still require a joint adequacy review. A parent has a separate composition
review of its direct children. Reviewers should read the validation skill.

## What changes a result

- A changed implementation input invalidates the affected execution results.
  A changed test can also invalidate its adequacy review. The parent design
  review depends on the children's contracts. Descendant failures still affect
  the overall parent status.
- A direct runner includes test sources, mapped files, inherited scopes,
  component ownership, runner and configured inputs. A package also keeps
  unclassified files and build selectors as shared inputs. Checks without
  explicit implementation links retain the package's broad fallback.
- `owns` and explicit runner inputs remain additive. An annotation cannot
  narrow a directory already declared as a common input.
- The author must include indirect or runtime dependencies. A file with an
  incorrect but valid association may give incomplete selection. Inspect
  `probata coverage` for files without a spec. Compare with full runs before
  relying on incremental checks. Bazel target resolution does not infer a
  complete production dependency graph in this release.

## Client data

`coverage --json` exposes direct `implements` links separately from citations.
`graph` exposes effective `implementation_files`, optional `scope`,
`scope_local`, `scope_files` and `parent` on rules. The file's `scoped_by`
in `context --json` includes implementation and scope matches. Local review
notes in graph output can contain private text. Inspect an export before sharing.

The index under the Git common directory, `probata/marks-3`, uses blob IDs,
a checksum and atomic replacement. Changed files are scanned from disk.
A missing or corrupt index is rebuilt. Unresolved merge entries block
verification. Keep run output local. A fresh checkout builds its own index.
