---
name: probata-validation
description: Validate a change against Probata specs as an independent reviewer. Use when asked to assess coverage or evidence, before a pull request involving specs, or when probata validate reports pending items. Run pending checks, record judgements, review on demand whether tests prove a rule, and report manual reminders.
---

<!-- spec: clients/a-second-agent-can-challenge-the-evidence-before-accepting-a-rule/validation-skill-interface -->

# Validate work against its specs

Use this skill as an independent reviewer. If you wrote the change, disclose it and hand the review to someone else. Probata does not enforce reviewer identity. The spec defines the expected behaviour: the `.feature` files under `specs/`, with the project's `probata.toml` (runners, judges and `global` files), each component's `<name>.toml` (dependencies, machines, terms) and its `adr/` decisions. Never edit code, tests or specs during validation. Never edit the ledger by hand. Read the actual assertions and open the evidence before judging.

## Read the work list

Run `probata validate` at the project root. Add `--json` for structured items. The default scope is `specs/` when present, otherwise the project itself. For another scope, pass the same explicit spec paths and `--root <dir>` to each command. Validation first runs the pending checks a runner can do, then lists what is left; `probata validate --list` runs nothing. Exit 0 means no automated work or judgements pending, 1 means pending, and 2 means validation could not read or check the project. In the last case, report the error and stop.

Read each item's subject, its `method` (the extension or runner of a test, or the judgment), state and `read` list. A missing result has no current evidence, a stale one needs another run or review, and an unmet judgement requires investigation.

| Kind | Action |
| --- | --- |
| `untested` | Return the missing citation to the author with its spec location. The rule needs a `spec:` mark in a test file that counts; a citation in a Markdown document is no test. |
| `unrun` | A test cites the rule but no installed extension or runner can run it. Report the test location to the author. |
| `test` | Run pending work as described below. |
| `judgment` | A check that a person or an agent makes instead of a test. Judge it as described below once its `read` list names no missing file. |
| `composition` | Read the parent and all direct child contracts. Identify any missing promise. A green child test alone cannot establish composition. |
| `manual` | Relay the reminder and its acceptance condition to the person. No verdict or ledger entry is required. Report it even when validation is clean. |

## Size-limit errors

`probata check` fails with `P150`, `P151` or `P152` when a component is too large to validate on its own; `W118` and `W119` are warnings and do not fail it. Validation never fixes them (you change no spec, code or test): report each to the author with the fix. Do not record a verdict for a rule a size error blocks.

| Code | What it means | Fix to report |
| --- | --- | --- |
| `W119` | A component has more than 30 rules, or more than 40 files that say `implements:` it. | Split it into the parts the message lists: its spec files, joined by what changed together in git. |
| `P150` | A component has more than 100 files that say `implements:` it or one of its rules. | Split it by Bazel package or module: group its rules, move each group to a component of its own with its `implements:` marks and its ADRs. See "Split a component the lint rejects" in `skills/probata-authoring/SKILL.md`. |
| `P151` | A file implements or tests more than 3 components. | Give the file one owner or split it. A runner, `inputs`, `selectors` or package declared in `probata.toml` does not count. Declare a tool in the `inputs` of its runner, and only what every test rests on, such as the toolchain, in `global`. |
| `P152` | A rule is judged by an agent or a person and no file says `implements:` it, on it or on a parent. Without it the judge would read the whole component. | Mark the files the judge must read with `implements: <component/rule>`. A judgment with no concrete evidence is an error, not a pass. |
| `W118` | A Markdown document over 500 lines binds whole, because its marks sit before the first heading. | Move each `implements:` mark under the heading of its section, or cite the rule with `spec:`, so an edit reopens only what rests on that section. |

What the lint cannot see, you can: a judgment whose `read` list is much larger than its rule (hundreds of files for one sentence) will clash with every other pull request. Report it, with the count, even when the lint is silent. And when the rule is checked by a script, say it should be a test.

A component checked with Bazel (`bazel/test`) is fingerprinted by its rules, the files that mark it or one of them, the files of its tests and the command. A change to any of them lists all its tests again, and the extension records the result per test target. After a rebase, run `probata validate` once: only the targets whose code changed run again. A result that expired without a change to those files is a finding: report the file that reopened it.

