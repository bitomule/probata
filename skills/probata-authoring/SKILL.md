---
name: probata-authoring
description: Write or edit Probata specs. Use when asked to add, change or retire a rule, scenario, machine, ADR or test mark, or when probata check or probata coverage reports errors. Run the loop check, coverage and validate --list, fix the usual diagnostics, and never weaken a rule to get a pass.
---

<!-- spec: language/tags-say-what-proves-a-rule -->

# Write and edit specs

Use this skill as the author. The spec defines the expected behaviour: the `.feature` files under `specs/`, with the project's `probata.toml` (runners, judges and `global` files), each component's `<name>.toml` and its `adr/` decisions. Writing uses only the constructs the reference describes (`docs/reference.md` §5 rules, §6 machines, §11 marks). Do not invent a construct; if the language lacks one you need, stop and ask the person who owns the language. Validating your own work is not validation: hand that to `skills/probata-validation/SKILL.md`.

## Before writing

Run `probata context <path>…` (or `--component <id>`, or `--changed`) on the code you will touch. It lists the components that own those paths, their rules with how each is proven and its state, the decisions they rest on and what a change reopens. Read the existing rules and ADRs first: edit a rule that already says it, and cite an ADR that already decides it, instead of adding a second one.

## The loop

Repeat until the three commands agree with what you meant.

1. **Write or edit** the `.feature`, TOML or ADR file. One scenario is one rule: its title is the rule and its slug is its reference. Give it a `When` and a `Then`. Tests prove it unless you say otherwise: with one extension installed it needs no tag, and with several one tag, on the rule or on the whole `Feature`, names the one that runs its tests (`@bazel`). Tag it `@agent`, `@person`, `@capture` or `@video` when only a reader can decide (alone or beside a test), and `@manual` for a reminder.
2. **`probata check`** parses and lints every spec file. Exit 0 means no errors, 1 at least one error, 2 no spec file found. Fix every error; read each warning, since a typo in a tag or a key is a warning (`W115`, `W116`) and would otherwise be silent. Use `--against <git-rev>` before a pull request: it reports an ADR that was removed or edited (`P125`).
3. **Write or update the test** and mark it with a comment line that has `spec:` after a comment opener, then the rule's reference and nothing else (reference §11). A method in brackets after it is an error (`C015`). A mark on a parent rule does not cite its children.
4. **`probata coverage`** shows which tests cite which rules and which code answers to no spec. A rule shown as `— no test cites it` needs a mark. Production code links itself with `// implements: component` or `component/rule` on its own comment line; it is never a test. A file has one owner: `implements:` of two components is an error of `check` (`C002`). In a Markdown document use `spec:`: it cites the rule from that section without owning it, and the judgments of the rule reopen when the section changes.
5. **`probata validate --list`** runs nothing and lists what is still not valid: `run` (the tests have not passed with the present content), `untested` (write the test or mark), `unrun` (no extension or runner can run the test), `judgment` and `manual`. `untested` and `unrun` are yours to fix; judgments are for the validator.

Commands take `[paths…] --root <dir>`; pass the same ones to each when the specs are not under `specs/`.

## Usual errors

| Code | What it means | Fix |
| --- | --- | --- |
| `P113` | A scenario has no `When`, or no `Then`. | Add the missing step. |
| `P119` | Several extensions or runners are available and the rule names none, or it names two. | Tag the rule or its feature with one of the names the message lists. |
| `G011` | `probata.toml` has a table Probata does not read, such as `[method.…]`, the form before 0.11. | For `[method.…]`, run `probata migrate`. Otherwise use `global`, `[runner.<name>]` or `[judge.<kind>]`. |
| `C015` | A mark has a method in brackets, the form before 0.11. | Run `probata migrate`, or delete the brackets. |
| `C002` | A file says `implements:` two components. | Keep the one that owns it, or split the file. A document cites with `spec:` instead. |
| `P070` | Two declarations share one id in a component (rules, terms, machines, boundaries and ADRs share one namespace). | Retitle one, or give it `@id:<id>`. |
| `P093` | A `[[reference]]` names nothing declared in the component. | Declare the term or fix the name. |
| `P096` | `Rests on` names no ADR, or repeats one. | Name an ADR of the component, or one it `depends` on. |
| `P091` | A reference to another component without depending on it. | Add the component to `depends`. |
| `P123` | A judged rule has no `Criteria`, or a rule that is not judged has some. | Give `Criteria:` lines exactly when the rule has a judgment tag. |
| `P125` | An ADR changed or was removed. | Never edit a decision: add a new ADR that `supersedes` it. |
| `W110` | A rule rests on a superseded ADR. | Rest on its successor, and check the rule still holds. |
| `W115` | A tag is a typo away from an extension, a runner or a judgment. | Fix the tag; it was not read. |
| `W116` | A description key is a typo away from `Rests on`, `Criteria` and the like. | Fix the key; it was read as prose. |
| `W119` | A component has more than 30 rules, or more than 40 files say `implements:` it. | Split it into the parts the message lists (below). |
| `P150` | A component has more than 100 files that say `implements:` it. | Split it by Bazel package or module (below). |
| `P151` | A file implements or tests more than 3 components. | Give the file one owner, or split the file. A runner's inputs and selectors belong in `probata.toml`, where they do not count; documents that cite with `spec:` do not count either. |
| `P152` | A rule is judged by an agent or a person and no file says `implements:` it, on it or on a parent rule. | Put `implements: <component/rule>` on the files the judge must read, so it reads those and not the whole component. |
| `W118` | A Markdown document of more than 500 lines binds whole. | Put each `implements:` mark under the heading of its section, or cite the rule with `spec:` instead. |
| `C003` | A `spec:` mark names no component, rule or event. | Fix the reference. After moving or retitling a rule, use `probata rename` so marks and ledger follow. |
| `C008` | A mark has a character no reference has (`checkout/shipping_price`). | Use letters, digits, `-` and `/`; the mark was not read. |
| `C011` | An `implements:` names no component or rule. | Name a declared component or `component/rule`. |

