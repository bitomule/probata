---
name: probata-validation
description: How to validate work against its Probata specs — list what is not valid with `probata validate`, send what no test cites back to its author, run the pending tests with `probata verify`, judge whether the tests of each rule and machine event really check it (adequate) and whether each judged rule holds on its evidence (judged), and record each judgement with `probata judge`. Use it when you are asked to validate a change against its specs, before a pull request whose specs changed, or when `probata validate` is not clean. Meant for an agent that did not write the work.
---

# Validating work against its specs

Validation is one round over one list. `probata validate` names every item that is not valid at
the current fingerprints; you take the whole list, resolve every item, and record what you found.
The specs are the source of truth: where the code, a comment or a plan disagrees with a rule, the
rule wins.

**Be independent.** Validation is worth something only when it is done by someone who did not
write the work. If you wrote the change you are validating, say so to the person and ask them to
have another agent or a person validate it. Probata does not check who judged; that honesty is
yours.

## What you never do

- Change code, tests or specs while validating. When something fails or is not adequate, report it;
  the author fixes it, and you validate again.
- Edit `.probata/ledger/` by hand. Only `probata verify` and `probata judge` write it.
- Judge without reading. Every judgement names what you read in `--reasoning`.

## 1. List the round

```sh
probata validate [specs] [--root <dir>]      # exit 0 clean, 1 pending, 2 unreadable
```

What a test proves is a **unit**: a rule (`component/rule`) or a machine event
(`component/Machine/event`). Each item has a kind, a state (`missing`, `stale`, `unmet`) and what
to read:

- `untested`: a unit no test cites (and no judge reads), or a case or typed example of a rule that
  no test cites by name (`component/rule/part`). This is the author's work, not yours: only a test
  that cites it can close it.
- `test`: a test file that cites a unit and has no pass at its current fingerprint.
- `adequate`: a rule or event whose tests pass but nobody has judged that they really check it. A
  rule with an `untested` part is not offered yet.
- `judged`: a rule judged by capture, video, agent or person, waiting for its judgement.

## Send the untested items back

List every `untested` item in your report as work for the author: the unit or part, and the spec
line. Do not write the tests yourself, and do not judge around them: `probata judge --kind
adequate` refuses a rule while a part is untested. A prose example (only `given "…"`/`expect "…"`)
is an illustration, not evidence: it needs no test, and it never makes a test adequate on its own.

## 2. Run the tests

```sh
probata verify [specs] [--root <dir>]
```

It runs every pending test through the runner of its extension (Bazel finds the test target and
reuses a cached result; mav runs the flow on a simulator) and writes a pass only for what passed.
Start it and wait for it to end; a real-app flow can take minutes. When something fails, read its
log under `.probata/runs/`, stop, and report: the work goes back to its author.

## 3. Judge each adequate item

For each rule or event listed `adequate`: read it (a rule's `does`, `says`, cases, examples and
`because`; an event's transitions and guards in its machine) and every test file listed with it.
Ask: if the code broke this rule or event, would one of these tests fail?

- **met** when the tests check what the rule says, including each case, each typed example and
  each exact text; for an event, each of its transitions (every source state, and the guard).
- **unmet** when a case, a limit or an exact text is not checked, or a test passes whatever the
  code does.

Always name the nearest wrong behaviour the tests would still accept:

```sh
probata judge <component/rule | component/Machine/event> met|unmet --kind adequate \
  --reasoning "what you read and why it holds or not" \
  --nearest-wrong "the closest broken behaviour these tests would still let through"
```

## 4. Judge each judged item

Look at its evidence (the files listed: captures, videos, documents, including the files its
extension facts find), read its `criteria`, and decide whether every criterion holds in each of
them. A rule judged `across` languages, themes or another kind has one capture per combination;
open every one:

```sh
probata judge <component/rule> met|unmet --kind judged --reasoning "what you looked at and why"
```

A capture judgement needs an image among the evidence and a video judgement a video, and a rule
judged `across` needs a file for every combination of values; Probata refuses otherwise. Do not judge evidence you did not open.

## 5. Close the round

Run `probata validate` again. When only `untested` items are left, your part is done: report them
to the author. Clean means every item holds: commit `.probata/ledger/` with the
work (it holds fingerprints only; your reasoning stays in `.probata/runs/judgements.jsonl`). If
anything is `unmet`, `untested` or a test failed, report each one with its reasoning; do not commit a
partial validation as if it were complete.