## Run pending tests

`probata validate` runs the pending checks itself; when some are left, run it once more for the selected scope and wait for completion. Runners may batch checks. Use `probata validate --all` for an intentional rerun. Read the results and any logs under `.probata/runs/`. Run `probata validate` again. Report failing tests, unreadable evidence and runner errors to the author. Never approve a rule on the strength of a failed or missing check.

## Record judgments

A `judgment` item names its kind (`agent`, `person`, `capture` or `video`) and the judge it asks for, `agent` or `person`; never record a person's judgment yourself. Read every line of its `read` list: the rule, each criterion, each evidence file and asset for a capture or video judge, or the code it reads for an agent or person judge, and each document or section that cites the rule (`document <file#section>`). While that list names a file that is missing or a pattern that matches nothing, report it to the author: recording is refused until it is back. Use `met` only when every criterion holds in what you read.

```sh
probata judge <component/rule> <met|unmet> --method <kind> --by <agent|person> \
  --reasoning "what I read and why each criterion holds or fails"
```

### Judge a convention

A convention (a rule with `Applies to: <adr>`) holds for every rule that rests on that ADR. Its judgment gives one `judgment` item per such rule, with `on`, the rule it is on. Its `read` list is what you judge: the convention, each criterion, the rule, each test that cites the rule (`[<kind>] test <file>:<line>`, read from that mark on) and its code (`[<kind>] code <file>`). Judge whether those tests and that code follow the convention, one rule at a time, and record one verdict for each with `--on`. A rule whose `read` list says it has no test and no code cannot be judged: report it to the author. A convention no rule rests on has nothing to judge: report it too.

```sh
probata judge <convention> <met|unmet> --method <kind> --by <agent|person> --on <component/rule> \
  --reasoning "which tests and code I read and how each follows the convention or breaks it"
```

A verdict on one rule says nothing about the others: an `unmet` one fails the convention on that rule only, and a change to that rule's tests or code reopens its judgment alone.

## Review composition

Inspect `probata graph` and the implementation links in `probata coverage --json`.
Check whether build configuration, runtime dependencies and files several rules
rely on are claimed by an `implements:` mark or a runner pattern: a file nothing
claims changes no check. Return missing associations to the author. A production link
never counts as a test. Review each parent against its direct children.

```sh
probata judge <reference> <met|unmet> --kind composition --reasoning "<which child covers each promise>" --nearest-wrong "<plausible omission>"
```

## Review adequacy on demand

Adequacy, whether a rule's passing tests really check it, is never a validation item and is never recorded: validation does not wait for it. Review it when you are asked to check a specific rule or machine event. `probata context --component <id> --json` lists each rule's tests under `proof.evidence`. Read its full spec and every listed test, including the runner selection and the cited lines. Wait until every test of the rule passes: the review is refused before. Assess the evidence together: whether all its tests, unit and end-to-end alike, demonstrate the rule. They may complement each other. Give one verdict per rule, even if one test target covers many rules.

Check the trigger and outcome against assertions, boundaries and plausible counterexamples. A free-shipping test with a basket of €60 alone would accept free shipping for every basket. For a machine event inspect every source state, guard and destination.

Use `met` if the evidence supports the entire obligation and `unmet` if a relevant error would pass undetected. Explain what you inspected and the nearest wrong behaviour still accepted, including any limit outside the rule's scope. Replace the placeholders below with the actual reference, verdict and findings. The command prints the verdict, the fingerprint it holds at and what was read, exits 1 when it is unmet, and writes nothing: put its output in your report.

```sh
probata judge <component/rule|component/Machine/event> <met|unmet> --kind adequate \
  --reasoning "what I read and why" \
  --nearest-wrong "closest wrong behaviour still accepted"
```

## Close the round

Run `probata validate` again. Report unresolved items by reference with findings and next steps for the author. List manual reminders separately. A clean result says nothing about whether someone has performed them. The ledger needs no commit: in a git project Probata keeps it in `refs/probata/ledger` and shares it as it writes. Keep local reasoning in `.probata/runs/judgements.jsonl` out of version control.