## Size rules: keep a component small

A component is the unit that crosses: two branches that both change its rules, its tests or a file that says `implements:` it or one of its rules need a complete run of their merge. A judgment reopens only by what it cites, and a rule with a test never does. An oversized component, or one that reads files shared with many others, makes unrelated branches cross. Eight rules keep it small.

1. **A component is a piece that changes on its own: at most 30 rules and 40 files that say `implements:` it** (`W119` warns past either; `P150` fails past 100 files). Aim for 10 to 30 rules, and split a larger one. *Why*: almost every pair of branches crosses in a catch-all component.
2. **A file is an input of at most 3 components** (`P151`). What every test rests on (the toolchain, `MODULE.bazel`, a `.bzl`) goes once in `global` in `probata.toml`; it does not count. Keep `global` short: two branches cross when one of them changes such a file, and it reopens every run apart. *Why*: each shared file makes the branches of every component that reads it cross.
3. **A component owns only what it is about**: its rules, the files that say `implements:` it or one of them and the files of its tests. Never everything the code uses. *Why*: Bazel already knows what a test depends on; the rule only needs to know what it is about.
4. **Choose a deterministic test over a judgment.** If a script can check a rule, write it as a test (a Bazel target, a command) and keep the judgment for what only a reader can decide. A judgment reads its own document and its table of exceptions, and `implements:` marks exactly those files (`P152`), with a `spec:` mark on each document or section it must follow. *Why*: a test gives the same answer every run and costs no reviewer; a judgment is slower, varies with the reader and reopens whenever a file it reads changes.
5. **No catch-all component.** Code with no rule is covered by the project's tests, one Bazel target at a time, never by a component named "the rest".
6. **A Bazel test target appears once**, even when several rules use it: list it once in `probata.toml` and let each rule cite it. *Why*: a file of tests shared by several components ties them together (`P151`).
7. **Do not write "all the tests" as a rule.** The complete run already runs every test of the project, cited or not, and one that fails makes it red. *Why*: the rule would say nothing the run does not.
8. **Split a component the lint rejects** with the steps below.

### Split a component the lint rejects

1. Read which limit it passes (`W119`, `P150`, `P151`) and `probata coverage --json` for the files that mark it.
2. Start from the parts `W119` lists: its spec files, joined by what changed together in git, each with the code that changed with it. Change them where two rules are not about the same thing, and place the files it says are still to place.
3. Move each group's `.feature` files to a new component folder, with its own `<name>.toml`, and its ADRs with the rules that rest on them (never edit an ADR: move it whole).
4. Move the `implements:` marks to the new component and update the `spec:` marks of the tests to the new references (`C003` lists any you missed).
5. Add `depends` only for what a rule cites (`W106` reports an unused one).
6. Run `probata check`, then `probata validate --list`, and hand both to a validator.

Worked example: a `reads` component that owned 60 files and whose judgment watched 213. Split by behaviour into one component with five features (`budget`, `events`, `no-card`, `rate-limit`, `status-line`); only the 33 files that say `implements: reads` mark it, each rule's test is named once as a Bazel target in `probata.toml`, and its ADRs sit beside the features.

## What an edit reopens

Any change, to code, a test or a rule, asks for one complete run of the tests, and a rule with a test stays valid once it is green: nothing about it expires. Changing a rule, an ADR it rests on or a background it inherits also reopens the judgments of that rule. When you change what a rule says and no file that cites it, `check --against` warns: read its tests and update them if they no longer prove it. Run `probata check --against <git-rev>` and `probata context --changed` to see what a change reopens before you hand it over. Retitle through `probata rename <component/rule> --title "…"`, not by hand, so what was judged stays judged.

## Never

- Weaken a rule, delete a scenario or loosen a `Then` to make a check pass. If the code and the rule disagree, the person who owns the behaviour decides which is wrong.
- Edit an ADR that exists; supersede it.
- Edit the ledger by hand or record a judgment of your own work.
- Tag a rule with a judgment or `@manual` just to silence `untested`.

## Hand over

Report the final `probata check`, `probata coverage` and `probata validate --list` output, the rules you added or changed and what they reopen. Ask for a validator who did not write the change.
