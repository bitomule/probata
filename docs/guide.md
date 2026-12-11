# Writing your first Probata specs

This guide walks you through Probata from an empty file to a checked, formatted and measured set of
specs. It builds on the example in the repository, a small shop (`examples/shop/`), and on a few
small examples written for it: a basket, a login lockout and a parcel tracker. Every snippet here
passes `probata check`.

For the exact grammar, every diagnostic and the JSON shapes, see the [reference](reference.md).

## What Probata is

Probata is a spec language and a spec engine. A spec says what a part of your system does and why,
as a list of **rules**. Each rule carries its **reason**, so that whoever changes the code later
knows what the behaviour protects.

Three ideas shape everything else:

- **Specs are not tests.** A rule states a behaviour; tests, flows and code prove it. They point at
  the rule they prove with a `spec:` comment, and Probata tells you which rules nobody proves.
- **Everything is typed and deterministic.** IDs, vocabularies (`kind`), records (`shape`), literal
  units and state machines are checked. The same files give the same answer on every machine.
- **Probata never draws.** It parses, checks, formats, measures coverage, runs the tests that
  cite a rule and keeps what verified each rule, and it hands the model's views (rules, decision tables, state machines, glossaries) out as JSON.
  Drawing them is the job of a client; a demo web renderer lives in `renderers/web/`.

Specs live in the repository of the implementation they describe. If two apps implement the same
feature, each repository has its own specs.

## Running the tool

Probata is built with Bazel. The install script at the root of the repository, `./install.sh`,
builds it, runs the tests and puts the `probata` binary on your `PATH` (in `~/.local/bin`). From the
repository root:

```sh
probata check examples/shop
```

You can also run it through Bazel without installing it, as
`bazelisk run //:probata -- check examples/shop`. Under `bazel run`, paths are resolved from the
directory where you typed the command, so you pass them as you would to any other tool. The rest of
this guide calls the installed `probata`.

`check` prints one line per problem, as `file:line:col: error[CODE]: message`, then a summary:

```text
3 files, 3 components: 4 rules (2 cases, 0 examples), 1 machines, 0 terms, 3 types — 0 errors, 0 warnings
```

Each folder under `examples/` is its own workspace: check them one at a time. The repository ships
one, `examples/shop/`, next to `extensions/`.

## A first component

Every `.probata` file starts with the component it belongs to. Create
`specs/checkout.probata`:

```probata
component checkout;

rule refund-window {
  does "let the buyer ask for a refund within 48 hours of delivery";
  because "after that the payment has reached the seller";
}
```

A few things to notice:

- Whitespace and line breaks mean nothing. Every fact ends with `;`, every block is wrapped in
  `{ }`, and the last fact of a block also takes its `;`, so adding a line never touches the one
  before it.
- IDs such as `checkout` and `refund-window` are kebab-case: lowercase ASCII letters, digits and
  single dashes, starting with a letter.
- Text goes between double quotes, on one line. Inside, `\"` is a quote and `\\` a backslash.
- `#` starts a comment that runs to the end of the line. Comments are not part of the model.

A component can be split across several files: every file that starts with `component checkout;`
adds to the same component, so a large component can keep, say, its pricing rules in
`pricing.probata` and its refunds in `refunds.probata`. IDs are unique across all the files of a
component.

Run `check` on the folder and you get `0 errors`. Run `fmt` and the file is rewritten in the one
canonical layout (there are no options).

## Rules

The rule is the unit of a spec. Its full reference is `component/rule`, here
`checkout/refund-window`. A rule holds:

| Fact | How many | What it says |
|---|---|---|
| `when "…";`, `while "…";` or `if "…";` | at most one | When the rule applies: on an event (`when`), during a state (`while`), or under a condition (`if`). |
| `does "…";` | one or more | What the system does. |
| `says "…";` | at most one | A statement about the system, for rules that are not an action. |
| `because "…";` | at most one | The reason. Keep it short. |
| `law "…";` | any | A property that always holds, to link property-based tests to. |

A rule needs at least one `does` or a `says`. Use `does` for behaviour and `says` for a statement;
having both is allowed but gives warning `W101`.

A shop's basket, with one rule of each trigger:

```probata
component basket;

rule reserve-on-add {
  when "the buyer adds an item to the basket";
  does "hold one unit of the item's stock for 30 minutes";
  because "two buyers should not both pay for the last unit";
}

rule release-when-expired {
  if "the hold is older than 30 minutes";
  does "put the unit back on sale";
  because "an abandoned basket must not hide stock from other buyers";
}

rule show-stock-left {
  while "the item is in the basket";
  does "show how many units are left next to it";
}
```

