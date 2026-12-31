---
title: "A green run of every test proves the rules of a commit, and no change expires them one by one"
---

## Context

Since 0.10.0 (25 December 2026) a change to a component's rules, code or tests reopened every test of that
component, and the ledger kept a line for each component. That made Probata keep, in each project, a second
and coarser account of what the build tool already knows: which tests a change reaches. In a project of
thousands of rules, 737 of 2,431 pairs of simultaneous pull requests with no code in common would have reopened
each other's rules (simulated with 151 pull requests of 21 to 26 December 2026).

## Decision

This replaces the decision of 25 December 2026, which was written only in the rule "A change reopens every test
of its component".

- `spec:` links a rule with the file of its test, and says nothing else.
- A rule with a test is valid when a file cites it and the complete run of the tests is green at that content.
- The ledger keeps one line for each complete run, by the content of the commit, and the judgments. It keeps
  no result for each test, component or target.
- The build tool decides which tests a change reaches. A project without one runs all of them.
- Tests outside the complete run belong to a runner that declares `inputs`: the files its run rests on.
- What an agent or a person judges works as before, at the same fingerprints.

## Consequences

Two branches never reopen each other's tested rules, in any language. Everything rests on the complete run: a slow
one or an unstable test holds back every rule. A merge asks for a run of its own only when both sides changed one
component, a global file or how tests run, so two branches of different components can still break the default
branch together, and what they merge into is not verified until a complete run passes there. The text of a rule can change
while its test does not: comparing with a revision says so and blocks nothing. A test emptied on purpose is not
detected, as before. `probata validate --list --targets` is removed, since no result is kept for each target.

## Confirmation

The rules of `verification` that rest on this decision, among them two branches that change one component and a red
test that validates no rule.
