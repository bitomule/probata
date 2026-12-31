# Parity corpus

A small synthetic shop that holds the hard cases of moving a project's specs to Probata. Each case
says what Probata gives for it; `tools/corpus_test.sh` checks every one through the command line,
on a copy committed to a fresh git repository with the Bazel extension installed.

`tools/bazel` stands in for `bazel query` and `bazel test`: it runs the test files that `tests/targets.json` lists,
writes the build events the Bazel extension reads, and appends each label it runs to
`bazel-runs.log`. A label named in the `FAIL` environment variable fails.

| Case | Where | What Probata gives |
|---|---|---|
| Titles that collide across files | "Refunds are recorded" in `specs/billing/billing.feature` and `specs/shipping/shipping.feature` | Two rules, `billing/refunds-are-recorded` and `shipping/refunds-are-recorded`, each with its own checks. |
| A superseded ADR | `refund-to-balance` supersedes `refund-to-card`, which "Refunds are recorded" still rests on | `probata check` gives one warning, `W110`, naming `billing/refund-to-balance`. |
| An adequate review on demand | `probata judge billing/refunds-are-recorded met --kind adequate` after every check passed | It prints its verdict and writes nothing; `validate` never lists adequacy. After `tests/refunds_test.py` changes, the complete run is pending and no rule is. |
| An open proposal | `proposal/billing.feature`, the proposed version of `specs/billing/billing.feature` | Over the approved specs, `probata graph --against HEAD` marks "Refund what is left" changed and "Refunds name their reason" new, and `untouched_tests` names the first, whose test `tests/billing_test.py` did not change. |
| A target two components share | `//tests:refunds_test` holds the marks of `billing` and of `shipping` | One `probata validate` runs it once. |

The same test walks a change end to end: the validated corpus takes the proposal, `graph --against`
shows its difference, a commit approves it, and `validate --list` refuses delivery while the new rule
has no test and the complete run is pending. The new rule gets its code and test, and every test passes.
The changed rule now says the refund goes to the shop balance, and its test checks only the amount, so
an adequate review asked for on demand says unmet, naming the card case, and records nothing. A test
that expects the shop balance then fails an implementation that pays the card and passes once it pays
the balance; the review on demand is met, `validate --list` allows delivery, and a plain
`probata validate` (nothing to run) and `probata validate --all` (every test passes) agree. Run it with an installed CLI from a Probata
checkout: `tools/corpus_test.sh probata`.