And a rule that is a statement rather than an action:

```probata
rule summary-is-read-only {
  says "The checkout summary cannot be edited; changes go back to the basket.";
}
```

A lesson learned is also a rule: write what the system does now, and put the incident in
`because`. An end-to-end journey (a UI flow that walks the running app) is a rule too; the flow
cites it like any other test. There is no separate "journey" or "flow" construct.

### Exact text and explanation

Quoted text plays one of two roles. In `says`, `because`, `when`, `while`, `if`, `does` and
`criteria` it is **explanation**: rewording it keeps the meaning. Everywhere else (the text of an
outcome such as `refuse "…"`, a `Text` value, the prose of an example) it is **exact text**: it is
part of the contract, and changing it changes the spec's meaning. Write exact text exactly as the
user or the caller will see it.

Explanation can point at other parts of the spec with `[[reference]]`. Here `[[Order/deliver]]`
names the `deliver` event of the shop's `Order` machine (see [State machines](#state-machines)):

```probata
rule refund-window {
  does "let the buyer ask for a refund within 48 hours of delivery";
  because "after [[Order/deliver]] the payment is on its way to the seller";
}
```

`check` resolves every `[[…]]` and reports one that names nothing (`P093`). A reference is
written from the current component: `rule`, `rule/case`, `rule/example`, `Machine/event`, a term,
kind, shape or machine, or `component/…` for another component's (which needs `depends on`,
below). The same `[[…]]` is also read in an example's prose. Exact text is never interpreted: in
`refuse "…"` or a `Text` value, `[[` is just two characters.

## Terms

A `term` is a glossary entry. It holds one `says`:

```probata
term basket {
  says "The items a buyer has chosen and not paid for yet.";
}
```

`probata view` collects the terms of a component into a glossary view.

## Kinds and shapes

A `kind` is a closed list of values, one per fact. A `shape` is a record of typed fields. Both are
named like types, starting with a capital letter (`Shipping`, `Parcel`). The values of a kind are
kebab-case (`post`, `iphone-16`), and `none`, `true` and `false` cannot be values: they are
literals.

```probata
kind Carrier {
  post;
  courier;
}

shape Parcel {
  weight: Decimal;
  carrier: Carrier = post;
  tracked: Bool = false;
}
```

A field is `name: Type;` or `name: Type = default;`. The built-in types are `Text`, `Int`,
`Decimal`, `Bool`, `Size`, `Duration`, `Percent` and `Time`; `[T]` is a list of `T`, `T?` is `T` or
`none`, and any kind or shape is a type too. Defaults are checked against the type: `= post` must
be a value of `Carrier`, `= 15s` must be a duration, and so on. Units are glued to their number:
`1.5GB`, `0.5GiB`, `15s`, `20min`, `10%`, `09:58`. There is no expression language: values are
literals.

## Depending on other components

Kinds, shapes and rules are shared across components by qualifying them with the component,
`component/Kind`. The shop keeps its languages and themes in a common `app` component:

```probata
component app;

kind Lang {
  es;
  it;
  pt;
}

kind Theme {
  light;
  dark;
}
```

A component that cites another one says so first, with `depends on`:

```probata
component checkout;

depends on app;

rule summary-in-every-language {
  says "The checkout summary is translated into every language the app ships.";
  judged by person;
  across app/Lang;
  criteria {
    "No label of the summary is left in the source language.";
  }
}
```

Without `depends on app;`, citing `app/Lang` is an error (`P091`) that says which line to add. A
`depends on` that names no component is `P092`, one declared twice or on the component itself is
`P090`, and one that nothing cites is warning `W106`. Dependencies are the map of who relies on
whom: the top of a file tells you what else to read.

## Decisions with cases

When a rule chooses between outcomes, list the choices as **cases**. The rule names the kind whose
values are the possible outcomes with `decides`, and every case ends in one of those values:

```probata
kind Shipping {
  charge;
  free;
}

rule shipping-price {
  does "charge shipping by the parcel's weight and the basket's total";
  because "heavy parcels cost the carrier more, and free shipping over 50 € lifts the basket";
  decides Shipping;
  case heavy {
    when "the parcel weighs over 30 kg";
    charge "12 €";
  }
  case free-over-50 {
    when "the basket is over 50 €";
    free;
  }
  otherwise charge "4.99 €";
}
```

How it reads:

- Each `case` has an ID (`heavy`), one trigger and one outcome. The outcome is a value of the
  `decides` kind, alone (`free;`) or followed by its exact text (`charge "12 €";`).
