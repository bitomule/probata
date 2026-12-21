---
name: probata-authoring
description: Write or edit Probata specs. Use when asked to add, change or retire a rule, scenario, machine, ADR or test mark, or when probata check or probata coverage reports errors. Run the loop check, coverage and validate --list, fix the usual diagnostics, and never weaken a rule to get a pass.
---

# Write and edit specs

Use this skill as the author. The spec defines the expected behaviour: the `.feature` files under `specs/`, with the project's `probata.toml` (methods and runners), each component's `<name>.toml` and its `adr/` decisions. Writing uses only the constructs the reference describes (`docs/reference.md` §5 rules, §6 machines, §11 marks). Do not invent a construct; if the language lacks one you need, stop and ask the person who owns the language. Validating your own work is not validation: hand that to `skills/probata-validation/SKILL.md`.

## Before writing

Run `probata context <path>…` (or `--component <id>`, or `--changed`) on the code you will touch. It lists the components that own those paths, their rules with how each is proven and its state, the decisions they rest on and what a change reopens. Read the existing rules and ADRs first: edit a rule that already says it, and cite an ADR that already decides it, instead of adding a second one.

## The loop

Repeat until the three commands agree with what you meant.

1. **Write or edit** the `.feature`, TOML or ADR file. One scenario is one rule: its title is the rule and its slug is its reference. Give it a `When`, a `Then` and a method tag that names a declared method (`@unit`). `probata fmt` puts the file in the canonical layout; `probata fmt --check` only lists what would change.
2. **`probata check`** parses and lints every spec file. Exit 0 means no errors, 1 at least one error, 2 no spec file found. Fix every error; read each warning, since a typo in a tag or a key is a warning (`W115`, `W116`) and would otherwise be silent. Use `--against <git-rev>` before a pull request: it reports an ADR that was removed or edited (`P125`).
3. **Write or update the test** and mark it with a comment line that has `spec:` after a comment opener, then the rule's reference and the method in brackets (reference §11). A bare reference supplies no method and satisfies none. A mark on a parent rule does not cite its children.
4. **`probata coverage`** shows which tests cite which rules and which code answers to no spec. A rule shown as `— no artifact cites it` needs a mark. Production code links itself with `// implements: component` or `component/rule` on its own comment line; it is never a test.
5. **`probata validate --list`** runs nothing and lists what is still not valid: `untested` (write the test or mark), `unrun` (a test cites a method with no runner), `judgment`, `composition` and `manual`. `untested` and `unrun` are yours to fix; judgments are for the validator.

Commands take `[paths…] --root <dir>`; pass the same ones to each when the specs are not under `specs/`.

## Usual errors

| Code | What it means | Fix |
| --- | --- | --- |
| `P113` | A scenario has no `When`, no `Then` or no method tag. | Add the missing step or tag a declared method. |
| `P070` | Two declarations share one id in a component (rules, terms, machines, boundaries and ADRs share one namespace). | Retitle one, or give it `@id:<id>`. |
| `P093` | A `[[reference]]` names nothing declared in the component. | Declare the term or fix the name. |
| `P096` | `Rests on` names no ADR, or repeats one. | Name an ADR of the component, or one it `depends` on. |
| `P091` | A reference to another component without depending on it. | Add the component to `depends`. |
| `P123` | A judged rule has no `Criteria`, or a rule that is not judged has some. | Give `Criteria:` lines exactly when `verify` lists a judgment method. |
| `P125` | An ADR changed or was removed. | Never edit a decision: add a new ADR that `supersedes` it. |
| `W110` | A rule rests on a superseded ADR. | Rest on its successor, and check the rule still holds. |
| `W115` | A tag is a typo away from a declared method. | Fix the tag; it was not read as a method. |
| `W116` | A description key is a typo away from `Rests on`, `Criteria` and the like. | Fix the key; it was read as prose. |
| `P150` | A component has more than 100 files that say `implements:` it. | Split it by Bazel package or module (below). |
| `P151` | A file implements or tests more than 3 components. | Give the file one owner, or split the file. A method's runner, inputs, selectors and package belong in `probata.toml`, where they do not count. |
| `P152` | A rule is judged by an agent or a person and no file says `implements:` it, on it or on a parent rule. | Put `implements: <component/rule>` on the files the judge must read, so it reads those and not the whole component. |
| `W118` | A Markdown document of more than 500 lines binds whole. | Put each `implements:` mark under the heading of the section it implements. |
| `C003` | A `spec:` mark names no component, rule or event. | Fix the reference. After moving or retitling a rule, use `probata rename` so marks and ledger follow. |
| `C008` | A mark has a character no reference has (`checkout/shipping_price`). | Use letters, digits, `-` and `/`; the mark was not read. |
| `C011` | An `implements:` names no component or rule. | Name a declared component or `component/rule`. |

