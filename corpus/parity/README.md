# Parity corpus

A small synthetic shop that holds the hard cases of moving a project's specs to Probata. Each case
says what Probata gives for it; `tools/corpus_test.sh` checks every one through the command line,
on a copy committed to a fresh git repository with the Bazel extension installed.

`tools/bazel` stands in for `bazel test`: it runs the test files that `tests/targets.json` lists,
writes the build events the Bazel extension reads, and appends each label it runs to
`bazel-runs.log`. A label named in the `FAIL` environment variable fails.

| Case | Where | What Probata gives |
|---|---|---|
| Titles that collide across files | "Refunds are recorded" in `specs/billing.probata` and `specs/shipping.probata` | Two rules, `billing/refunds-are-recorded` and `shipping/refunds-are-recorded`, each with its own checks. |
| A whole suite next to marked tests | The `unit` runner's `suite: ["//..."]`; `tests/smoke_test.py` carries no mark | `probata validate` runs the smoke test with the marked ones; while it fails, no `unit` check is credited. |
| A superseded ADR | `refund-to-balance` supersedes `refund-to-card`, which "Refunds are recorded" still rests on | `probata check` gives one warning, `W110`, naming `billing/refund-to-balance`. |
| A valid and a stale judgment | Adequate judgments of `billing/refund-what-is-left` and `billing/refunds-are-recorded` | After `tests/refunds_test.py` changes, only the second is stale. |
| An open proposal | `proposal/billing.probata`, the proposed version of `specs/billing.probata` | Over the approved specs, `probata graph --against HEAD` marks "Refund what is left" changed and "Refunds name their reason" new, and reopens `tests/billing_test.py`. |
| A change only the suite reads | `src/shipping/parcels.py` and `tests/shipping_test.py` change the price of a light parcel; `tests/smoke_test.py` still expects the old one | Both `unit` checks are stale, why naming `src/shipping/parcels.py`; a plain `probata validate` runs the smoke test and fails both, as `--all` does. |
| A target two components share | `//tests:refunds_test` holds the marks of `billing` (`unit`) and `shipping` (`integration`) | One `probata validate` runs it once. |

The same test walks a change end to end: the validated corpus takes the proposal, `graph --against`
shows its difference, a commit approves it, and `validate --list` refuses delivery while the new rule
has no test and the changed one is stale. The new rule gets its code and test. The changed rule now
says the refund goes to the shop balance, and its test checks only the amount, so the review is
recorded unmet and delivery stays refused. A test that expects the shop balance then fails an
implementation that pays the card and passes once it pays the balance; the review is met naming the
card case, `validate --list` allows delivery, and a plain `probata validate` (nothing to run) and
`probata validate --all` (every test passes) agree. Run it with an installed CLI from a Probata
checkout: `tools/corpus_test.sh probata`.