- The **first case that matches wins**, so order matters: a heavy parcel in a 60 € basket pays
  12 €. A `case` written after `otherwise` could never apply, and is an error.
- `otherwise` says what happens when no case matches. Leaving it out is allowed but gives warning
  `W102`.
- Using a verb that is not a value of the kind is an error (`P083`), and so is having cases without
  `decides` (`P080`). An editor using `probata lsp` completes the verbs from the kind.

Probata does not run the verbs; they are names your code and tests agree on. A login lockout can
use a `Verdict` kind with `refuse` and `allow`, and its refusal message is exact text:

```probata
component login;

kind Verdict {
  refuse;
  allow;
}

rule lock-after-failed-attempts {
  does "refuse to sign in an account that failed five times in a row, for 15 minutes";
  does "tell the user when they can try again";
  because "guessing a password must take longer than it is worth";
  decides Verdict;
  case locked {
    when "the account failed five sign-ins in a row in the last 15 minutes";
    refuse "Too many attempts. Try again in 15 minutes.";
  }
  otherwise allow;
}
```

A case has its own reference, `component/rule/case`, here `login/lock-after-failed-attempts/locked`.
`probata view` turns a rule with cases into a decision table.

## Examples

An `example` pins a rule down with one concrete situation. It holds `given` facts (the state or
the inputs), an optional `on` (the action), and at least one `expect` (the result). Each `given`
and `expect` is either prose or a typed value `name: Type = value`:

```probata
rule card-fee {
  when "the buyer pays by card";
  does "add a fee of 2% of the basket, never under 0.30 €";
  example never-under-the-floor {
    given rate: Percent = 2%;
    given "a basket of 10 €";
    expect fee: Decimal = 0.30;
  }
}
```

```probata
rule hold-the-items {
  while "the buyer is on the payment screen";
  does "keep the items reserved for them";
  example timeout {
    given hold: Duration = 15min;
    given items: [Text] = ["lamp", "rug"];
    on "the buyer leaves the screen open for 20 minutes";
    expect "the items go back on sale";
  }
}
```

Typed values are checked like shape defaults: `2%` must be a `Percent`, `15min` a `Duration`,
`14:00` a `Time`, and a `Text` value must be quoted.

When the literal says its type, leave the type out and write `name = value`:

```probata
rule share-link-expires {
  does "let a share link open the item for 15 minutes";
  example opened-late {
    given link = "https://shop.example/r/42";
    given ttl = 15s;
    given opened-at = 09:58;
    given tags = ["lamp", "rug"];
    expect works = false;
  }
}
```

A quoted string is `Text`, `1GB` a `Size`, `15s` a `Duration`, `10%` a `Percent`, `09:58` a
`Time`, `true` or `false` a `Bool`, a whole number an `Int` and `2.5` a `Decimal`; a list whose
items share one type `T` is `[T]`. A bare word is a kind value, and the word alone does not say
which kind: write `verdict: Verdict = refuse;`. A value whose type cannot be inferred is error
`P042`.

**When to write one.** Add an example when the rule's words leave room for two readings: a floor
or a boundary (`never under 0.30 €`: what does a 10 € basket pay?), the order of cases (a heavy
parcel in a basket over 50 €), a computation that is easy to get wrong (a refund that returns
shipping for one parcel of an order but not the other). Each example has an ID inside the rule, so a test can cite
it as `component/rule/example`.

**When not to.** Do not restate the rule with numbers when the numbers add nothing, and do not use
examples as a list of test cases: the tests live with the code and cite the rule. Most rules in the
examples have no example at all. If you need many examples to say what a rule means, the rule
text is probably too vague; rewrite it first.

## State machines

A `machine` lists its states and one line per transition:

A parcel tracker:

```probata
component parcel-tracking;

machine Delivery {
  states registered*, in-transit, out-for-delivery, delivered!, returned!, lost!;  # * initial, ! final
  pick-up: registered -> in-transit;
  load: in-transit -> out-for-delivery;
  attempt: out-for-delivery -> delivered [someone signs for the parcel];
  attempt: out-for-delivery -> in-transit [nobody is home];
  give-up: in-transit -> returned;
  lose: registered | in-transit | out-for-delivery -> lost;
}
```

- `*` marks an initial state (at least one is required) and `!` a final one (no transitions may
  leave it). A state can be both: in `states pending*, empty*!, done!;` the machine may start
  already done, in `empty`.
