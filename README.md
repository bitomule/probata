# Probata

Write living specs that people can edit and agents can implement. Follow a rule from
a component overview down to the actual tests, their results and a review of what
they prove. Clients control the workflow around the engine.

```gherkin
Feature: Checkout

  Scenario: Refund window
    Rests on: hold-payments
    When the buyer asks for a refund within 48 hours of delivery
    Then the refund is granted, because the payment has not reached the seller yet
```

A test links itself with a comment such as `// spec: checkout/refund-window`. The installed
extension runs it: a rule needs no tag and the project no declaration. With several extensions a
feature or a rule names one, `@bazel` or `@mav`, and `@agent`, `@person`, `@capture` or `@video` ask
for a judgment instead of a test. The rule stays readable before any code exists.

> **v0, a prototype.** The method protocol is a draft.

Read the [design principles](docs/principles.md), [boundaries](docs/boundaries.md)
and [reconstruction procedure](docs/contracts/rebuild.md).

## Try 0.11.0 in a project

Download the [release](https://github.com/bitomule/probata/releases/tag/v0.11.0)
for Apple Silicon, or build from source with `cargo build --release --locked`:

```sh
curl -fLO https://github.com/bitomule/probata/releases/download/v0.11.0/probata-darwin-arm64
curl -fLO https://github.com/bitomule/probata/releases/download/v0.11.0/probata-darwin-arm64.sha256
shasum -a 256 -c probata-darwin-arm64.sha256 && install -m 755 probata-darwin-arm64 ~/.local/bin/probata
```

Releases after 0.5.1 also ship `probata-linux-x86_64` and `probata-linux-arm64`, and every
binary carries a GitHub provenance attestation. Verify it before installing:
`gh attestation verify probata-<platform> --repo bitomule/probata`.

Run the executable at the root of your project. Keep the spec files under
`specs/`. Start with `probata check` and `probata validate`. A project written for 0.10 or before runs
`probata migrate` once ([what changes](docs/release-notes/0.11.0.md)). Check the
[implementation links guide](docs/impact.md) for a complete example.

A production file can carry a standalone comment such as
`// implements: checkout/refund-window`. A separate test uses
`// spec: checkout/refund-window`. The first identifies
what should be rechecked. Only the second can supply test evidence.
Use `probata context --json path/to/file` to inspect impact.

A component is a Gherkin `.feature` file, with a `probata.toml` for the settings of its runners, a
`<name>.toml` beside the feature for what Gherkin has no place for (dependencies, state machines,
terms) and `adr/<id>.md` files for decisions.

## Validate Probata's own specs

At the repository root run `probata validate`. It discovers [the specs](specs/),
links from the tests in the folder and pending work. `probata validate` runs batches
through the [installed extensions](extensions/README.md) and publishes the local report in `.probata/runs/results.json`. Media stay with the tool that produced them. When everything that proves
a rule passes, the rule passes; a reviewer can check their combined adequacy on demand with
`probata judge --kind adequate`, which prints its verdict and records nothing. Manual reminders stay visible.
See [how to reconstruct the project](docs/contracts/rebuild.md) and
[the method protocol](docs/method-protocol.md).

## Try it in 5 minutes

Needs macOS or Linux, and Homebrew or [bazelisk](https://github.com/bazelbuild/bazelisk). For the
editor: VS Code with its `code` command, and Node.

```sh
git clone https://github.com/bitomule/probata && cd probata
./install.sh        # builds with Bazel, installs ~/.local/bin/probata and the VS Code extension
```

The first build downloads the Rust toolchain and takes a few minutes. Then, on the example shop
(it has two broken marks, and rules and events no test cites yet, on purpose, so you see what
Probata reports):

```sh
probata check examples/shop                 # read and lint every spec
probata coverage --root examples/shop       # which tests cite which rule, and the deletion test
probata validate --list --root examples/shop   # what is left to do; runs nothing (without --list it runs what a runner can)
```

```text
manual   advice  checkout/buyer-completes-purchase [manual]
                 examples/shop/specs/checkout.feature:4
                 the transaction closes and the held payment reaches the seller within one day
unrun    missing checkout/refund-window [bazel]
                 tests/refund_test.rs:3
composition missing checkout/shipping-price
                 checkout/shipping-price examples/shop/specs/checkout.feature:16
                 checkout/shipping-price/free-over-50 examples/shop/specs/checkout.feature:24
                 checkout/shipping-price/heavy-parcels examples/shop/specs/checkout.feature:20
untested missing checkout/shipping-price [bazel]
                 examples/shop/specs/checkout.feature:16
unrun    missing checkout/shipping-price/heavy-parcels [bazel]
                 tests/shipping_test.rs:3
untested missing checkout/shipping-price/free-over-50 [bazel]
                 examples/shop/specs/checkout.feature:24
test     missing checkout/tests-of-a-held-payment-give-the-time [lint] on checkout/buyer-completes-purchase
                 examples/shop/specs/checkout.feature:29
                 [lint] on checkout/buyer-completes-purchase examples/shop/specs/checkout.feature:4
                 [lint] code src/checkout/order.rs
                 [lint] code src/checkout/shipping.rs
test     missing checkout/tests-of-a-held-payment-give-the-time [lint] on checkout/refund-window
                 examples/shop/specs/checkout.feature:29
                 [lint] on checkout/refund-window examples/shop/specs/checkout.feature:10
                 [lint] test tests/refund_test.rs:3
                 [lint] code src/checkout/order.rs
                 [lint] code src/checkout/refund.rs
                 [lint] code src/checkout/shipping.rs
unrun    missing checkout/Order/pay [bazel]
                 tests/order_test.rs:3
untested missing checkout/Order/ship [bazel]
                 examples/shop/specs/checkout.toml:8
untested missing checkout/Order/deliver [bazel]
                 examples/shop/specs/checkout.toml:9
untested missing checkout/Order/cancel [bazel]
                 examples/shop/specs/checkout.toml:10
1 parent rules to review against their children

pending: 5 untested (its author writes the test), 3 linked without a runner, 2 checks to run (probata validate), 0 judgments to make (probata judge --method)
```

What a test proves is a rule or a machine event. The `untested`
items are the author's work, not the validator's: no command can close them, only a test that
cites them.

- `checkout/shipping-price/free-over-50`: `tests/shipping_test.rs` has a test for it, but its mark says
  `checkout/shipping-price/fre-over-50`, a typo `coverage` reports as `C003`. Until the mark is right, nothing
  proves that rule.
- `checkout/shipping-price` and the `ship`, `deliver` and `cancel` events of the order machine: no
  test cites them at all.
- `checkout/buyer-completes-purchase` asks a person to check it (`manual`): a reminder that blocks
  nothing and never records a pass.
- `unrun` means a test cites the check but nothing runs it here: the shop's rules are tagged
  `@bazel`, and the Bazel extension is not installed in the example.
- `checkout/tests-of-a-held-payment-give-the-time` is a **convention**: a rule that `Applies to:`
  the decision `hold-payments`, so it is checked on every rule that rests on it, here
  `buyer-completes-purchase` and `refund-window`. Its tag `@lint` names a runner of the example,
  `tools/fake-clock`, which receives each of those rules with its tests and code and fails one whose
  tests read the system clock. `probata validate --root examples/shop` runs both checks; add a test
  of the refund window that calls `SystemTime::now()` and the check on `refund-window` fails.

There is no list of tests in the spec: `tests/shipping_test.rs` cites `checkout/shipping-price/heavy-parcels`,
and the tag of the rule says what runs it. With the extension
installed, `validate` runs the tests, writes a pass for each check that passes, and `judge` and
`status` take it from there: a unit passes once its checks pass, a parent rule also gets a recorded
`composition` judgement, and a validator can ask on demand whether a passing test really checks its
rule (`probata judge --kind adequate`, which records nothing). The [guide](docs/guide.md) walks
through a whole round on this example, with the real output of each command.

Try the rest on your own:

- change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs`: every check that rested on
  that file is open again, because validation is incremental;
- in VS Code, open `examples/shop/specs/checkout.feature` and type `@bazle` instead of `@bazel`:
  the tag is underlined with a `W115` warning, and completion after `@` offers what proves a rule;
- hover a tag, Cmd+click a `[[reference]]` or a `Rests on:` decision and follow it to its
  definition.

Specs are not a wall of text. `buyer-completes-purchase` and `refund-window` `rest on` the decision
`hold-payments`, an architecture decision record that keeps its reasoning and the alternative that
was turned down; a later record can supersede it without editing it. The convention that applies
to it is written once and reaches every rule that rests on it, without naming a file:
`probata context --rule checkout/refund-window --root examples/shop` shows it beside the rule. `shipping-price` has two child
rules that prove it together. A file that starts with `// implements: checkout` ties its code to the component, so editing it re-opens the component's checks. Draw the specs at three zoom levels (an
overview per component, short explanations per rule, full detail on demand), and review a spec
change as marked sheets rather than a diff of text. The sample graph is generated with the shop as
its own git repository, in a copy of `examples/shop`:

```sh
probata graph specs --root . --against HEAD~1 > renderers/web/sample/graph.json
open -a "Google Chrome" renderers/web/review.html     # then load the file, or drop it on the page
```

With `--against <git-rev>`, `graph` and `view` mark every component, rule, event and decision as
new, changed, removed or unchanged since that revision, compared by meaning, keep what each changed
item was, and say which tests and judgements the change re-opens.

(Undo your edits with `git checkout examples/shop`.)

For agents, `skills/probata-validation/SKILL.md` is a skill that runs a validation round: list it,
run the tests, judge each item after reading what it lists, record it, and send the `untested`
items back to the author. It asks that the agent who validates did not write the work; Probata does
not enforce it.

For writing specs, `skills/probata-authoring/SKILL.md` is the skill that runs the author's loop:
`probata check`, the tests and their marks, `probata coverage` and `probata validate --list`, with
the usual diagnostics and what never to do to get a pass.

## What is in v0

| | |
|---|---|
| **The specs** | Gherkin `.feature` files: scenarios are rules (`When`, `Then`, nested `Rule:` children, a tag where tests are not what proves them), with `probata.toml` for the settings of runners and judgments, a `<name>.toml` per component for state machines whose events are checks, terms, boundaries, `depends` and `exempt`, and `adr/<id>.md` decisions that rules rest on (`Rests on:`, `@decision:`). A convention, a rule that `Applies to:` a decision, is written once and checked on every rule that rests on it, with the files the marks give and no path in the spec. `[[references]]` in prose. Every construct earns its place: a test cites it, a check analyses it or a reviewer reads it; terms nothing uses are warnings. |
| **`check`** | Errors and warnings with stable codes and positions, across files and components. |
| **`coverage`** | Links from `spec:` marks in any comment and `implements:` links in production code, which also say which component a file belongs to; the deletion test over the files that count; `exempt` for files that cannot carry a comment. |
| **`validate` / `judge` / `status`** | One round of validation over rules and machine events: `validate` runs the pending checks through the installed extensions (Bazel, a contract, a mav flow, any executable that speaks the method protocol), writes the state of each component whose tests all pass, and lists what is still not valid (tests nobody wrote, checks that failed, parents to judge against their children); `judge` records that a parent and its children say what it promises (`composition`), or, on demand and without recording anything, says whether a unit's tests really check it (`adequate`). A ledger of fingerprints, a line per component and a file per judgement, so a change re-opens only what rests on it; in a git project it lives in the ref `refs/probata/ledger`, outside every branch, and each write fetches, joins and pushes it, so it never shows in a pull request; a CI with read-only access runs `PROBATA_NO_SHARE=1 probata validate`, which reads it and pushes nothing. Passed ✓, failed ✗, stale ⟳, not verified ·, manual reminder !. |
| **What proves a rule** | The installed extension runs the tests of every rule, with settings in `[runner.bazel]` when it needs any; a project's own executable is a `[runner.e2e]` with `path = "tools/e2e.sh"`; `@agent`, `@person`, `@capture` and `@video` are judgments and `@manual` a reminder: see `extensions/` and the [method protocol](docs/method-protocol.md). |
| **`migrate`** | Writes a project of the form before 0.11 (declared methods, `[unit]` in the marks) in this one, all at once, and keeps what had passed. |
| **`view`** | The model's views as JSON (`probata.views/0`); a demo web renderer in `renderers/web/`. |
| **`graph`** | The specs as one graph: components, rules and their parents, the decisions rules rest on, machine events, tests and runners, with every state (`probata.graph/0`). With `--against <git-rev>` (also on `view`), every item is marked against that revision, by meaning, with what the change re-opens. `renderers/web/review.html` draws it at three zoom levels, and a change review as marked sheets. |
| **`context`** | What applies to some code before working on it: for the given paths (`--component <id>`, `--rule <component/rule>`, or `--changed` since a merge-base) the components that own them, their rules with how each is proven and its state, the decisions they rest on, the conventions they follow, the contracts they depend on, and what a change would reopen. Versioned JSON (`probata.context/0`, [docs/context.md](docs/context.md)) for an agent tool, an editor panel or a CI comment; Probata installs no hooks. |
| **`lsp`** | Diagnostics, completion, hover and go to definition in `.feature` files. VS Code extension in `editors/vscode/`. |

## Learn more

- [Guide](docs/guide.md): write your first specs.
- [Reference](docs/reference.md): the whole language, every command and every diagnostic code.
- [Library](docs/library.md): read specs from a folder, a commit or proposed files, and run every command from a program.
- [Method protocol](docs/method-protocol.md): how an executable runs the checks of a project.
- [Context](docs/context.md): `probata context` and its JSON (`probata.context/0`), for integrators.
- [Extensions](extensions/README.md) and the [VS Code extension](editors/vscode/README.md).
- [The validation skill](skills/probata-validation/SKILL.md): how an agent validates work against its specs.
- [The authoring skill](skills/probata-authoring/SKILL.md): how an agent writes and edits specs.

## Build from source

Probata builds with Bazel (8.4.2, rules_rust, Rust 1.98). `Cargo.toml` and `Cargo.lock` only declare
the third-party crates; nothing is built with cargo.

```sh
bazelisk test //...                         # unit tests, and every example passes check
bazelisk run //:probata -- check examples/shop
```

## Licence

The tool is under Apache-2.0 or MIT, at your option (`LICENSE-APACHE`, `LICENSE-MIT`). The language
specification (`docs/reference.md`) is under CC BY 4.0 (`docs/LICENSE`).
