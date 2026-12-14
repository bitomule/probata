---
name: probata-validation
description: Validate a change against Probata specs as an independent reviewer. Use when asked to assess coverage or evidence, before a pull request involving specs, or when probata validate reports pending items. Run pending checks, inspect what they prove together, record judgements and report manual reminders.
---

# Validate work against its specs

Use this skill as an independent reviewer. If you wrote the change, disclose it and hand the review to someone else. Probata does not enforce reviewer identity. The spec defines the expected behaviour. Never edit code, tests or specs during validation. Never edit the ledger by hand. Read the actual assertions and open the evidence before judging.

## Read the work list

Run `probata validate` at the project root. Add `--json` for structured items. The default scope is `specs/` when present, otherwise the project itself. For another scope, pass the same explicit spec paths and `--root <dir>` to each command. Validation runs no tests. It can ask typed extensions to inspect evidence. Exit 0 means no automated work or judgements pending, 1 means pending, and 2 means validation could not read or check the project. In the last case, report the error and stop.

Read each item's subject, optional method, state and `read` list. A missing result has no current evidence, a stale one needs another run or review, and an unmet judgement requires investigation.

| Kind | Action |
| --- | --- |
| `untested` | Return the missing citation to the author with its spec location and method if present. For method rules each automated method needs its own mark in a Git-tracked file. For older rules check named cases and typed examples too. Prose examples only illustrate the rule. |
| `unrun` | A test cites the method but the project has no runner for it. Report the method and test location to the author. |
| `check` | A typed extension found an evidence gap. Report the property and finding to the author. A judgement cannot close the gap. |
| `test` | Run pending work as described below. |
| `composition` | Read the parent and all direct child contracts. Identify any missing promise. A green child test alone cannot establish composition. |
| `adequate` | Review whether the linked evidence proves the rule or machine event. |
| `judged` | Decide whether the observed evidence meets every stated criterion. |
| `manual` | Relay the reminder and its acceptance condition to the person. No verdict or ledger entry is required. Report it even when validation is clean. |

## Run pending tests

Run `probata verify` once for the selected scope and wait for completion. Runners may batch checks. Use `--all` for an intentional rerun. Read the results and any logs under `.probata/runs/`. Method rules can cause exit 1 even when all tests passed because an adequacy review is still pending. Conversely, success with older runners can leave judgements outstanding. Run `probata validate` again. Report failing tests, unreadable evidence and runner errors to the author. Never approve a rule on the strength of a failed or missing check.

## Review composition

Inspect `probata graph` and the implementation links in `probata coverage --json`.
Check whether shared inputs, build configuration and runtime dependencies are
represented. Return missing associations to the author. A production link
never counts as a test. Review each parent against its direct children.

```sh
probata judge <reference> <met|unmet> --kind composition --reasoning "<which child covers each promise>" --nearest-wrong "<plausible omission>"
```

## Review adequacy

For each `adequate` item, read its full spec and every listed test, including the runner selection and the cited lines. For a rule with `verify: [unit, e2e]` wait until both methods pass. Assess the evidence together. The methods may complement each other. Record one judgement per rule, even if a suite covers many rules.

When the rule is seen in `snapshot` or `app` (`places` in `probata validate --json`), the tests of the methods that see that place must look there: a snapshot test must draw the screen and assert what the rule says it shows, a flow must drive the running app to it. A test of the model behind the screen does not prove it, even when its method claims the place. Use `unmet` and name the test that does not look where the rule is seen. A rule judged by capture or video and seen in `snapshot` or `app` is `met` only when its images or video show the screen itself doing what the rule says.

Check the trigger and outcome against assertions, boundaries and plausible counterexamples. A free-shipping test with a basket of €60 alone would accept free shipping for every basket. For older rules include cases, typed examples and exact text. For a machine event inspect every source state, guard and destination. For a typed extension inspect the properties listed for review and the input files it read.

Use `met` if the evidence supports the entire obligation and `unmet` if a relevant error would pass undetected. Explain what you inspected and the nearest wrong behaviour still accepted, including any limit outside the rule's scope. Replace the placeholders below with the actual reference, verdict and findings.

```sh
probata judge <component/rule|component/Machine/event> <met|unmet> --kind adequate \
  --reasoning "what I read and why" \
  --nearest-wrong "closest wrong behaviour still accepted"
```

## Inspect judged evidence

For a `judged` item read the criteria and open every listed file, including evidence discovered by extension facts. Inspect an image for a capture, a video for a video judgement, and every combination for `across` axes such as theme and language. If evidence is missing or inaccessible, report the gap. Record `unmet` if a criterion fails and `met` only if all hold everywhere.

```sh
probata judge <component/rule> <met|unmet> --kind judged --reasoning "what I observed and why"
```

## Close the round

Run `probata validate` again. Report unresolved items by reference with findings and next steps for the author. List manual reminders separately. A clean result says nothing about whether someone has performed them. Keep the generated `.probata/ledger/` with the reviewed change according to the project's workflow. Keep local reasoning in `.probata/runs/judgements.jsonl` out of version control.