- A transition is `event: from -> to;`. Several sources are separated by `|`.
- The text in `[ ]` is a guard **label**: it tells two transitions of the same event apart and is
  never evaluated.
- The same event from the same state with the same guard twice is an error. A state that cannot be
  reached from an initial state, or a non-final state with no way out, gives a warning.

The machine name is a type name (`Delivery`); states and events are kebab-case. `probata view` gives a
state-machine view with one edge per source state.

The shop's `checkout` component has a smaller one, the life of an order:

```probata
machine Order {
  states placed*, paid, shipped, delivered!, cancelled!;
  pay: placed -> paid;
  ship: paid -> shipped;
  deliver: shipped -> delivered;
  cancel: placed | paid -> cancelled [the buyer or the seller cancels before shipping];
}
```

A test cites a transition by its event, `component/Machine/event`, like a rule. The shop's order
test cites one:

```rust
// spec: checkout/Order/pay
#[test]
fn paying_moves_a_placed_order_to_paid() {
    assert_eq!(Order::placed().pay().state(), "paid");
}
```

An event with several transitions under different guards cannot be cited:
`parcel-tracking/Delivery/attempt` would not say which of its two transitions the test proves, and `coverage` reports it. Give each
transition its own event name when tests need to tell them apart.

## Judgement: capture, video, agent or person

Some rules are proven by looking, not by asserting: a screen shows the right total, a camera reads a
QR code, a message reads politely. Such a rule says who judges it and against what:

```probata
rule summary-shows-total {
  says "The checkout summary shows the total with shipping before paying.";
  judged by capture;
  evidence docs/captures/summary/*.png;
  across app/Lang;
  across app/Theme: light;
  criteria {
    "The total includes shipping and matches the sum of its lines.";
  }
}
```

- `judged by capture;`, `judged by video;`, `judged by agent;` or `judged by person;`.
- `criteria { "…"; }` lists what the judge checks, one quoted text per line. It is required.
- `evidence <path or glob>;` names what the judge looks at: captures, videos, or the code and docs
  an agent reads. It is required for `capture`, `video` and `agent`, optional for `person`. You
  may list several.
- `across Kind;` multiplies the evidence by every value of a kind; `across Kind: a | b;` by a
  subset. Write one `across` per dimension. Here the matrix is every `app/Lang` (es, it, pt) times
  `light`, so the view reports 3 expected captures.

`judged by person` covers checks that only a human can do, such as a weekly manual pass or a
physical device:

```probata
rule card-reader-accepts-qr {
  says "The camera reads the order's QR code at the pickup point.";
  judged by person;
  criteria {
    "A printed QR code and one on another phone's screen both open the order.";
  }
}
```

