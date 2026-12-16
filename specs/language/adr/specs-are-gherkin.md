---
title: "Specs are written in Gherkin, TOML and Markdown, not in a language of Probata's own"
---

## Context

Probata began with a language of its own, `.probata`: a closed grammar in which every declaration,
property and value had a place. It made the model easy to check and gave an editor everything it
needed, and it cost a parser, a formatter, a grammar for each editor and a notation every author had
to learn. Gherkin is the notation teams already write behaviour in, and a pilot showed that what Probata
needs from a notation fits in it:

- a `Feature` is a component, or, with `@spec:<component>.<name>`, one rule of a component; a
  `Scenario` is a rule; a `Rule` is a parent; `Given`, `When` and `Then` are the rule's steps; tags
  name the methods that verify it;
- what Gherkin has no syntax for (`rests on`, `criteria`, `crosses`, `assets`, `evidence`, a parent's own
  contract) is a `Key: value` line of a description;
- what is not a rule (methods and runners, dependencies, exemptions, terms, boundaries, state machines)
  is TOML, and a decision is a Markdown file.

All the project's own specs, 16 components and 180 rules, were converted by a program and read back as
the same model and the same fingerprints, so every result the ledger held stayed valid.

## Decision

Specs are `.feature`, `probata.toml`, `<name>.toml` and `adr/<id>.md` files. The `.probata` language, its
parser, its formatter, its editor grammar and `probata fmt` are removed. Everything that checks, runs,
judges, records and draws works on the model, which does not change.

## Consequences

What the closed grammar guaranteed is now a heuristic or is gone: a misspelt key is prose and a misspelt
tag is another tag, so two warnings (`W115`, `W116`) catch the typo that is a few edits from a real name.
There is no formatter for features (a Cucumber tool does it) and no grammar-aware completion: the language
server reads the lines above the cursor instead. A rule has one context, one action and one outcome:
Gherkin's `Given`, `When`, `Then` in that order, so a scenario that acts twice is two rules. The order of a
rule's properties is fixed by the format, and part of its fingerprint.

## Confirmation

`probata check specs` reads this project's own specs and reports nothing; `examples/shop` is the same
component written in the format; the tests of the readers (`src/feature.rs`, `src/sidecar.rs`) and of
every command run on feature fixtures.
