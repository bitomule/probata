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

A test links itself with a comment such as `// spec: formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/formatting-is-stable [unit]`.
The project chooses how to run each method. The rule stays readable before any code exists.

> **v0, a prototype.** The method protocol is a draft.

Read the [design principles](docs/principles.md), [boundaries](docs/boundaries.md)
and [reconstruction procedure](docs/contracts/rebuild.md).

## Try 0.4.3 in a project

Download the [release](https://github.com/bitomule/probata/releases/tag/v0.4.3)
for Apple Silicon, or build from source with `cargo build --release --locked`:

```sh
curl -fLO https://github.com/bitomule/probata/releases/download/v0.4.3/probata-darwin-arm64
curl -fLO https://github.com/bitomule/probata/releases/download/v0.4.3/probata-darwin-arm64.sha256
shasum -a 256 -c probata-darwin-arm64.sha256 && install -m 755 probata-darwin-arm64 ~/.local/bin/probata
```

Run the executable at the root of your project. Keep the spec files under
`specs/`. Start with `probata check` and `probata validate`. Check the
[implementation links guide](docs/impact.md) for a complete example.

A production file can carry a standalone comment such as
`// implements: formatting/formatting-is-stable`. A separate test uses
`// spec: formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/formatting-is-stable [unit]`. The first identifies
what should be rechecked. Only the second can supply test evidence.
Use `probata context --json path/to/file` to inspect impact.

A component can also be written as Gherkin: a `.feature` file, with a `probata.toml` for methods
and a `<name>.toml` for what a feature has no place for. Both formats live in one project and give
one model; see the [Gherkin pilot](docs/gherkin-pilot.md).

## Validate Probata's own specs

At the repository root run `probata validate`. It discovers [the specs](specs/),
links from the tests in the folder and pending work. `probata validate` runs batches
through [installed capabilities](specs/methods.probata) and publishes the local report in `.probata/runs/results.json`. Media stay with the tool that produced them. When all methods for
a rule pass, the rule passes; a reviewer can check their combined adequacy on demand with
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
probata check examples/shop                 # parse and lint every spec
probata coverage --root examples/shop       # which tests cite which rule, and the deletion test
probata validate --root examples/shop       # runs what a runner can, lists what is left (--list runs nothing)
```

```text
untested missing checkout/shipping-price [unit]
                 examples/shop/specs/checkout.feature:16
test     missing checkout/shipping-price/heavy-parcels [unit]
                 tests/shipping_test.rs:3
untested missing checkout/shipping-price/free-over-50 [unit]
                 examples/shop/specs/checkout.feature:24
manual   advice  checkout/buyer-completes-purchase [manual]
                 examples/shop/specs/checkout.feature:4
                 the transaction closes and the held payment reaches the seller within one day
untested missing checkout/refund-window [unit]
                 examples/shop/specs/checkout.feature:10
test     missing checkout/Order/pay [unit]
                 tests/order_test.rs:3
untested missing checkout/Order/ship [unit]
                 examples/shop/specs/checkout.toml:8
untested missing checkout/Order/deliver [unit]
                 examples/shop/specs/checkout.toml:9
untested missing checkout/Order/cancel [unit]
                 examples/shop/specs/checkout.toml:10
composition missing checkout/shipping-price
                 checkout/shipping-price examples/shop/specs/checkout.feature:16
                 checkout/shipping-price/free-over-50 examples/shop/specs/checkout.feature:24
                 checkout/shipping-price/heavy-parcels examples/shop/specs/checkout.feature:20
1 parent rules to review against their children

pending: 6 untested (its author writes the test), 2 checks to run (probata validate), 0 judgments to make (probata judge --method)
```

What a test proves is a rule or a machine event, with the method it exercises. The `untested`
items are the author's work, not the validator's: no command can close them, only a test that
cites them.

- `checkout/shipping-price/free-over-50`: `tests/shipping_test.rs` has a test for it, but its mark says
  `checkout/shipping-price/fre-over-50`, a typo `coverage` reports as `C003`. Until the mark is right, nothing
  proves that rule.
- `checkout/shipping-price`, `checkout/refund-window` and the `ship`, `deliver` and `cancel`
  events of the order machine: no test cites them at all.
- `checkout/buyer-completes-purchase` asks a person to check it (`manual`): a reminder that blocks
  nothing and never records a pass.

There is no list of tests in the spec: `tests/shipping_test.rs` cites `checkout/shipping-price/heavy-parcels
[unit]`, and the shop's `method unit uses bazel/test;` knows how to run it. Fix the typo, then
`validate` asks the Bazel runner for each test's targets and runs them:

```sh
probata validate --root examples/shop
```

```text
▶ unit / bazel-unit (3 checks)
✓ checkout/Order/pay[unit]  Bazel passed: //examples/shop:order_test
✓ checkout/shipping-price/free-over-50[unit]  Bazel passed: //examples/shop:shipping_test
✓ checkout/shipping-price/heavy-parcels[unit]  Bazel passed: //examples/shop:shipping_test
```

A unit passes once its checks pass. Whether a passing test really checks it is a question you
ask on demand, for one unit: a validator, ideally an agent or a person who did not write the work,
reads the unit and its tests and gives a verdict, naming the nearest wrong behaviour the tests would
still accept. Probata prints the verdict, the fingerprint it holds at and what was read, exits 1
when it is `unmet`, and records nothing: validation never waits for it.

```sh
probata judge checkout/Order/pay met --kind adequate --root examples/shop \
  --reasoning "order_test.rs pays a placed order and checks it is paid" \
  --nearest-wrong "paying an order twice would pass: no test pays one that is already paid"
probata validate --root examples/shop
probata status --root examples/shop
```

`judge` refuses an adequate review of `shipping-price`: it lists methods but no test cites it, so
its checks have not passed (`every automated method must pass before an adequate review`). A parent
rule also gets a `--kind composition` judgement of itself and its direct children, which is
recorded. What is left is the author's:

```text
untested missing checkout/shipping-price [unit]
                 examples/shop/specs/checkout.feature:16
untested missing checkout/refund-window [unit]
                 examples/shop/specs/checkout.feature:10
untested missing checkout/Order/ship [unit]
                 examples/shop/specs/checkout.toml:8
…
```

```text
· checkout/Order/cancel               not verified (unit) — unit untested missing
· checkout/Order/deliver              not verified (unit) — unit untested missing
· checkout/Order/ship                 not verified (unit) — unit untested missing
· checkout/refund-window              not verified (unit) — unit untested missing
· checkout/shipping-price             not verified (unit, composition missing, checkout/shipping-price/heavy-parcels, checkout/shipping-price/free-over-50) — unit untested missing
! checkout/buyer-completes-purchase   manual (manual) — manual manual advice
✓ checkout/Order/pay                  passed (unit)
✓ checkout/shipping-price/free-over-50  passed (unit)
✓ checkout/shipping-price/heavy-parcels passed (unit)
1 manual checks

9 rules and events: 3 passed, 0 failed, 0 stale, 5 not verified
```

Now break something and watch:

- change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs` and run `validate --list`:
  only the checks are open again, because the code they passed on changed: validation is
  incremental. Run
  `validate`: the shipping checks fail and no pass is written for them. Put `12.0` back and
  `validate` lists only the untested items again, without running anything;
- in VS Code, open `specs/language.probata` and type `verfy` instead of `verify`:
  it is underlined, and completion offers the properties of a rule;
- hover a rule, Cmd+click a `[[reference]]`, save a messy file and see it formatted.

Specs are not a wall of text. `buyer-completes-purchase` and `refund-window` `rest on` the decision
`hold-payments`, an architecture decision record that keeps its reasoning and the alternative that
was turned down; a later record can supersede it without editing it. `shipping-price` has two child
rules that prove it together. A file that starts with `// implements: checkout` ties its code to the component, so editing it re-opens the checks. Draw the specs at three zoom levels (an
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

(Undo your edits with `git checkout examples/shop` and delete `examples/shop/.probata/`.)

For agents, `skills/probata-validation/SKILL.md` is a skill that runs a validation round: list it,
run the tests, judge each item after reading what it lists, record it, and send the `untested`
items back to the author. It asks that the agent who validates did not write the work; Probata does
not enforce it.

## What is in v0

| | |
|---|---|
| **The language** | Rules (`when`, `then`, `verify`, nested child rules), methods and runners, architecture decision records (`adr`) that rules `rest on`, terms, state machines whose events are checks, `[[references]]` in prose, `depends on`. Every construct earns its place: a test cites it, a check analyses it or a reviewer reads it; terms nothing uses are warnings. |
| **`check`** | Errors and warnings with stable codes and positions, across files and components. |
| **`fmt`** | One canonical layout, no options; `--check` for CI. |
| **`coverage`** | Links from `spec:` marks in any comment and `implements:` links in production code, which also say which component a file belongs to; the deletion test over the files that count; `exempt` for files that cannot carry a comment. |
| **`validate` / `judge` / `status`** | One round of validation over rules and machine events: `validate` runs the pending checks through the runner of each method (Bazel, a contract, a mav flow, any executable that speaks the method protocol), writes a pass per check, and lists what is still not valid (tests nobody wrote, checks that failed, parents to judge against their children); `judge` records that a parent and its children say what it promises (`composition`), or, on demand and without recording anything, says whether a unit's tests really check it (`adequate`). A ledger of fingerprints in `.probata/ledger/`, per check and judgement, so a change re-opens only what rests on it; joined across branches by a git merge driver. Passed ✓, failed ✗, stale ⟳, not verified ·, manual reminder !. |
| **Methods** | A project declares how its rules are proven (`method unit uses bazel/test;`, `runner e2e "tools/e2e.sh"`) and which executables run them: see `extensions/` and the [method protocol](docs/method-protocol.md). |
| **`view`** | The model's views as JSON (`probata.views/0`); a demo web renderer in `renderers/web/`. |
| **`graph`** | The specs as one graph: components, rules and their parents, the decisions rules rest on, machine events, tests and runners, with every state (`probata.graph/0`). With `--against <git-rev>` (also on `view`), every item is marked against that revision, by meaning, with what the change re-opens. `renderers/web/review.html` draws it at three zoom levels, and a change review as marked sheets. |
| **`context`** | What applies to some code before working on it: for the given paths (`--component <id>`, or `--changed` since a merge-base) the components that own them, their rules with how each is proven and its state, the decisions they rest on, the contracts they depend on, and what a change would reopen. Versioned JSON (`probata.context/0`, [docs/context.md](docs/context.md)) for an agent tool, an editor panel or a CI comment; Probata installs no hooks. |
| **`lsp`** | Diagnostics, completion, hover, go to definition, formatting. VS Code extension in `editors/vscode/`. |

## Learn more

- [Guide](docs/guide.md): write your first specs.
- [Reference](docs/reference.md): the whole language, every command and every diagnostic code.
- [Library](docs/library.md): read specs from a folder, a commit or proposed files, and run every command from a program.
- [Method protocol](docs/method-protocol.md): how an executable runs the checks of a method.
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