`judged by agent` hands the reading to an automated agent, which reads the files its `evidence`
matches; its judgement rests on exactly those files (see [Verifying rules](#verifying-rules)):

```probata
rule refund-messages-are-polite {
  does "answer every refund request with a message that thanks the buyer and says when the money arrives";
  judged by agent;
  evidence src/checkout/refund_messages.rs;
  criteria {
    "Every refund message thanks the buyer.";
    "Every refund message says in how many days the money arrives.";
  }
}
```

Evidence, criteria or `across` without `judged by` give warning `W103`: nothing would judge them.

## Linking code and tests with `spec:` marks

Code, tests and flows say which rule they implement or prove with a comment that starts with
`spec:`, in whatever comment syntax the file uses:

```rust
// spec: checkout/shipping-price
pub fn shipping_price(weight_kg: f64, basket_eur: f64) -> f64 {
    // spec: checkout/shipping-price/heavy
    if weight_kg > 30.0 {
        return 12.0;
    }
    // spec: checkout/shipping-price/free-over-50
    if basket_eur > 50.0 {
        return 0.0;
    }
    4.99
}
```

```yaml
appId: com.example.shop
# spec: checkout/buyer-completes-purchase
---
- launchApp
- tapOn: "Ongoing purchases"
```

A mark names a rule (`component/rule`), one of its cases or examples (`component/rule/case`), or
a transition (`component/Machine/event`). It must come right after the comment opener (`//`,
`//!`, `///`, `#`, `--`, `/*`, `*`, `<!--` or `;`): `// spec: a/b` is a mark, `// TODO spec: a/b`
is not, and neither is `spec:` inside a string or after a `#!` shebang. A mark that names
something that does not exist is reported by `coverage` (the shop's `tests/shipping_test.rs` cites
`checkout/shiping-price/…` and `tests/order_test.rs` cites `checkout/Order/refund` on purpose). A
mark with characters no reference has, such as `spec: checkout/shipping_price`, is reported as
warning `C008` instead of being cut short.

There are no selectors in the spec: the artifact declares what it proves, from the inside. The one
exception is evidence that cannot hold a comment, such as a recorded image; an extension finds it
by name (next section).

## Extensions

A project teaches Probata about its own kinds of test with an **extension**: a typed fact that
rules can state, and where the evidence of that fact lives. The shop keeps its snapshot-test
extension in a `testing` component:

```probata
component testing;

extension snapshot-testing {
  says "A snapshot test: the reference images it recorded are the rule's evidence.";
  fact snapshot {
    test: Text;
    name: Text?;
  }
  evidence "**/__Snapshots__/{test}/{name}.*.png";
}
```

- `fact <name> { … }` declares a fact with typed fields, written like shape fields; `T?` makes a
  field optional. The name cannot be one of the core rule facts (`does`, `case`, `evidence`…).
- `evidence "…";` is a path pattern (the globs of `owns`) where `{field}` stands for the value of
  that field in each use. A field the use leaves out matches anything.

A component that wants the fact declares `uses`, then states the fact inside a rule as
`name field: value, field: value;`:

```probata
component checkout;

depends on testing;
uses testing/snapshot-testing;

rule summary-shows-total {
  says "The checkout summary shows the total with shipping before paying.";
  snapshot test: "SummaryViewTests", name: "testTotalIncludesShipping";
}
```

`check` validates every use like a core fact: the fact must come from an extension the component
uses (`P101`), every field must exist and fit its type, and every required field must be given
(`P102`). An extension declared in another component is used as `uses component/extension;` and
needs `depends on` like any other citation; a local one is just `uses extension;`. `coverage`
fills each pattern with the use's values, links every versioned file that matches to the rule, and
reports a use whose pattern finds nothing (`C007`), so a renamed test never goes unnoticed.

The repository's `extensions/` folder holds generic extensions (snapshot images, UI flows, golden
files) to copy into a project and adjust; see its README.

## Ownership and the deletion test

A component says which code it answers for with `owns`:

```probata
component checkout;

owns src/checkout/;
owns not src/checkout/generated/;
exempt src/checkout/generated/ because "generated from the API schema";
```

- `owns` takes an exact file, a folder ending in `/` (everything under it), or a glob where `*`
  stays inside one folder and `**` crosses folders.
- `owns not` carves an exception out of the component's own `owns`.
- `exempt <path> because "…";` takes files out of the deletion test entirely (generated or vendored
  code, docs, configuration), always with a reason. The report lists exempt files with their
  reason, so nothing is hidden silently.
- Paths are relative to the root that `coverage` measures, with `/`, and without `.` or `..`.

The **deletion test** asks: if this code were deleted, which spec would say something is missing?
`probata coverage` sorts every file git tracks under the root into three groups: files that cite a
rule (with a mark, or as evidence an extension found), files a component owns but that cite no
rule, and files no spec answers for at all.

```sh
probata coverage --root examples/shop
```

```text
Coverage of examples/shop (12 versioned files)

Rules
  checkout/shipping-price            2 artifacts   [heavy ✓, free-over-50 ✓]
  checkout/buyer-completes-purchase  1 artifact
  checkout/refund-window             — no artifact cites it
  checkout/summary-shows-total       1 artifact

Machines (transitions cited by event)
  checkout/Order   [pay ✓, ship ·, deliver ·, cancel ·]

Deletion test (versioned files, without specs)
  cites a rule             4 files     46 lines
  owned, no rule cited      1 file     13 lines   src/checkout/SummaryView.swift
  no spec at all            1 file     11 lines   src/legacy/coupons.rs
  → 16% of the lines have no spec (11 of 70)

Exempt (left out of the test)
  BUILD.bazel  — build configuration
  src/checkout/generated/api.rs  — generated from the API schema

examples/shop/specs/checkout.probata:48: error[C007]: `snapshot` in `checkout/refund-window` expects evidence at `**/__Snapshots__/RefundTests/*.*.png`, and no versioned file matches
tests/order_test.rs:9: error[C003]: `checkout/Order/refund`: machine `checkout/Order` has no event `refund` (events: cancel, deliver, pay, ship)
tests/shipping_test.rs:9: error[C003]: `checkout/shiping-price/free-over-50`: component `checkout` has no rule `shiping-price`
```

Reading it: `refund-window` is a rule nobody proves yet, and its snapshot test has no recorded
image. `summary-shows-total` is cited by the image its snapshot test recorded, found by the
extension. Of the order machine, only `pay` has a test. `SummaryView.swift` belongs to `checkout`
but cites no rule. `coupons.rs` is code no spec answers for: either it needs a spec or it can go.
The errors make the command fail; a `C008` warning alone would not.

Only files git tracks count, so the result is the same on every machine. A file can belong to one
component only; an `owns` that matches nothing, a file owned by two components, or a file both
owned and exempt are errors.

## Verifying rules

A spec says what must hold; the **ledger** says what verified it. Nobody types "pass": a test's
pass is written only when its runner says it passed, and a judgement rests on fingerprints of what
was read. A rule proven by tests needs two things: every test file that cites it passed, and a
validator judged that those tests really check it (an **adequate** judgement). A judged rule needs
a **judged** judgement resting on its evidence.

### Tests and runners

There is no list of tests in a spec. A test is a file that cites a rule with a `spec:` mark, and an
extension with a **runner** knows how to run it. The shop's `testing` component declares one for
the Rust tests Bazel builds:

```probata
component testing;

extension bazel-tests {
  says "Tests that Bazel runs: a test file's target is found with bazel query and run with bazel test.";
  runner bazel;
  runs "tests/**/*.rs";
  command "bazelisk";
  timeout 10min;
}
```

and `checkout` uses it, like any other extension:

```probata
component checkout;

