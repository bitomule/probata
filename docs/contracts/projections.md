<!-- spec: projections/reviewers-can-explore-behavior-and-see-what-changed/connect-the-graph -->

# Rebuilding the read commands

An editor can start with one file, follow a rule into the graph, open its
source in a focused view and compare the edited rule with a commit. All
four queries read the same model. Coverage answers a separate inventory
question, including broken references that the other commands discard.

Start with [the executable examples](../../tools/projections_contract_test.sh)
and [the rules](../../specs/projections/projections.feature). The [language reference](../reference.md)
specifies the full JSON shapes in §§12, 13, 16 and 17. The [context protocol](../context.md)
defines field order within lists, scope and text output. The additions below
cover what runs the tests. JSON object key order is immaterial.

## Inputs and common conventions

Load specs from explicit arguments, otherwise from `specs/` if present or
the root itself. Keep root-relative paths for Git files. Preserve declaration
paths as loaded for `source.file`, which may start with `./`. A source location
has a **one-based line** for the declaration header. Consumers needing full
column ranges must consult the source. A child rule points to its own header, a
machine edge to its transition, and a test citation to its own comment line.

Resolve components and links before projecting. Reject invalid specs with
exit 1. On success return 0 and emit one JSON document for `graph`, `view`,
and the `--json` variants of `coverage` and `context`. Keep diagnostics on
stderr. The read commands never execute test suites or write ledger records.
An extension may supply a read-only evidence check. Graph, context and coverage read the folder, with or without a
repository. Only what compares revisions (`--against`, `--changed`) needs git.

## Coverage

1. List the files that count under the root (see the runtime contract). Count them all in `counted_files`.
   Inspect the bytes on disk. Omit spec files (`.feature` files and the TOML and Markdown files of a component),
   unreadable text, NUL-containing files and files over 4 MiB from the line
   inventory. Count a final unterminated line.
2. Apply each component's ownership patterns minus its exclusions. Preserve
   exemptions separately with their reason. Watching a file conveys no
   ownership. Follow §12 for conflicts and extension-discovered evidence.
3. Scan comment marks as specified in §11. A method in brackets after a
   reference is error C015. Store file, line and exact reference. In a Markdown file a
   `spec:` mark is a citation: list its document or section apart from the tests. Keep the two directions of this relation. A part
   contributes to its parent rule's citations, but marking a parent never
   increments a child's count. Group transitions by event.
4. Emit the valid subset alongside problems. Invalid reference characters
   yield warning C008. A well-formed unresolved reference yields C003.
   Any coverage error gives exit 1, warnings alone leave exit 0. See §15
   for the other codes. A file under the root that cannot be read gives exit 2.

## Scope and proof

`context --json` selects exactly one scope. Reject missing or combined
scopes with exit 2. A named component lists its whole contract; a named rule
(`--rule`) lists that rule alone, and an unknown one is exit 1. Every listed rule
carries the conventions that apply to it, and a component the conventions it owns
with the rules each is checked on. Paths expand
folders into the files that count and deduplicate them in sorted order. For
`--changed REV`, start at the merge base of HEAD and REV and compare to
the working tree. Include current-branch commits, staged and unstaged
changes. Files git does not list in that diff, untracked ones, are not included. Use the upstream or fall back to main
when no revision is supplied. Unknown revisions give exit 2.

For each selected file collect ownership, rule scopes, citations,
implementations and declared components. A file with none of these links is
uncovered. Include every rule of an owner or a component declared in a
selected spec. For other components include only touched rules. Attach the decisions those rules rely on
and the public rule names and titles of each dependency. Compute status
from the same evidence as `status --json`. A rule exposes its
judgments under `properties.verify` and what runs its tests in `type`.
Its `proof.evidence` lists linked files, so the presence of a path alone
cannot establish that every test has passed.

## Overview and detail

`graph` emits `probata.graph/0`. Use qualified references as stable join keys.
Emit one rule per reference and retain edges in both directions for decisions
and tests. Group transitions under `component/Machine/event`. Show the same
state and explanation as status. For titled rules expose the title and
properties, including the ordered judgments, and its citing `documents`.

`view` emits `probata.views/0`. Preserve the whole component index when
filtering `views` by `--ref`. Emit a rule followed by its decision table if
it has cases. Keep first-match row order and a separate fallback. Expand
a transition with multiple source states to one edge per source. Keep
initial and final flags on states. A selection with no matching view exits 1.

## Comparing revisions

`graph --against REV` and `view --against REV` compare the working specs to
the named revision itself. Read Git objects for the corresponding spec
paths without checking them out. Preserve HEAD, the index and local edits.
Reject unknown revisions with exit 2. If a baseline has spec errors, warn
and compare the recoverable model.

Join the union of qualified identities at each level defined in §17.
Insertions are new, deletions keep their old content with a removed mark,
and equal semantic values are unchanged even after source moves or comments.
For changed entries put only prior values of differing model fields in
`was`. The entire ordered `props` list is one such field. Prose is not a model
field: an earlier `description` goes in `was` without changing the mark. Compare parts
and decisions independently of their containing rule or component. Apply
the same marks to both outputs. Count domain objects once even when they
produce multiple views. Report affected runs, tests and judgments in
`against.reopens` separately from the semantic counts, and the rules whose meaning changed while no file
that cites them did in `against.untouched_tests` (`ref`, `files`), with a warning for each on stderr and the same exit code.

## Evidence of each test

A valid explicit link counts even when the file is
marked `implements:`. A file can serve several rules. Preserve the existing
`tests[].runner` and `state` fields for file-based extensions. For explicit
links, attach a `methods` array to the graph test file. Group by
rule and runner (`method`), sort by their names and collect the one-based lines for
that pair. The runner is its project-relative executable path or null.
States are `valid`, `waiting` (its run has not passed), `missing` or `unmet`. A missing
runner gives `missing`. These states describe execution alone. The rule's
own state also depends on its judgments and, for a parent, its children.

```json
{
  "file": "test.py",
  "runner": null,
  "state": null,
  "cites": ["shop/take-payment"],
  "methods": [
    {"rule": "shop/take-payment", "method": "bazel", "lines": [2, 3], "runner": "extensions/bazel/probata-bazel", "state": "valid"}
  ]
}
```

For context, intersect the selected paths with what each run apart and
judgment rests on, even when an input lies outside all
owners. Report each match as a `run` with the runner as subject, or a `judgment` with subject `component/rule[judgment]`,
and the matching files under `because`. The complete run is pending after any change and is never reported. Adequacy is reviewed on demand and
never recorded, so nothing about it reopens. A change to a rule's meaning in
`--against` lists its judgments under `judgements`, and no test.
Manual reminders introduce no automated run.

Changes to the settings of a runner that declares `inputs`, or to `global`, leave its run pending: `reopens.runs` names the runner and `reopens.tests` its test
files, even when no rule's wording changed. The settings of any other runner list nothing. Changes to a linked ADR reopen the judgments of the rules that rest on it.

When evidence exists, each entry in `tests[].methods[]` can include
`artifacts` with objects containing path, digest and available. Paths come
from an ignored local index keyed by execution fingerprint. A digest can have
a null path on another checkout. Available requires a readable regular file
inside the project whose bytes still match. Compute the digest once per path
per graph request. Never open a file from untrusted JSON without independent
validation in the client.
