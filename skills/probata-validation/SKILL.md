---
name: probata-validation
description: How to validate work against its Probata specs — list what is not valid with `probata validate`, run the pending tests with `probata verify`, judge whether each rule's tests really check it (adequate) and whether each judged rule holds on its evidence (judged), and record each judgement with `probata judge`. Use it when you are asked to validate a change against its specs, before a pull request whose specs changed, or when `probata validate` is not clean. Meant for an agent that did not write the work.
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

Each item has a kind, a state (`missing`, `stale`, `unmet`) and what to read:

- `test`: a test file that cites a rule and has no pass at its current fingerprint.
- `adequate`: a rule whose tests pass but nobody has judged that they really check it.
- `judged`: a rule judged by capture, video, agent or person, waiting for its judgement.

## 2. Run the tests

```sh
probata verify [specs] [--root <dir>]
```

It runs every pending test through the runner of its extension (Bazel finds the test target and
reuses a cached result; mav runs the flow on a simulator) and writes a pass only for what passed.
Start it and wait for it to end; a real-app flow can take minutes. When something fails, read its
log under `.probata/runs/`, stop, and report: the work goes back to its author.

## 3. Judge each adequate item

For each rule listed `adequate`: read the rule (`does`, `says`, its cases, examples and
`because`) and every test file listed with it. Ask: if the code broke this rule, would one of
these tests fail?

- **met** when the tests check what the rule says, including each case and each exact text.
- **unmet** when a case, a limit or an exact text is not checked, or a test passes whatever the
  code does.

Always name the nearest wrong behaviour the tests would still accept:

```sh
probata judge <component/rule> met|unmet --kind adequate \
  --reasoning "what you read and why it holds or not" \
  --nearest-wrong "the closest broken behaviour these tests would still let through"
```

## 4. Judge each judged item

Look at its evidence (the files listed: captures, videos, documents), read its `criteria`, and
decide whether every criterion holds:

```sh
probata judge <component/rule> met|unmet --kind judged --reasoning "what you looked at and why"
```

A capture judgement needs an image among the evidence and a video judgement a video; Probata
refuses otherwise. Do not judge evidence you did not open.

## 5. Close the round

Run `probata validate` again. Clean means every item holds: commit `.probata/ledger/` with the
work (it holds fingerprints only; your reasoning stays in `.probata/runs/judgements.jsonl`). If
anything is `unmet` or a test failed, report each one with its reasoning; do not commit a
partial validation as if it were complete.