depends on testing;
uses testing/bazel-tests;
```

- `runner bazel;` or `runner mav;` says how the files run. A `bazel` runner asks `bazel query`
  for the file's label, then for the test targets of its package that depend on it
  (`tests(rdeps(<package>/..., <label>))`), and runs each with `bazel test`; a result Bazel has
  cached answers at once. A `mav` runner runs the file as a flow: `mav run <flow>`.
- `runs "…";` is required: which files are this runner's tests, as a glob like those of `owns`.
  Production code and evidence that cite a rule are not tests, so `shipping.rs`, which cites
  `shipping-price`, never runs.
- `command "…" "…";` is the program and its leading arguments, each quoted: `bazelisk` or `mav` by
  default, `command "mise" "exec" "--" "bazelisk";` when the tool comes from somewhere else.
- `param <name> "…" "…";` (mav only) gives a flow parameter the output of a command, run before the
  flow: `param udid "scripts/booted-simulator.sh";` passes `--param=udid=<its output>`.
- `timeout` is a duration in `s`, `min` or `h`, an hour by default. At the limit the run and every
  process it started are killed, and the test fails.

A mistake in a runner is error `P104`. A UI flow that asserts is a test like any other: a `mav`
runner runs it, and its exit code is the verdict.

### One round of validation

`probata validate` lists every item that is not valid at the current fingerprints, and never runs
anything:

```sh
probata validate --root examples/shop
```

```text
test     missing tests/shipping_test.rs
                 runner bazel
adequate missing checkout/shipping-price
                 examples/shop/specs/checkout.probata:18
                 tests/shipping_test.rs
judged   missing checkout/summary-shows-total
                 examples/shop/specs/checkout.probata:52
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.1.png

pending: 1 tests to run (probata verify), 1 adequate and 1 judged to judge (probata judge)
```

Each item has a kind, a state and what to read:

- `test`: a test file with no pass at its current fingerprint. `probata verify` runs it.
- `adequate`: a rule whose tests nobody has judged to really check it. Read the rule and its tests.
- `judged`: a judged rule waiting for its judgement. Read the rule and its evidence.

The state is `missing` (never recorded), `stale` (recorded, but something it rested on changed) or
`unmet` (judged, and it did not hold). `validate` exits `0` when the list is empty, `1` when something is
pending and `2` when the specs or the ledger cannot be read; `--json` prints the same items as data.

### Running the tests

```sh
probata verify --root examples/shop
```

```text
▶ bazelisk test //examples/shop:shipping_test
✓ tests/shipping_test.rs  //examples/shop:shipping_test passed
```

`verify` runs every test file that has no pass at its current **fingerprint** through its runner,
and writes a pass to the ledger for each one that passes. The fingerprint covers the test file,
the code its component owns, and the meaning of the component's rules the file cites. Run it again
with nothing changed and nothing runs:

```text
nothing to run: every test that cites a rule passed at its current fingerprint (or no extension runs them)
```

`--all` runs every test, even those that already passed. The output of each run goes to
`.probata/runs/`, which `verify` keeps out of git. A test that fails or runs out of time writes
nothing, prints the end of its log, and makes `verify` exit `1`. If its files change while it
runs, a test that passed writes nothing either: the pass would claim code it never saw.

### Judging

A passing test proves a rule only if it really checks it. A validator reads the rule and every
test that cites it, and records whether a broken rule would make one of them fail:

```sh
probata judge checkout/shipping-price met --kind adequate --root examples/shop \
  --reasoning "shipping_test.rs checks the heavy case (31 kg pays 12); the free-over-50 test cites a misspelled rule" \
  --nearest-wrong "charging 4.99 for a basket over 50 € would pass: no valid test cites free-over-50"