## Size rules: keep a component small

A component is the unit that reopens: any change to a file it rests on reopens its rules, tests and judgments, so a pull request that touches it competes with every other one that does. The numbers come from a real project, Alondra, over one week (74 merged pull requests, 11 to 18 December 2026): in 291 pairs of pull requests with no code in common, both reopened the same result, because they shared a component. Eight rules follow, each with what it measured.

1. **A component is a piece that changes on its own: at most 100 files that say `implements:` it** (`P150`). Split a larger one by Bazel package or module. *Why*: one catch-all component owned 70 % of the repository (5,749 files) and was in 287 of the 291 clashes.
2. **A file is an input of at most 3 components** (`P151`). What is truly global (tool versions, the lock file) is declared once in `probata.toml` as part of a method (runner, `inputs`, `selectors`, package) and does not count. *Why*: monorepo build tools keep global inputs few for the same reason: each one invalidates everything.
3. **A rule checked with Bazel fingerprints only what it owns**: the files that say `implements:` it, the files of its test and the command. Never everything the code uses. *Why*: fingerprinting everything the code uses left 231 of the 291 clashes; only what it owns, 85 per Bazel package and 34 per module.
4. **What a script can check is a test, not a judgment.** A judgment reads its own document and its table of exceptions, and `implements:` marks exactly those files (`P152`). *Why*: one inventory component owned 4 files and its judgment watched 1,035 (192 clashes); another owned 5 and watched 752 (97 clashes). The script became a Bazel test; the judgment kept the document.
5. **No catch-all component.** Code with no rule is covered by the project's tests, one Bazel target at a time, never by a component named "the rest".
6. **A Bazel test target appears once**, even when several rules use it: list it once in `probata.toml` and let each rule cite it. *Why*: the same suite was repeated in up to 14 components, so one change could reopen it 14 times.
7. **Do not write "all the tests" as a rule.** The Bazel extension records one result per test target with the fingerprint Bazel computes for it and its dependencies; after a rebase only the targets whose code changed run again. *Why*: a single "all tests" result expired on every rebase of the 74 pull requests; 68 of them rewrote it.
8. **Split a component the lint rejects** with the steps below.

### Split a component the lint rejects

1. Read which limit it passes (`P150`, `P151`) and `probata coverage --json` for the files that mark it.
2. Group its rules by Bazel package (or module when a package is large): one group per thing that changes together.
3. Move each group's `.feature` files to a new component folder, with its own `<name>.toml`, and its ADRs with the rules that rest on them (never edit an ADR: move it whole).
4. Move the `implements:` marks to the new component and update the `spec:` marks of the tests to the new references (`C003` lists any you missed).
5. Add `depends` only for what a rule cites (`W106` reports an unused one).
6. Run `probata check`, then `probata validate --list`, and hand both to a validator.

Worked example, `github-reads` in Alondra. Before: one boundary that owned 60 files and whose fingerprint watched 213, with 5 test suites (one Bazel target each). After: one component with five features, each a behaviour of its own (`budget`, `events`, `no-card`, `rate-limit`, `status-line`), 33 files that say `implements: github-reads` (well under 100), each rule's test named once as a Bazel target in `probata.toml`, and its two ADRs beside the features.

## What an edit reopens

A rule's fingerprint covers its meaning, so changing a rule, an ADR it rests on or a background it inherits reopens its tests and judgments. Run `probata check --against <git-rev>` and `probata context --changed` to see what a change reopens before you hand it over. Retitle through `probata rename <component/rule> --title "…"`, not by hand, so what passed stays passed.

## Never

- Weaken a rule, delete a scenario or loosen a `Then` to make a check pass. If the code and the rule disagree, the person who owns the behaviour decides which is wrong.
- Edit an ADR that exists; supersede it.
- Edit the ledger by hand or record a judgment of your own work.
- Tag a rule with a method no test supplies just to silence `untested`.

## Hand over

Report the final `probata check`, `probata coverage` and `probata validate --list` output, the rules you added or changed and what they reopen. Ask for a validator who did not write the change.

<!-- implements: clients -->
