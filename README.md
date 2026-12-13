# Probata

Write living specs that people can edit and agents can implement. Follow a rule from
a component overview down to the actual tests, their results and a review of what
they prove. Clients control the workflow around the engine.

```probata
component formatting;
method unit uses bazel/test;
method cli uses bazel/test;

rule "Formatting is stable" {
  when: "A developer formats a valid spec twice"
  then: "The second run leaves the file byte for byte as it was after the first run."
  verify: [unit, cli]
}
```

A test links itself with a comment such as `// spec: formatting/formatting-is-stable [unit]`.
The project chooses how to run each method. The rule stays readable before any code exists.

> **v0, a prototype.** The method protocol is a draft. Classic and typed rules still work.

Read the [design principles](docs/principles.md), [boundaries](docs/boundaries.md)
and [reconstruction procedure](docs/contracts/rebuild.md).

## Try 0.2.0 in a Git project

Download the [release](https://github.com/bitomule/probata/releases/tag/v0.2.0)
for Apple Silicon, or build from source with `cargo build --release --locked`.
Run the executable at the root of your Git project. Keep the spec files under
`specs/`. Start with `probata check` and `probata validate`. Check the
[implementation links guide](docs/impact.md) for a complete example.

A production file can carry a standalone comment such as
`// implements: formatting/formatting-is-stable`. A separate test uses
`// spec: formatting/formatting-is-stable [unit]`. The first identifies
what should be rechecked. Only the second can supply test evidence.
The reference index lives in Git's local metadata and can be rebuilt.
Use `probata context --json path/to/file` to inspect impact.

## Validate Probata's own specs

At the repository root run `probata validate`. It discovers [the specs](specs/),
links from Git-tracked tests and pending work. `probata verify` runs batches
through [installed capabilities](specs/methods.probata) and publishes the local report in `.probata/runs/results.json`. Media stay with the tool that produced them. When all methods for
a rule pass, a reviewer checks their combined adequacy. Manual reminders stay visible.
See [how to reconstruct the project](docs/contracts/rebuild.md) and
[the method protocol](docs/method-protocol.md). The tutorial below uses the classic syntax.

## Try it in 5 minutes

Needs macOS or Linux, and Homebrew or [bazelisk](https://github.com/bazelbuild/bazelisk). For the
editor: VS Code with its `code` command, and Node.

```sh
git clone https://github.com/bitomule/probata && cd probata
./install.sh        # builds with Bazel, installs ~/.local/bin/probata and the VS Code extension
```

The first build downloads the Rust toolchain and takes a few minutes. Then, on the example shop
(it has two broken marks, rules and events no test cites yet, and a missing snapshot on purpose, so
you see what Probata reports):

```sh
probata check examples/shop                 # parse, lint and type-check every spec
probata coverage --root examples/shop       # which tests cite which rule, and the deletion test
probata validate --root examples/shop       # what is not valid yet; never runs anything
```

```text
test     missing tests/order_test.rs
                 runner bazel
test     missing tests/shipping_test.rs
                 runner bazel
untested missing checkout/shipping-price/free-over-50
                 examples/shop/specs/checkout.probata:18
untested missing checkout/buyer-completes-purchase
                 examples/shop/specs/checkout.probata:42
untested missing checkout/refund-window
                 examples/shop/specs/checkout.probata:48
judged   missing checkout/summary-shows-total
                 examples/shop/specs/checkout.probata:55
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.es-light.png
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.it-light.png
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.pt-light.png
adequate missing checkout/Order/pay
                 examples/shop/specs/checkout.probata:34
                 tests/order_test.rs
untested missing checkout/Order/ship
                 examples/shop/specs/checkout.probata:34
untested missing checkout/Order/deliver
                 examples/shop/specs/checkout.probata:34
untested missing checkout/Order/cancel
                 examples/shop/specs/checkout.probata:34

pending: 6 untested (its author writes the test), 2 tests to run (probata verify), 1 adequate and 1 judged to judge (probata judge)
```

What a test proves is a rule or a machine event, and a test must also name each case of a rule.
The `untested` items are the author's work, not the validator's: no command can close them, only a
test that cites them.

- `checkout/shipping-price/free-over-50`: `tests/shipping_test.rs` has a test for it, but its mark
  says `checkout/shiping-price/free-over-50`, a typo `coverage` reports as `C003`. Until the mark is
  right, nothing proves that case.
- `checkout/buyer-completes-purchase`: a Maestro flow cites it, but no extension the shop uses runs
  Maestro flows.
- `checkout/refund-window`, and the `ship`, `deliver` and `cancel` events of the order machine: no
  test cites them at all.

There is no list of tests in the spec: `tests/shipping_test.rs` cites `checkout/shipping-price`,
and the shop's `bazel-tests` extension (`runner bazel; runs "tests/**/*.rs";`) knows how to run it.
`verify` finds each test's Bazel target with `bazel query` and runs it with `bazel test`:

```sh
probata verify --root examples/shop
```

```text
▶ bazelisk test //examples/shop:order_test
▶ bazelisk test //examples/shop:shipping_test
✓ tests/order_test.rs  //examples/shop:order_test passed
✓ tests/shipping_test.rs  //examples/shop:shipping_test passed
```

A passing test proves a rule only if it really checks it. A validator, ideally an agent or a
person who did not write the work, reads each unit and its tests and records that, naming the
nearest wrong behaviour the tests would still accept; then looks at the judged rule's captures,
one per language:

```sh
probata judge checkout/Order/pay met --kind adequate --root examples/shop \
  --reasoning "order_test.rs pays a placed order and checks it is paid" \
  --nearest-wrong "paying an order twice would pass: no test pays one that is already paid"
probata judge checkout/summary-shows-total met --kind judged --root examples/shop \
  --reasoning "the es, it and pt captures show the total with shipping, equal to the sum of its lines"
probata validate --root examples/shop
probata status --root examples/shop
```

`shipping-price` is not offered for an adequate judgement yet, and `judge` refuses it: `not judged:
no test cites checkout/shipping-price/free-over-50 yet: an adequate judgement covers the whole
rule`. What is left is only the author's:

```text
untested missing checkout/shipping-price/free-over-50
                 examples/shop/specs/checkout.probata:18
untested missing checkout/buyer-completes-purchase
                 examples/shop/specs/checkout.probata:42
untested missing checkout/refund-window
                 examples/shop/specs/checkout.probata:48
untested missing checkout/Order/ship
                 examples/shop/specs/checkout.probata:34
untested missing checkout/Order/deliver
                 examples/shop/specs/checkout.probata:34
untested missing checkout/Order/cancel
                 examples/shop/specs/checkout.probata:34

pending: 6 untested (its author writes the test), 0 tests to run (probata verify), 0 adequate and 0 judged to judge (probata judge)
```

```text
· checkout/Order/cancel              not verified — no test cites this event
· checkout/Order/deliver             not verified — no test cites this event
· checkout/Order/ship                not verified — no test cites this event
· checkout/buyer-completes-purchase  not verified (no runner) — tests/maestro/buyer_completes_purchase.yaml cites it, but no extension this component uses runs it
· checkout/refund-window             not verified — no test cites it and it is not judged
· checkout/shipping-price            not verified (shipping_test.rs, parts, adequate) — no test cites free-over-50
✓ checkout/Order/pay                 passed (order_test.rs, adequate)
✓ checkout/summary-shows-total       passed (judged by capture)

8 rules and events: 2 passed, 0 failed, 0 stale, 6 not verified
```

Now be the author and fix the typo: write `shipping-price` in the mark of
`examples/shop/tests/shipping_test.rs`. The test file changed, so it must run again, and the rule
is now ready for its adequate judgement:

```text
test     stale   tests/shipping_test.rs
                 runner bazel
adequate missing checkout/shipping-price
                 examples/shop/specs/checkout.probata:18
                 tests/shipping_test.rs
untested missing checkout/buyer-completes-purchase
                 examples/shop/specs/checkout.probata:42
…
pending: 5 untested (its author writes the test), 1 tests to run (probata verify), 1 adequate and 0 judged to judge (probata judge)
```

```sh
probata verify --root examples/shop
probata judge checkout/shipping-price met --kind adequate --root examples/shop \
  --reasoning "shipping_test.rs checks that 31 kg pays 12 € and that a 60 € basket ships free" \
  --nearest-wrong "charging 4.99 € for a 31 kg parcel in a 60 € basket would pass: no test weighs a heavy parcel in a basket over 50 €"
probata status --root examples/shop
```

```text
· checkout/Order/cancel              not verified — no test cites this event
· checkout/Order/deliver             not verified — no test cites this event
· checkout/Order/ship                not verified — no test cites this event
· checkout/buyer-completes-purchase  not verified (no runner) — tests/maestro/buyer_completes_purchase.yaml cites it, but no extension this component uses runs it
· checkout/refund-window             not verified — no test cites it and it is not judged
✓ checkout/Order/pay                 passed (order_test.rs, adequate)
✓ checkout/shipping-price            passed (shipping_test.rs, adequate)
✓ checkout/summary-shows-total       passed (judged by capture)

8 rules and events: 3 passed, 0 failed, 0 stale, 5 not verified
```

Now break something and watch:

- change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs` and run `validate`: only the
  tests are open again, because the code they passed on changed. The adequate and judged
  judgements still hold (neither the rules nor their tests changed): validation is incremental.

  ```text
  test     stale   tests/order_test.rs
                   runner bazel
  test     stale   tests/shipping_test.rs
                   runner bazel
  untested missing checkout/buyer-completes-purchase
  …
  pending: 5 untested (its author writes the test), 2 tests to run (probata verify), 0 adequate and 0 judged to judge (probata judge)
  ```

  Run `verify`: `shipping_test.rs` fails and no pass is written for it. Put `12.0` back and
  `validate` lists only the untested items again, without running anything;
- in VS Code, open `examples/shop/specs/checkout.probata` and type `charges` instead of `charge`:
  it is underlined, and completion offers the verbs `charge` and `free`;
- hover a kind, Cmd+click a `[[reference]]`, save a messy file and see it formatted.

Specs are not a wall of text. `buyer-completes-purchase` and `refund-window` `rest on` the decision
`hold-payments`, which carries its status (proposed, accepted, rejected, superseded) and the
alternative that was turned down. `shipping-price` `watches` the legacy coupon code it depends on
without owning it, so editing that file re-opens its tests. Draw the specs at three zoom levels
(an overview per component, short explanations per rule, full detail on demand), and review a spec
change as marked sheets rather than a diff of text:

```sh
probata graph examples/shop/specs --root examples/shop --against HEAD~1 > renderers/web/sample/graph.json
open -a "Google Chrome" renderers/web/review.html     # then load the file, or drop it on the page
```

With `--against <git-rev>`, `graph` and `view` mark every component, rule, case, example, event and
decision as new, changed, removed or unchanged since that revision, compared by meaning, keep what
each changed item was, and say which tests and judgements the change re-opens.

(Undo your edits with `git checkout examples/shop` and delete `examples/shop/.probata/`.)

For agents, `skills/probata-validation/SKILL.md` is a skill that runs a validation round: list it,
run the tests, judge each item after reading what it lists, record it, and send the `untested`
items back to the author. It asks that the agent who validates did not write the work; Probata does
not enforce it.

## What is in v0

| | |
|---|---|
| **The language** | Rules (`when`/`while`/`if`, `does`, `says`, `because`, `watches` for files a rule depends on without owning them), decisions with a status that rules `rest on`, terms, kinds, cases as named conditions, decision tables with typed verbs and exact text (`decides`), examples, state machines, judgement by capture, video, agent or person across languages, themes or any kind (`across`, with one capture per combination), `[[references]]` in prose, examples with inferred types (`given link = "…";`), `depends on`. Every construct earns its place: a test cites it, a check analyses it or a judge reads it; terms and kinds nothing uses are warnings. |
| **`check`** | Errors and warnings with stable codes and positions, across files and components. |
| **`fmt`** | One canonical layout, no options; `--check` for CI. |
| **`coverage`** | Links from `spec:` marks in any comment, transitions cited by event, evidence found by extensions; the deletion test over the files git tracks; `owns`, `owns not` and `exempt … because`. |
| **`validate` / `verify` / `judge` / `status`** | One round of validation over rules and machine events: `validate` lists what is not valid, including what no test cites yet (each case and typed example too); `verify` runs the tests that cite them through the runner of an extension (Bazel, mav) and writes a pass per test file; `judge` records that a unit's tests really check it (adequate) or that a judged rule holds on its evidence. A ledger of fingerprints in `.probata/ledger/`, per test file, rule and event, so a change re-opens only what rests on it; joined across branches by a git merge driver. Passed ✓, failed ✗, stale ⟳, not verified ·. |
| **Extensions** | A project declares typed facts and where their evidence lives (snapshot images, golden files, UI flows), and runners that run its tests (`runner bazel`, `runner mav`): see `extensions/`. |
| **`view`** | The model's views as JSON (`probata.views/0`); a demo web renderer in `renderers/web/`. |
| **`graph`** | The specs as one graph: components, rules and their parts, the decisions rules rest on, machine events, tests and runners, with every state (`probata.graph/0`). With `--against <git-rev>` (also on `view`), every item is marked against that revision, by meaning, with what the change re-opens. `renderers/web/review.html` draws it at three zoom levels, and a change review as marked sheets. |
| **`context`** | What applies to some code before working on it: for the given paths (`--component <id>`, or `--changed` since a merge-base) the components that own them, their rules with how each is proven and its state, the decisions they rest on, the contracts they depend on, and what a change would reopen. Versioned JSON (`probata.context/0`, [docs/context.md](docs/context.md)) for an agent tool, an editor panel or a CI comment; Probata installs no hooks. |
| **`lsp`** | Diagnostics, completion, hover, go to definition, formatting. VS Code extension in `editors/vscode/`. |

## Typed rules (prototype)

A rule's type is what proves it. The title is the rule; its properties say what is claimed and
under which conditions, never how. An extension offers the type, through a small protocol
([`probata.extension/1`](docs/extension-protocol.md)): it describes the properties, checks whether
the evidence covers each one, and runs it.

```
component chatbot-deeplink {
  owns "App/Deeplink/"
}

extension e2e "specs/extensions/e2e" {
  command: ["tools/fake-mav"]
}

rule "Opens on top of the current screen": e2e {
  session: loggedIn
  from: "You"
  open: "myapp://chatbot?source=help_center&message=Hello"
  expect: ["Chat Support"]
  back to: "Account"
}
```

A `unit` rule says `when` and `then`, with optional `examples`: plain text for readers, exact
values in backticks when they matter. Its proof is the test that cites it passing: Probata does
not read the test's `expect`s, whose names, matcher libraries and languages vary too much to
check, and nothing checks the examples:

```probata
rule "Ignores unknown keys": unit {
  when: "a chatbot link carries query keys it does not declare"
  then: "the chatbot opens all the same, without them"
  examples: ["`utm_source` and `campaign` in a link change nothing"]
}
```

Probata knows no domain types: a link is text. The `e2e` extension checks that `open` is an
absolute link with a scheme, and the one its flow opens.

Whether the evidence really checks the rule (an `adequate` judgement) is a policy each type
declares: `unit` and `e2e` make it optional (for `e2e`, `check` decides every property anyway), so
a passing run is enough. A team that wants the judgement anyway writes `adequate: required` in the
extension's declaration.

`examples/deeplink/` has two `unit` and two `e2e` rules, a fake app with Quick tests, two mav flows
and a fake `mav` and `bazel`, so it runs offline. It shows a check gap: a flow that leaves out the
close and the wait `back to` needs:

```sh
probata check examples/deeplink
probata validate --root examples/deeplink   # the check gap and the tests to run
probata verify --root examples/deeplink     # runs each rule's evidence through its extension
```

The extensions are in `extensions/e2e/` (mav flows) and `extensions/unit/` (`bazel test`). Rules
written in the older form keep working, with the runners built into Probata.

## Learn more

- [Guide](docs/guide.md): write your first specs.
- [Reference](docs/reference.md): the whole language, every command and every diagnostic code.
- [Extension protocol](docs/extension-protocol.md): how an extension offers rule types.
- [Context](docs/context.md): `probata context` and its JSON (`probata.context/0`), for integrators.
- [Extensions](extensions/README.md) and the [VS Code extension](editors/vscode/README.md).
- [The validation skill](skills/probata-validation/SKILL.md): how an agent validates work against its specs.

## Build from source

Probata builds with Bazel (8.4.2, rules_rust, Rust 1.98). `Cargo.toml` and `Cargo.lock` only declare
the third-party crates; nothing is built with cargo.

```sh
bazelisk test //...                         # unit tests, and every example passes check and fmt
bazelisk run //:probata -- check examples/shop
```

## Licence

The tool is under Apache-2.0 or MIT, at your option (`LICENSE-APACHE`, `LICENSE-MIT`). The language
specification (`docs/reference.md`) is under CC BY 4.0 (`docs/LICENSE`).