```

```text
judged checkout/shipping-price adequate met: examples/shop/.probata/ledger/checkout/adequate/shipping-price.json
```

- The verdict is `met` or `unmet`. An `unmet` makes the rule **failed** until it is judged again.
- `--kind adequate` needs `--nearest-wrong`: the closest broken behaviour the tests would still
  accept. Naming it is what keeps the judgement honest.
- `--kind judged` is for rules with `judged by`, and rests on the versioned files the rule's
  `evidence` matches. Without them it is refused: a `capture` needs an image (`png`, `jpg`,
  `jpeg`, `webp`), a `video` a video (`mov`, `mp4`, `webm`), and an `agent` at least one file.
  Only a `person` may judge with no evidence.
- The fingerprint goes to the ledger; the reasoning goes to `.probata/runs/judgements.jsonl`,
  which stays out of git.

The shop's `summary-shows-total` points its `evidence` at the image its snapshot test recorded,
`tests/__Snapshots__/SummaryViewTests/*.png`, so whoever judges it looks at exactly what the test
produced:

(The shop's image is a placeholder; in a real project you open it before you judge.)

```sh
probata judge checkout/summary-shows-total met --kind judged --root examples/shop \
  --reasoning "the summary capture shows 54.99 €, the sum of its lines with shipping"
```

```text
judged checkout/summary-shows-total judged met: examples/shop/.probata/ledger/checkout/judged/summary-shows-total.json
```

With every item resolved, the round is closed:

```text
clean: every test passed and every judgement holds at the current fingerprints
```

### Who validates

Validation is worth something only when it is done by someone who did not write the work. The
skill `skills/probata-validation/SKILL.md` tells an agent how to run a round: list it, run the
tests, judge each item after reading what it lists, never edit code, specs or the ledger while
validating, and hand it back to someone else when it wrote the change itself. Probata does not
check who judged; the skill asks for it.

### Reading the status

```sh
probata status --root examples/shop
```

```text
· checkout/buyer-completes-purchase  not verified (no runner) — tests/maestro/buyer_completes_purchase.yaml cites it, but no extension this component uses runs it
· checkout/refund-window             not verified — no test cites it and it is not judged
✓ checkout/shipping-price            passed (shipping_test.rs, adequate)
✓ checkout/summary-shows-total       passed (judged by capture)

4 rules: 2 passed, 0 failed, 0 stale, 2 not verified
```

Each rule gets one state, with what verifies it in brackets and the reason after the dash:

- **passed** `✓`: every test file that cites it passed at its current fingerprint and its tests
  were judged adequate, or, when it is judged, it was judged `met` at its current fingerprint.
- **failed** `✗`: it was judged `unmet`.
- **stale** `⟳`: it passed once, but something it rested on has changed since.
- **not verified** `·`: a test has never passed or was never judged adequate, a file cites it but
  no runner runs that file, nothing cites it, or it waits for a judgement.

A rule takes the worst state of its parts. Here, the Maestro flow cites `buyer-completes-purchase`
but no extension the component uses runs it, and nothing proves `refund-window`.

`status` exits `1` when a rule failed, and with `--strict` when any rule has not passed; `--json`
prints the same rows as data.

### Staleness

Change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs`, the code `checkout` owns:

```sh
probata validate --root examples/shop
```

```text
test     stale   tests/shipping_test.rs
                 runner bazel

pending: 1 tests to run (probata verify), 0 adequate and 0 judged to judge (probata judge)
```

The pass belongs to the old fingerprint, so it no longer counts. `probata verify` runs the test
again; it fails, nothing is written, and the item stays until the code is fixed:

```text
▶ bazelisk test //examples/shop:shipping_test
✗ tests/shipping_test.rs  //examples/shop:shipping_test failed (exit status: 3) after 1s; log examples/shop/.probata/runs/examples_shop_shipping_test.log
…the last 12 lines of the log…
```

Put `12.0` back and the round is clean again without running anything, because the ledger still
holds the pass of that fingerprint.

Validation is **incremental**. Fingerprints are per test file and per rule, and each covers only
what that item rests on:

- a test file's pass: the file, the code its component owns, and the meaning of the rules of that
  component it cites;
- an adequate judgement: the rule's meaning and every test file that cites it;
- a judged judgement: the rule's meaning and every versioned file its `evidence` matches.

So a change re-opens only the items that rest on it. Above, the code changed but neither the rule
nor its test did: the test must run again, and the adequate judgement still holds. Changing one
component re-opens only that component's items; everything else stays valid. Moving a rule or
reformatting its file changes nothing, because a rule's meaning is its model without positions.
Nothing stays green by inertia.

### The ledger and merges

The ledger is a few small files under `.probata/ledger/`, committed with the code:

```text
.probata/ledger/checkout/tests/tests__shipping_test.rs.json    {"format":1,"passes":["…", …]}
.probata/ledger/checkout/adequate/shipping-price.json          {"format":1,"entries":[{"fingerprint", "verdict", "evidence"}]}
.probata/ledger/checkout/judged/summary-shows-total.json       {"format":1,"entries":[{"fingerprint", "verdict", "evidence"}]}
```

A test file's passes are stored under its path with `/` written as `__`. The files hold
fingerprints only: no dates, no names, no free text. Who ran what, and when, is in the commit.
Each file keeps its last 8 fingerprints, newest first, so two branches that verify in parallel add
to each other instead of overwriting.

When two branches both touch the same ledger file, git needs Probata to join them. Register the
merge driver **once per clone**:

```sh
probata register-merge-driver
```

It records the driver in the clone's git configuration and adds
`.probata/ledger/** merge=probata-ledger` to `.gitattributes`; commit that file. From then on,
`git merge` joins ledger files itself: the newest of each side in turn, each fingerprint once,
and, when the same fingerprint was judged both ways, `unmet` wins. A side that is not a ledger file
Probata can read is not joined, and git reports the conflict.

A merge done on GitHub does not run git merge drivers. When you update a pull request branch, do
it locally (merge or rebase) so the driver joins the ledger.

## In the editor

`probata lsp` is a language server for any LSP editor; `editors/vscode/` holds the VS Code
extension. It re-checks the whole workspace as you type, so its diagnostics are those of `check`.
It formats on save, completes keywords per block, the verbs of a rule's `decides` kind, kinds and
their values, types, machine states, judges, components after `depends on`, extensions after
`uses`, the facts and fields of the extensions a component uses, and anything a `[[` can name. It
shows a hover and goes to the definition of terms, kinds, shapes, rules, machines, states, cases,
examples and transitions.

If a repository holds several independent sets of specs (like this one, with `examples/shop` and
`extensions`), list them in the `probata.roots` setting, relative to the workspace, so each is
checked on its own:

```json
{ "probata.roots": ["examples/shop", "extensions"] }
```

## The everyday workflow

```sh
probata check specs                 # parse, lint, types; exits 1 on any error
probata fmt specs                   # rewrite in the canonical layout
probata fmt --check specs           # in CI: exits 1 if a file is not canonical
probata view specs --ref checkout   # the views as JSON, for a client to draw
probata coverage --root .           # who cites which rule, and the deletion test
probata validate --root .           # what is not valid: tests to run, rules to judge
probata verify --root .             # run the tests whose pass is missing or stale
probata judge c/rule met --kind adequate --reasoning "…" --nearest-wrong "…"
probata status --root .             # what passed, failed, went stale or is not verified
```

- Run `check` while you write. Warnings (`W…`) do not fail the command; errors (`P…`) do.
- Run `fmt` before committing. The layout has no options: two-space indent, one fact per line,
  every block unfolded even when it holds one fact, no aligned columns. Comments are kept.
- Before a pull request whose specs or code changed, have someone who did not write it run a
  round (`validate`, `verify`, `judge`; the skill `skills/probata-validation/SKILL.md` guides an
  agent through it), and commit `.probata/ledger/` with the code it verified.
- `view`, `coverage`, `validate`, `verify`, `judge` and `status` refuse to run while `check` finds
  errors.
- In this repository, `bazelisk test //...` runs the unit tests and checks that the example
  passes `check` and `fmt --check`.

To see the views drawn, write them to a file and drop it on `renderers/web/index.html`:

```sh
probata view examples/shop > /tmp/views.json
open -a "Google Chrome" renderers/web/index.html
```

What Probata leaves to others: which tests are flaky or quarantined, and which run as smoke or
nightly, is the runner's business. Specs have no risk levels or tiers.

Next: the [reference](reference.md) lists every construct, literal, command, file format and
diagnostic.
