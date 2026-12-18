---
name: probata-validation
description: Validate a change against Probata specs as an independent reviewer. Use when asked to assess coverage or evidence, before a pull request involving specs, or when probata validate reports pending items. Run pending checks, record judgements, review on demand whether tests prove a rule, and report manual reminders.
---

# Validate work against its specs

Use this skill as an independent reviewer. If you wrote the change, disclose it and hand the review to someone else. Probata does not enforce reviewer identity. The spec defines the expected behaviour: the `.feature` files under `specs/`, with the project's `probata.toml` (methods and runners), each component's `<name>.toml` (dependencies, machines, terms) and its `adr/` decisions. Never edit code, tests or specs during validation. Never edit the ledger by hand. Read the actual assertions and open the evidence before judging.

## Read the work list

Run `probata validate` at the project root. Add `--json` for structured items. The default scope is `specs/` when present, otherwise the project itself. For another scope, pass the same explicit spec paths and `--root <dir>` to each command. Validation first runs the pending checks a runner can do, then lists what is left; `probata validate --list` runs nothing. Exit 0 means no automated work or judgements pending, 1 means pending, and 2 means validation could not read or check the project. In the last case, report the error and stop.

Read each item's subject, optional method, state and `read` list. A missing result has no current evidence, a stale one needs another run or review, and an unmet judgement requires investigation.

| Kind | Action |
| --- | --- |
| `untested` | Return the missing citation to the author with its spec location and method if present. For method rules each automated method needs its own mark in a file that counts. |
| `unrun` | A test cites the method but the project has no runner for it. Report the method and test location to the author. |
| `test` | Run pending work as described below. |
| `judgment` | A check that a person or an agent makes instead of a test. Judge it as described below once its `read` list names no missing file. |
| `composition` | Read the parent and all direct child contracts. Identify any missing promise. A green child test alone cannot establish composition. |
| `manual` | Relay the reminder and its acceptance condition to the person. No verdict or ledger entry is required. Report it even when validation is clean. |

## Run pending tests

`probata validate` runs the pending checks itself; when some are left, run it once more for the selected scope and wait for completion. Runners may batch checks. Use `probata validate --all` for an intentional rerun. Read the results and any logs under `.probata/runs/`. Run `probata validate` again. Report failing tests, unreadable evidence and runner errors to the author. Never approve a rule on the strength of a failed or missing check.

## Record judgments

A `judgment` item names its method (for example `review`) and the judge it asks for, `agent` or `person`; never record a person's judgment yourself. Read every line of its `read` list: the rule, each criterion, each evidence file and asset for a capture or video judge, or the code it reads for an agent or person judge. While that list names a file that is missing or a pattern that matches nothing, report it to the author: recording is refused until it is back. Use `met` only when every criterion holds in what you read.

```sh
probata judge <component/rule> <met|unmet> --method <name> --by <agent|person> \
  --reasoning "what I read and why each criterion holds or fails"
```

### Judge a convention

A convention (a rule with `Applies to: <adr>`) holds for every rule that rests on that ADR. Its judgment method gives one `judgment` item per such rule, with `on`, the rule it is on. Its `read` list is what you judge: the convention, each criterion, the rule, each test that cites the rule (`[<method>] test <file>:<line>`, read from that mark on) and its code (`[<method>] code <file>`). Judge whether those tests and that code follow the convention, one rule at a time, and record one verdict for each with `--on`. A rule whose `read` list says it has no test and no code cannot be judged: report it to the author. A convention no rule rests on has nothing to judge: report it too.

```sh
probata judge <convention> <met|unmet> --method <name> --by <agent|person> --on <component/rule> \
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

Adequacy, whether a rule's passing tests really check it, is never a validation item and is never recorded: validation does not wait for it. Review it when you are asked to check a specific rule or machine event. `probata context --component <id>` lists each rule's tests under `proof.evidence`. Read its full spec and every listed test, including the runner selection and the cited lines. For a scenario tagged `@unit @e2e` wait until both methods pass: the review is refused before. Assess the evidence together: whether the combined evidence of the required methods demonstrates the rule, whatever the project named them. The methods may complement each other. Give one verdict per rule, even if one test target covers many rules.

Check the trigger and outcome against assertions, boundaries and plausible counterexamples. A free-shipping test with a basket of €60 alone would accept free shipping for every basket. For a machine event inspect every source state, guard and destination.

Use `met` if the evidence supports the entire obligation and `unmet` if a relevant error would pass undetected. Explain what you inspected and the nearest wrong behaviour still accepted, including any limit outside the rule's scope. Replace the placeholders below with the actual reference, verdict and findings. The command prints the verdict, the fingerprint it holds at and what was read, exits 1 when it is unmet, and writes nothing: put its output in your report.

```sh
probata judge <component/rule|component/Machine/event> <met|unmet> --kind adequate \
  --reasoning "what I read and why" \
  --nearest-wrong "closest wrong behaviour still accepted"
```

## Close the round

Run `probata validate` again. Report unresolved items by reference with findings and next steps for the author. List manual reminders separately. A clean result says nothing about whether someone has performed them. The ledger needs no commit: in a git project Probata keeps it in `refs/probata/ledger` and shares it as it writes. Keep local reasoning in `.probata/runs/judgements.jsonl` out of version control.

<!-- implements: clients -->
