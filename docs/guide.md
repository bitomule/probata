# Writing your first Probata specs

This guide walks you through Probata from an empty folder to a checked and measured set of specs.
It builds on the example in the repository, a small shop (`examples/shop/`), and on a few small
examples written for it: a basket and a parcel tracker. Every snippet here passes `probata check`,
and every command output is what the tool printed when the guide was written.

For the exact rules of each file, every diagnostic and the JSON shapes, see the
[reference](reference.md).

## What Probata is

Probata is a spec engine. A spec says what a part of your system does, as a list of **rules**,
written as Gherkin scenarios. Each rule says when it applies, what must then happen and, when tests
are not what proves it, what does, so that whoever changes the code later knows what the behaviour protects.

Four ideas shape everything else:

- **Specs are not tests.** A rule states a behaviour; tests, flows and code prove it. They point at
  the rule they prove with a `spec:` comment, and Probata tells you which rules nobody proves.
- **Everything is deterministic.** IDs, references and state machines are checked. The same files
  give the same answer on every machine.
- **Every construct earns its place.** A test cites it, a check analyses it, or a reviewer reads
  it. What none of them would use, Probata rejects or warns about: a spec holds nothing that only
  restates the code.
- **Probata never draws.** It reads the specs, checks them, measures coverage, runs the tests that
  cite a rule and keeps what verified each rule, and it hands the model's views (rules, state
  machines, glossaries) out as JSON. Drawing them is the job of a client; a demo web renderer
  lives in `renderers/web/`.

Specs live in the repository of the implementation they describe. If two apps implement the same
feature, each repository has its own specs.

## Running the tool

Build Probata from the repository root with Cargo, and run the binary it produces:

```sh
cargo build
./target/debug/probata check examples/shop
```

```text
4 files, 1 components: 5 rules, 1 machines, 0 terms — 0 errors, 0 warnings
```

The install script at the root of the repository, `./install.sh`, builds with Bazel, runs the tests
and puts the `probata` binary on your `PATH` (in `~/.local/bin`). You can also run it through Bazel
without installing it, as `bazelisk run //:probata -- check examples/shop`; under `bazel run`,
paths are resolved from the directory where you typed the command. The rest of this guide calls the
installed `probata`.

`check` prints one line per problem, as `file:line:col: error[CODE]: message`, then a summary like
the one above. The repository ships one example, `examples/shop/`.

## The files of a spec

Probata reads four kinds of file, all under the specs folder (`specs/` when the project has one,
otherwise the whole project):

| File | Holds |
|---|---|
| `<name>.feature` | One component, as Gherkin: its rules, with a tag where tests are not what proves them. |
| `probata.toml` | The settings of what runs the tests and of the judgments. It may be empty. |
| `<name>.toml`, beside `<name>.feature` | What Gherkin has no place for: the component's dependencies, exempt files, terms, boundaries and state machines. |
| `adr/<id>.md` | One architecture decision record. |

The shop's specs are `examples/shop/specs/checkout.feature`, `checkout.toml`, `probata.toml` and
`adr/hold-payments.md`. The sections below write them step by step.

## A first component

A component is a `Feature`. Its ID is the slug of its title. Create `specs/checkout.feature`:

```gherkin
Feature: Checkout

  Scenario: Refund window
    When the buyer asks for a refund within 48 hours of delivery
    Then the refund is granted
```

and, next to it, an empty `specs/probata.toml`, which marks the folder as a project's specs.

A few things to notice:

- `Feature: Checkout` is the component `checkout`. IDs are kebab-case: lowercase ASCII letters,
  digits and single dashes, starting with a letter.
- A `Scenario` is a rule. It has no ID of its own: its title is the rule, and its ID is the title's
  slug, here `refund-window`. Its full reference is `checkout/refund-window`.
- The `When` step is the rule's `when`, the `Then` step its `then`.
- A scenario with no tag is proved by tests, which the installed extension runs. Nothing has to be
  installed yet: a project can write its rules first and say how to run them later. Tags such as
  `@wip` are not Probata's.
- `#` starts a comment in Gherkin and in TOML. Comments are not part of the model.

A component can be split across several files: every feature with the same title adds to the same
component, so a large component can keep, say, its pricing rules in one file and its refunds in
another (see [Splitting a feature](#splitting-a-feature)). IDs are unique across all the files of a
component.

Run `probata check` on the folder and you get `0 errors`. A file that is not Gherkin is `G001`; the
other codes of the Gherkin, TOML and Markdown files are listed in the [reference](reference.md).

## Rules

The rule is the unit of a spec. A scenario holds:

| Where | What it says |
|---|---|
| `When` steps | The condition: the event, state or situation the rule covers. |
| `Then` steps | What must happen. |
| tags | Optional. What proves it when tests alone do not: `@agent`, `@person`, `@capture`, `@video` or `@manual`; and, with several extensions, the one that runs its tests, as `@bazel`. |
| `Given` steps | Optional. What is already true. |
| `Rests on:` | Optional. The decisions behind the rule (see [Decisions](#decisions)). |

A shop's basket, with one rule per behaviour (`specs/basket.feature`):

```gherkin
Feature: Basket

  Scenario: Reserve on add
    When the buyer adds an item to the basket
    Then one unit of the item's stock is held for 30 minutes, so two buyers do not both pay for the last unit

  Scenario: Release when expired
    When a hold is older than 30 minutes
    Then the unit goes back on sale

  @manual
  Scenario: Stock left is visible
    When an item is in the basket
    Then the basket shows how many units are left next to it
```

`@manual` is for what a person checks by hand: Probata shows a reminder and never records a pass for
it. The other two rules are proved by tests: a test cites the rule, and the installed extension runs it
(see [What runs the tests](#what-runs-the-tests)).

A lesson learned is also a rule: write what the system does now, and put the incident in the
decision it rests on. A property that always holds is a rule too, so a property-based test can cite
it by name. An end-to-end journey is a rule; the flow cites it like any other test. There is no
separate "journey" or "flow" construct.

### Givens, tables and examples

`Given` steps say what is already true, in order. A data table after a step belongs to that step:

```gherkin
  Scenario: Total of a basket
    Given a basket with
      | item  | price |
      | lamp  | 20    |
      | chair | 35    |
    When the buyer opens the basket
    Then the total is 55 €
```

A `Scenario Outline` with an `Examples` table is one rule that holds several cases; its table is the
rule's `examples`:

```gherkin
  Scenario Outline: Parcel price by weight
    Given a parcel of <kg> kg
    When the parcel is priced
    Then shipping costs <price> €

    Examples:
      | kg | price |
      | 5  | 4.99  |
      | 31 | 12    |
```

Steps go in the order `Given`, `When`, `Then` (`G003` otherwise). One `When` or `Then` step is the
text of that part of the rule; several are a list. The text of a table is part of the rule's
meaning, and Probata writes its cells with single spaces, so aligning the columns changes nothing.
A doc string is `G005`, and a second `Examples` table `G007`.

### Nested rules

A `Rule:` groups related behaviours under a heading, and the scenarios under it are its child rules.
The shop's shipping price (`specs/checkout.feature`):

```gherkin
  @bazel
  Rule: Shipping price
    When: a basket is checked out
    Then: shipping is charged by the parcel's weight and the basket's total

    Scenario: Heavy parcels
      When the parcel weighs more than 30 kg
      Then shipping costs 12 €

    Scenario: Free over 50
      When the basket is over 50 € and the parcel is not heavy
      Then shipping is free
```

Gherkin gives a `Rule` no steps, so its own contract is written as `When:` and `Then:` lines in its
description, with a colon. The tag above the `Rule` applies to the rule and is inherited by the
scenarios under it. A `Rule` with no `When:` and `Then:` is a plain heading: its children prove
it, and its tags only pass down. A `Background:` inside a `Rule` is the parent's `given`; a
`Background:` outside one is an error (`G004`), because there is no rule for it to belong to.

Gherkin puts a feature's own scenarios before its `Rule`s, so Probata reads them in that order.

A child is a rule of its own: its ID is its parent's followed by the slug of its own title,
`checkout/shipping-price/heavy-parcels`, and a test cites it by that ID. Two children with the
same title under different parents are different rules. Whoever validates a parent also reviews
that it and its direct children say what it promises (see [Judging](#judging-what-tests-cannot)).

### Stable IDs and renaming

Retitling a scenario changes its ID, and with it every mark that cites it. Two ways keep the
references working:

- Tag the scenario with `@id:<id>`. The tag is its ID in place of the slug of its title, so the
  title can change freely: `@id:refund-window` on `Scenario: Refund window` makes it
  `checkout/refund-window` whatever it is called later.
- Run `probata rename`. It gives a rule a new title or, after you move it in its spec, its new
  reference; it rewrites the marks and `[[references]]` to it and its children and moves their
  ledger files, so what passed stays passed:

```sh
probata rename checkout/shipping-price/heavy-parcels --title "Heavy parcel" --root examples/shop
```

```text
checkout/shipping-price/heavy-parcels -> checkout/shipping-price/heavy-parcel
  rewrote examples/shop/specs/checkout.feature
  rewrote src/checkout/shipping.rs
  rewrote tests/shipping_test.rs
```

A rename that would overwrite results already recorded is refused and writes nothing. (The output
above is from a scratch copy of the shop; the shop itself keeps its title.)

### Splitting a feature

A large component can be written as several features. Tag a `Feature` with
`@spec:<component>.<name>` and it is no longer a component of its own: it is the rule `<name>` of
that component, its scenarios are the rules under it, and its description may carry the `When:` and
`Then:` of the parent:

```gherkin
@spec:checkout.receipt @bazel
Feature: Receipt
  When: an order is paid
  Then: a receipt is shown

  Scenario: Receipt shows the total
    When an order is paid
    Then the receipt shows the total
```

Several features may name one component. A `Rule` inside such a feature is a second-level parent
(`checkout/receipt/<rule>/<scenario>`), so the nesting can go three levels deep.

### Text and references

Step text is plain text. Explanation can point at other parts of the spec with `[[reference]]`.
Here `[[Order/deliver]]` names the `deliver` event of the shop's `Order` machine (see
[State machines](#state-machines)):

```gherkin
  @bazel
  Scenario: Refund window
    When the buyer asks for a refund within 48 hours of delivery
    Then the refund is granted, because after [[Order/deliver]] the payment is still on its way to the seller
```

`check` resolves every `[[…]]` and reports one that names nothing (`P093`). A reference is written
from the current component: `rule`, `Machine/event`, a term or an ADR, or `component/…` for
another component's (which needs `depends`, below). `[[…]]` is read in the steps of a scenario, in
the `When:` and `Then:` of a `Rule` and in a term's `says`.

## Terms

A term is a glossary entry. It lives in the component's TOML file, `specs/basket.toml`, as a
`[term.<id>]` table with one `says`:

```toml
[term.basket]
says = "The items a buyer has chosen and not paid for yet."
```

`probata view` collects the terms of a component into a glossary view. A term earns its place when
the spec uses it: cite it as `[[basket]]` where a text means it, as in
`Then the [[basket]] is empty`. A term no `[[…]]` cites gives warning `W107`: say where it applies,
or drop it.

## Depending on other components

Rules, terms and ADRs are shared across components by qualifying them with the component,
`component/id`. A component that cites another one says so first, with `depends` in its TOML file.
A second component, `app`, with a term of its own (`specs/app/app.feature` and `app.toml`):

```gherkin
Feature: App

  @manual
  Scenario: Strings follow the language
    When the app starts
    Then every string is shown in the buyer's language
```

```toml
[term.localization]
says = "The strings the app shows, one set per language."
```

and `checkout` citing it:

```gherkin
  @manual
  Scenario: Summary in every language
    When the checkout summary is shown
    Then it uses the strings of [[app/localization]]
```

```toml
# specs/checkout.toml
depends = ["app"]
```

Without `depends = ["app"]`, citing `app/localization` is an error (`P091`) that names the component.
A `depends` entry that names no component is `P092`, one listed twice or on the component itself is
`P090`, and one that nothing cites is warning `W106`. Dependencies are the map of who relies on
whom: the top of a component's TOML file tells you what else to read.

## State machines

A machine lists its states and its transitions. It is a
`[machine.<Name>]` table in the component's TOML file. A parcel tracker
(`specs/parcel-tracking/parcel-tracking.toml`):

```toml
[machine.Delivery]
states = ["registered*", "in-transit", "out-for-delivery", "delivered!", "returned!", "lost!"]
transitions = [
  { event = "pick-up", from = "registered", to = "in-transit" },
  { event = "load", from = "in-transit", to = "out-for-delivery" },
  { event = "attempt", from = "out-for-delivery", to = "delivered", guard = "someone signs for the parcel" },
  { event = "attempt", from = "out-for-delivery", to = "in-transit", guard = "nobody is home" },
  { event = "give-up", from = "in-transit", to = "returned" },
  { event = "lose", from = ["registered", "in-transit", "out-for-delivery"], to = "lost" },
]
```

- Every event is a check that tests prove, as a rule is. With several extensions, `verify = ["bazel"]`
  says which one runs them, since a machine has no tags.
- `*` marks an initial state (at least one is required) and `!` a final one (no transitions may
  leave it). A state can be both: `"empty*!"` is a machine that may start already done.
- A transition is `{ event, from, to }`. Several sources are a list in `from`.
- `guard` is a **label**: it tells two transitions of the same event apart and is never evaluated.
- The same event from the same state with the same guard twice is an error. A state that cannot be
  reached from an initial state, or a non-final state with no way out, gives a warning.

The machine name is a type name (`Delivery`); states and events are kebab-case. The tables are read
in the order written. `probata view` gives a state-machine view with one edge per source state.

The shop's `checkout` component has a smaller one, the life of an order, in `specs/checkout.toml`:

```toml
exempt = ["BUILD.bazel"]

[machine.Order]
verify = ["bazel"]
states = ["placed*", "paid", "shipped", "delivered!", "cancelled!"]
transitions = [
  { event = "pay", from = "placed", to = "paid" },
  { event = "ship", from = "paid", to = "shipped" },
  { event = "deliver", from = "shipped", to = "delivered" },
  { event = "cancel", from = ["placed", "paid"], to = "cancelled", guard = "the buyer or the seller cancels before shipping" },
]
```

A test cites a transition by its event, `component/Machine/event`.
An event is a unit of verification of its own, like a rule: it needs a test that cites it, and a
validator judges whether those tests really check it. The shop's order test cites
one:

```rust
// spec: checkout/Order/pay
#[test]
fn paying_moves_a_placed_order_to_paid() {
    assert_eq!(Order::placed().pay().state(), "paid");
}
```

An event with several transitions under different guards cannot be cited:
`parcel-tracking/Delivery/attempt` would not say which of its two transitions the test proves, and
`coverage` reports it. Give each transition its own event name when tests need to tell them apart.

## Decisions

A rule often rests on a decision that was taken once and applies to several rules: why the shop
holds the payment, why a flow is checked on a device. An **architecture decision record** (ADR)
writes that decision down once, as a Markdown file in `adr/`. Its ID is the file's name,
`specs/adr/hold-payments.md`:

```markdown
---
title: Hold the buyer's payment until the item arrives
---
The shop holds the buyer's payment until the buyer confirms the item arrived as described: a buyer
pays a stranger only when someone else holds the money. Paying the seller at once and refunding
through a dispute was considered.
```

A scenario says which decisions it rests on with a `Rests on:` line, one decision per line, between
its title and its first step:

```gherkin
  @manual
  Scenario: Buyer completes purchase
    Rests on: hold-payments
    When the buyer confirms the item arrived as described
    Then the transaction closes and the held payment reaches the seller within one day
```

When several rules rest on the same decision, tag the `Feature` or the `Rule` with
`@decision:hold-payments` instead: a decision tag is inherited by the scenarios below it, like
every tag.

- `title` (in the front matter) is one line and the body is free text, Markdown if you like. Neither
  is searched for `[[…]]`. When several features share one `adr/` folder, the front matter also
  names its `component`.
- A decision of another component is `component/id` and needs `depends`.
- A decision is never edited once it is recorded. To change one, write a new ADR with
  `supersedes: hold-payments` in its front matter: the old one becomes `superseded`, keeps its text,
  and a rule that still rests on it gets a warning (`W110`) that names the ADR to rest on instead.
  `probata check --against HEAD` reports an ADR that was removed or edited since a revision
  (`P125`).
- The meaning of the decisions a rule rests on is part of what the rule means, so changing one
  reopens the rule's checks and judgments.

### Conventions

Some norms hold for every rule of a kind, not for one rule: here, every test of a rule that rests
on holding the payment must give the time instead of reading the clock, or it passes on some days
and fails on others. Write such a norm once, as a **convention**: a rule of the component that owns
the decision, with an `Applies to:` line that names it:

```gherkin
  @lint
  Rule: Tests of a held payment give the time
    Applies to: hold-payments
    When: a test proves a rule that rests on holding the buyer's payment
    Then: it gives the time as a value and never reads the system clock
```

The convention holds for every rule that rests on `hold-payments`, its **subjects**: here
`buyer-completes-purchase` and `refund-window`, and any rule that comes to rest on it later, in any
component that depends on this one. Nothing names a file: the subjects come from the specs, and
the files a check reads come from the marks, the tests that cite each subject (`spec:`) and its
code (`implements:`).

The convention is one check per subject, named
`checkout/tests-of-a-held-payment-give-the-time[lint]@checkout/refund-window`. The shop's `lint`
is a small runner of its own, `tools/fake-clock`, that receives each subject with the lines of its
test marks and its code, and fails the subject whose tests call `SystemTime::now()`. A test that
breaks the convention fails the check on its rule, and only that one; the rule keeps its own state.
A convention whose decision no rule rests on is a warning (`W117`) and cannot pass: it has nothing
to check. See [boundaries](boundaries.md#conventions) for how to write one.

Some conventions no script can check: whether a test proves the rule through the screen a buyer
sees, whether it names the amounts it compares. Tag such a convention
`@agent` and give it the criteria the judge checks:

```gherkin
  @agent
  Rule: Tests of a held payment say when the money moves
    Applies to: hold-payments
    Criteria: each test names the moment the payment is held and the moment it is released
    When: a test proves a rule that rests on holding the buyer's payment
    Then: it says when the money is held and when it reaches the seller
```

It is one judgment per subject. `probata validate` lists each as a `judgment` item on its
rule, with what the judge reads: the convention, the criteria, the subject, each test that cites
it and its code. The validator records one verdict per subject:

```sh
probata judge checkout/tests-of-a-held-payment-say-when-the-money-moves met \
  --method agent --by agent --on checkout/refund-window \
  --reasoning "both refund tests name the hold and the release"
```

The verdict rests on that subject's tests and code: changing them reopens the judgment on that
subject alone. A subject with no test and no code cannot be judged until it has one.

## What runs the tests

An **extension** does: `probata install extensions/bazel` puts the Bazel one in the project's
`extensions/bazel` folder, and from then on it finds the Bazel targets of each test file and runs
them. With one installed there is nothing else to say. Its settings, when it needs any, go in
`specs/probata.toml`, in a table with its name:

```toml
[runner.bazel]
timeout = "10min"
```

An executable of the project can run tests too. It is a `[runner.<name>]` with its `path`, and counts
as one more extension:

```toml
[runner.e2e]
path = "tools/e2e.sh"
```

With more than one, each rule says which runs its tests with a tag, `@bazel` or `@e2e`. Put it once on
the `Feature` and its rules inherit it. A rule that names none, or two, is an error (`P119`): when
two kinds of tests prove a behaviour, write two rules. The shop has two, `bazel` and its own `lint`,
so its rules carry a tag.

A runner speaks the [method protocol](method-protocol.md). Every key besides `path` is a setting:
`inputs` lists files whose changes re-open the checks, and `timeout` limits a run (`"90s"`,
`"10min"`, `"2h"`). A runner is trusted code and runs with your permissions: only run `validate` in
a checkout you trust, or `validate --list`, which runs nothing.

## Linking code and tests with `spec:` marks

A test says which rule it proves with a comment that starts with `spec:`,
in whatever comment syntax the file uses:

```rust
// spec: checkout/shipping-price/heavy-parcels
#[test]
fn heavy_parcel_costs_twelve() {
    assert_eq!(shipping_price(31.0, 10.0), 12.0);
}
```

A mark names a rule (`component/rule`) or a transition (`component/Machine/event`). It must come right after the comment opener (`//`, `//!`, `///`, `#`,
`--`, `/*`, `*`, `<!--` or `;`): `// spec: a/b` is a mark, `// TODO spec: a/b` is not, and
neither is `spec:` inside a string or after a `#!` shebang. The rule says what runs its
tests, so the mark never does: `spec: a/b [unit]`, the form before 0.11, is error `C015`. A mark that names
something that does not exist is reported by `coverage` (the shop's `tests/shipping_test.rs` cites
`checkout/shipping-price/fre-over-50` and `tests/order_test.rs` cites `checkout/Order/refund` on
purpose). A mark with characters no reference has, such as `spec: checkout/shipping_price`, is
reported as warning `C008` instead of being cut short.

In a Markdown file a `spec:` mark is a **citation**, not a test: it ties the section it sits in, or the
whole document when it comes before the first heading, to the rule. `coverage`, `context` and `graph`
show it apart from the tests. It proves nothing, it does not make the document part of the component
and editing the document reopens no test; it reopens the judgments of the rule, whose judge reads that
section.

```markdown
## Shipping
<!-- spec: checkout/shipping-price -->
A parcel over 30 kg costs a flat 12 €.
```

Production code says which rules it implements, on a line of its own:

```rust
// implements: checkout/shipping-price
pub fn shipping_price(weight_kg: f64, basket_eur: f64) -> f64 {
    // implements: checkout/shipping-price/heavy-parcels
    if weight_kg > 30.0 {
        return 12.0;
    }
    4.99
}
```

An implementation link names a component (all its rules) or a rule (it and its child rules). It
supplies no result: it tells `context` and `graph` which code a rule rests on. See
[implementation links](impact.md).

## Which code a rule rests on: `implements:`

Code is tied to a spec by a comment in the file itself, on its own line:

```rust
// implements: checkout
```

```rust
// implements: checkout/shipping-price
```

- `implements: <component>` covers all the rules of the component.
- `implements: <component>/<rule>` covers that rule and its child rules.
- A file belongs to the component named by its marks. Two components in one file is error `C002`, of
  `check` too. A file with no marks is no error: no owner is asked of it.

A check rests on the tests that cite the rule, the files that `implements:` the rule, its parent or
its component, the project's `global` files, the runner's `inputs` and `selectors`, and the boundary and contract of the
components it `depends` on. A component is verified as a whole: a change to one of those files
re-opens every test check of the component, not only those of the rule it names. A judgment of the
code with no implementing file is refused: "no code to read".

A file that cannot carry a comment (JSON, a lock file, a licence) cannot be tied to a rule. List it
with `exempt` in its component's TOML file:

```toml
exempt = ["BUILD.bazel"]
```

`exempt` takes a file, a folder ending in `/`, or a glob (`*` stays inside one folder, `**` crosses
folders) out of the deletion test. The report lists exempt files, so nothing is hidden silently.
Paths are relative to the root that `coverage` measures, with `/`, and without `.` or `..`.

## The deletion test

The **deletion test** asks: if this code were deleted, which spec would say something is missing?
`probata coverage` sorts every file that counts under the root into three groups: files that cite a
rule, files that only `implements:` a component (owned, but no rule cited), and files no spec
answers for at all.

```sh
probata coverage --root examples/shop
```

```text
Coverage of examples/shop (14 counted files)

Rules
  checkout/buyer-completes-purchase               — no test cites it
  checkout/refund-window                          1 test file
  checkout/shipping-price                         — no test cites it
  checkout/shipping-price/heavy-parcels           1 test file
  checkout/shipping-price/free-over-50            — no test cites it
  checkout/tests-of-a-held-payment-give-the-time  — no test cites it

Machines (transitions cited by event)
  checkout/Order   [pay ✓, ship ·, deliver ·, cancel ·]

Conventions (checked on each rule that rests on their decision)
  checkout/tests-of-a-held-payment-give-the-time  applies to checkout/hold-payments
    lint on checkout/buyer-completes-purchase: no test, 2 code files: not verified
    lint on checkout/refund-window: 1 test, 3 code files: not verified

Deletion test (counted files, without specs)
  cites a rule             5 files     58 lines
  owned, no rule cited      1 file     28 lines
  no spec at all           2 files     15 lines   src/checkout/generated/api.rs, src/legacy/coupons.rs
  → 15% of the lines have no spec (15 of 101)

Exempt (left out of the test)
  BUILD.bazel
  tools/fake-clock

tests/order_test.rs:9: error[C003]: `checkout/Order/refund`: machine `checkout/Order` has no event `refund` (events: cancel, deliver, pay, ship)
tests/shipping_test.rs:9: error[C003]: `checkout/shipping-price/fre-over-50`: component `checkout` has no rule `shipping-price/fre-over-50`
```

Reading it: `heavy-parcels` and `refund-window` have one test each; `free-over-50` has a test, but
its mark misspells the rule, so nothing valid cites it. Of the order machine, only `pay` has
a test. The convention is checked on the two rules that rest on `hold-payments` (see
[Conventions](#conventions)); nothing has run yet, so neither check is verified.
`order.rs` belongs to `checkout` but cites no rule. `coupons.rs` is code no spec answers
for: either it needs a spec or it can go. The errors make the command fail; a `C008` warning alone
would not.

Only the files that count are read (see [Files and bytes](reference.md#files-and-bytes)), so the
result is the same on every machine. A file can belong to one component only: two components in one
file (`C002`), or a file both marked and exempt, are errors.

## Verifying rules

A spec says what must hold; the **ledger** says what verified it. Nobody types "pass": a
pass is written only when what ran the tests says they passed, and a judgement rests on fingerprints of what
was read.

What a test proves on its own is a **unit**: a rule, or an event of a machine
(`checkout/Order/pay`). Its tests are one **check** of it, named after what runs them,
`checkout/shipping-price/heavy-parcels[bazel]`, and each judgment is another. A unit proven by tests needs two things:

- a test that cites it, run by an extension;
- that check passed.

Whether those tests really check the unit is an **adequate** review a validator makes on demand,
for a unit someone wants to check; it is printed and never recorded, and validation never waits
for it (see "Reviewing adequacy on demand" below).

A parent rule that has child rules also needs a **composition** judgement of it and its direct
children.

### One round of validation

`probata validate` runs the pending checks a runner can do, then lists every item that is still
not valid at the current fingerprints; `probata validate --list` only lists, and never runs
anything:

```sh
probata validate --list --root examples/shop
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

Each item has a kind, a state and what to read. Locations are lines of the `.feature` or `.toml`
file, or of the test:

- `untested`: a check no test cites. Only its author can resolve it, by writing
  the test; a validator reports it and moves on. For a convention, a rule with neither a test nor
  code to read, or no rule at all to check.
- `unrun`: a test cites the check, but nothing runs it: the shop's rules are tagged `@bazel`, which
  needs the Bazel extension installed in the project.
- `test`: a check with a test and a runner but no pass at its current fingerprint. `probata
  validate` runs it. A convention's check says `on <rule>`: the rule it checks, whose tests and
  code it reads.
- `manual`: a reminder for a person. It blocks nothing and is never recorded as passed.
- `judgment`: a judgment waiting for its judge (see "Judging what tests
  cannot" below).
- `composition`: a parent rule waiting for a validator to judge it against its direct children.

The state is `missing` (never recorded), `stale` (recorded, but something it rested on changed),
`unmet` (it did not hold) or `advice` (a `manual` reminder). `validate` exits `0` when nothing but
reminders is left, `1` when something is pending and `2` when the specs or the ledger cannot be
read; `--json` prints the same items as data.

The shop's `untested` items are on purpose, and each one is the author's work: `free-over-50` has a
test, but its mark misspells the rule (`fre-over-50`), so nothing valid cites it; `shipping-price`
and three of the order's events have no test at all.

### Running the tests

Fix the mark in `examples/shop/tests/shipping_test.rs` (`fre-over-50` to `free-over-50`) and give
the project what runs them. The shop's tests are Bazel targets, so install the Bazel extension in the
project (`probata install extensions/bazel --root examples/shop`). The output below comes from a
copy of the shop that is a Bazel workspace of its own, so its targets are `//:order_test` and
`//:shipping_test`; in your project they are your own. Then:

```sh
probata validate --root examples/shop
```

```text
▶ lint / fake-clock (2 checks)
▶ bazel / bazel-bazel (4 checks)
✓ checkout/tests-of-a-held-payment-give-the-time[lint]@checkout/buyer-completes-purchase  no test of checkout/buyer-completes-purchase reads the system clock (0 read)
✓ checkout/tests-of-a-held-payment-give-the-time[lint]@checkout/refund-window  no test of checkout/refund-window reads the system clock (1 read)
✓ checkout/refund-window[bazel]  Bazel passed: //:refund_test
✓ checkout/shipping-price/heavy-parcels[bazel]  Bazel passed: //:shipping_test
✓ checkout/shipping-price/free-over-50[bazel]  Bazel passed: //:shipping_test
✓ checkout/Order/pay[bazel]  Bazel passed (cached): //:order_test
```

After those lines, `validate` prints the list again, without the items that just passed. The two
`lint` checks are the shop's convention, run by its own small runner, `tools/fake-clock`, on each
rule that rests on `hold-payments`.
`validate` asks the runner to group the pending checks into
tasks, runs each task and, once every test of a component passes, writes the state of that component
to the ledger. That state covers the component's rules, the files that `implements:` it or
one of its rules, its test files and the runners. Run it again with nothing changed and
nothing runs. `--all` runs every check, even those that already passed. The complete results of
each run go to `.probata/runs/results.json`, which `validate` keeps out of git. A check that fails
or runs out of time is recorded `unmet` at its fingerprint, so `validate` lists it as unmet, does
not run it again until something it rests on changes, and exits `1`. If its files change while it
runs, a check that passed writes nothing either: the pass would claim code it never saw.

### Reviewing adequacy on demand

A passing test proves a unit only if it really checks it. When you want to know that for a given
rule or event, ask a validator for an adequate review once every automated check of it passed: the
validator reads the rule or the event and every test that cites it (`probata context` lists them
under `proof.evidence`), and says whether a broken one would make a test fail:

```sh
probata judge checkout/Order/pay met --kind adequate --root examples/shop \
  --reasoning "order_test.rs pays a placed order and checks it is paid" \
  --nearest-wrong "paying an order twice would pass: no test pays one that is already paid"
```

```text
judged checkout/Order/pay adequate met at 53049d41a4b9902bc0dc328eae201e57 (on demand: nothing recorded)
  read examples/shop/specs/checkout.toml:7
  read [bazel] runner examples/shop/specs/probata.toml:1
  read [bazel] tests/order_test.rs:3
```

- The verdict is `met` or `unmet`; `unmet` exits `1`, so a script or an agent can act on it.
- `--nearest-wrong` is required: the closest broken behaviour the tests would still accept. Naming
  it is what keeps the review honest. It works for rules and for events.
- A review of a unit before all its automated checks passed is refused.
- Nothing is written: no ledger entry and no local record. The fingerprint printed says which
  tests and runner selection the verdict was about; `--json` prints the same as data. `validate`,
  `status`, `context` and `graph` never list adequacy as pending. A `validate` that runs removes
  the `adequate/` folders an earlier version of Probata recorded, and names each one.

A parent rule gets one more judgement, `--kind composition`: does the parent, together with its
direct children, say what it promises, with no gap between them? It is recorded:

```sh
probata judge checkout/shipping-price met --kind composition --root examples/shop \
  --reasoning "the two child rules cover a heavy parcel and a basket over 50 €" \
  --nearest-wrong "a light parcel in a basket of exactly 50 € has no rule: which price applies?"
```

```text
judged checkout/shipping-price composition met: examples/shop/.probata/ledger/checkout/composition/shipping-price.json
```

It rests on the title and properties of the parent and of each direct child, and on the decisions
they rest on, not on code or tests.

### Judging what tests cannot

Some promises are seen, not asserted: a screen that reads well, a flow that feels right. Tag the
scenario with who or what judges it (`@agent`, `@person`, `@capture` or `@video`; nothing has to be
declared) and say what is judged and on what, with `Criteria:` and `Evidence:` lines (one item
per line) between its title and its first step:

```gherkin
  @capture
  Scenario: The receipt reads well
    Criteria: The total is the largest figure
    Criteria: Shipping has its own line
    Evidence: captures/receipt-*.png
    When an order is paid
    Then the receipt shows the total, the shipping and the date
```

A capture or a video looks at the `Evidence` files and an agent judges it, unless the project says
otherwise; `@agent` and `@person` read the rule and its code. Settings go in `probata.toml`:

```toml
[judge.capture]
by = "person"

[judge.agent]
instructions = "docs/how-to-judge.md"
```

The judge records the verdict:

```sh
probata judge checkout/the-receipt-reads-well met --method capture --by agent \
  --reasoning "the total is the largest figure and shipping has its own line"
```

With a capture in `captures/` (here the scenario sits at line 10 of the shop's feature), `validate --list`
shows the item with what the judge reads:

```text
judgment missing checkout/the-receipt-reads-well [capture]
                 examples/shop/specs/checkout.feature:10
                 [capture] criterion: The total is the largest figure
                 [capture] criterion: Shipping has its own line
                 [capture] evidence captures/receipt-1.png
```

The judgment rests on the rule, its criteria, its judge and their instructions, the content of each
evidence file, and the documents or sections that cite the rule with `spec:`: a new capture asks for it
again, and so does an edit to a section that cites it. `validate --why` says which one changed. An `agent` or a `person` judgment also rests on the
code it reads: the files marked `implements:` the rule (or its component or a parent rule). A change to that code asks for it again; a change elsewhere does not. The
rule can be written before its code: until a file `implements:` the rule and there is code to read,
validate lists the judgment as missing and `probata judge` refuses it. When the rule must match an
approved design, name it with an `Assets: design/receipt.png` line: its content becomes part of
what the rule means, so a new version of the design reopens the rule's tests and judgments, and the
judge reads it beside the captures. A pending judgment does not hold back an adequate review of the
rule's tests.

### Who validates

Validation is worth something only when it is done by someone who did not write the work. The
skill `skills/probata-validation/SKILL.md` tells an agent how to run a round: list it, run the
tests, judge each item after reading what it lists, never edit code, specs or the ledger while
validating, and hand it back to someone else when it wrote the change itself. Probata does not
check who judged; the skill asks for it.

The skill `skills/probata-authoring/SKILL.md` is the other half, for whoever writes the specs: the
loop of `check`, the tests and their marks, `coverage` and `validate --list`, the usual diagnostics,
and never weakening a rule to get a pass.

### Reading the status

```sh
probata status --root examples/shop
```

```text
· checkout/Order/cancel                           not verified (bazel) — bazel untested missing
· checkout/Order/deliver                          not verified (bazel) — bazel untested missing
· checkout/Order/ship                             not verified (bazel) — bazel untested missing
· checkout/shipping-price                         not verified (bazel, composition met, checkout/shipping-price/heavy-parcels, checkout/shipping-price/free-over-50) — bazel untested missing
! checkout/buyer-completes-purchase               manual (manual) — manual manual advice
✓ checkout/Order/pay                              passed (bazel)
✓ checkout/refund-window                          passed (bazel)
✓ checkout/shipping-price/free-over-50            passed (bazel)
✓ checkout/shipping-price/heavy-parcels           passed (bazel)
✓ checkout/tests-of-a-held-payment-give-the-time  passed (lint)
                                                  lint on checkout/buyer-completes-purchase: passed
                                                  lint on checkout/refund-window: passed
1 manual checks

10 rules and events: 5 passed, 0 failed, 0 stale, 4 not verified
```

A convention shows each of its checks below it, with the rule it is on.

Each rule and each event gets one state, with what verifies it in brackets and the reason after
the dash:

- **passed** `✓`: every check passed at its current fingerprint and every judgment is `met`; a
  parent also needs its composition judged `met` and its children passed.
- **failed** `✗`: a check failed, or a judgment or its composition was judged `unmet`.
- **stale** `⟳`: it passed once, but something it rested on has changed since.
- **not verified** `·`: a check has never passed, a test is missing, or it waits for a judgement.
- **manual** `!`: a person's reminder.

A unit takes the worst state of its parts. `status` exits `1` when a unit failed, and with
`--strict` when any unit has not passed (reminders aside); `--json` prints the same rows as data.

### What applies to some code

Before working on a file, ask which rules apply to it:

```sh
probata context examples/shop/src/checkout/shipping.rs --root examples/shop
```

```text
checkout
  Buyer completes purchase
    manual · no evidence · manual — manual manual advice
    when: the buyer confirms the item arrived as described
    then: the transaction closes and the held payment reaches the seller within one day
    rests on: "hold-payments"
    follows "Tests of a held payment give the time" (checkout/tests-of-a-held-payment-give-the-time, lint): it gives the time as a value and never reads the system clock · passed
  Refund window
    bazel · refund_test.rs · passed
    when: the buyer asks for a refund within 48 hours of delivery
    then: the refund is granted, because the payment has not reached the seller yet
    rests on: "hold-payments"
    follows "Tests of a held payment give the time" (checkout/tests-of-a-held-payment-give-the-time, lint): it gives the time as a value and never reads the system clock · passed
  Shipping price
    bazel · no evidence · not verified — bazel untested missing
    when: a basket is checked out
    then: shipping is charged by the parcel's weight and the basket's total
  Heavy parcels
    bazel · shipping_test.rs · passed
    when: the parcel weighs more than 30 kg
    then: shipping costs 12 €
  Free over 50
    bazel · shipping_test.rs · passed
    when: the basket is over 50 € and the parcel is not heavy
    then: shipping is free
  Tests of a held payment give the time
    lint · no evidence · passed
    when: a test proves a rule that rests on holding the buyer's payment
    then: it gives the time as a value and never reads the system clock
    applies to: "hold-payments"
  convention "Tests of a held payment give the time" applies to checkout/hold-payments: checkout/buyer-completes-purchase (passed), checkout/refund-window (passed)
  rests on checkout/hold-payments (accepted): Hold the buyer's payment until the item arrives
  if you change src/checkout/shipping.rs:
    checkout/Order/pay [bazel] would run again (passes today)
    "Refund window" [bazel] would run again (passes today)
    "Free over 50" [bazel] would run again (passes today)
    "Heavy parcels" [bazel] would run again (passes today)
    "Tests of a held payment give the time" [lint] on checkout/buyer-completes-purchase would run again (passes today)
    "Tests of a held payment give the time" [lint] on checkout/refund-window would run again (passes today)
```

Each rule lists the conventions it follows (`follows …`), with their text and the state of their
checks on it, and the component lists the conventions it owns with the rules they are checked on.
`probata context --rule checkout/refund-window` gives that rule alone. `--json` prints the same as
data (`probata.context/0`, see [context](context.md)).

### Staleness

Change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs`, which `implements: checkout`:

```sh
probata validate --list --root examples/shop
```

Every test check of the component is `test stale` again and needs a run, because the pass
belongs to the old state and no longer counts: the tests of `refund-window`,
`heavy-parcels`, `free-over-50` and `Order/pay`, and the convention's checks on both rules it
covers, whose code includes the component's files:

```text
test     stale   checkout/refund-window [bazel]
                 tests/refund_test.rs:3
test     stale   checkout/shipping-price/heavy-parcels [bazel]
                 tests/shipping_test.rs:3
test     stale   checkout/shipping-price/free-over-50 [bazel]
                 tests/shipping_test.rs:9
test     stale   checkout/tests-of-a-held-payment-give-the-time [lint] on checkout/buyer-completes-purchase
                 examples/shop/specs/checkout.feature:29
                 [lint] on checkout/buyer-completes-purchase examples/shop/specs/checkout.feature:4
                 [lint] code src/checkout/order.rs
                 [lint] code src/checkout/shipping.rs
test     stale   checkout/tests-of-a-held-payment-give-the-time [lint] on checkout/refund-window
                 examples/shop/specs/checkout.feature:29
                 [lint] on checkout/refund-window examples/shop/specs/checkout.feature:10
                 [lint] test tests/refund_test.rs:3
                 [lint] code src/checkout/order.rs
                 [lint] code src/checkout/refund.rs
                 [lint] code src/checkout/shipping.rs
test     stale   checkout/Order/pay [bazel]
                 tests/order_test.rs:3
```

`probata validate` runs the checks again; the order and refund tests pass and do not run again in this
clone, the shipping tests fail, so the component gets no pass in the ledger, and the convention holds:

```text
▶ lint / fake-clock (2 checks)
▶ bazel / bazel-bazel (4 checks)
✓ checkout/tests-of-a-held-payment-give-the-time[lint]@checkout/buyer-completes-purchase  no test of checkout/buyer-completes-purchase reads the system clock (0 read)
✓ checkout/tests-of-a-held-payment-give-the-time[lint]@checkout/refund-window  no test of checkout/refund-window reads the system clock (1 read)
✓ checkout/refund-window[bazel]  Bazel passed (cached): //:refund_test
✗ checkout/shipping-price/heavy-parcels[bazel]  //:shipping_test (FAILED)
✗ checkout/shipping-price/free-over-50[bazel]  //:shipping_test (FAILED)
✓ checkout/Order/pay[bazel]  Bazel passed (cached): //:order_test
```

Put `12.0` back and the checks are valid again without running anything, because the ledger still
holds the state the component had then: it keeps the last sixteen, and always the default branch's.

Validation is **incremental**. Each fingerprint covers only what its item rests on:

- the tests of a component, all together: its rules and events, the files that `implements:` it or one of
  its rules, its test files and its runners;
- a composition judgement: the contracts of the parent and of its direct children, and the components
  its own `depends` on, by name and not through another;
- a judgment: what it cites, such as a file of evidence or a section of a document;
- a convention's check on a rule: the convention, its ADR, the rule it is on, that rule's tests and
  code, and the runner.

So a change re-opens only the items that rest on it. Above, the code changed but neither the rule
nor the tests did: only the checks must run again. Changing one component re-opens its tests and the
composition judgements of the components that depend on it; everything else stays valid. An ADR is part of the meaning of the rules that rest
on it, so a change to it re-opens their checks and judgements. Moving a rule or reordering a file
changes nothing, because a rule's meaning is its model without positions. Nothing stays green by
inertia.

### The ledger and merges

The ledger is a few small files: a line per component with the last sixteen states its tests passed at,
and a file per judgement:

```text
_components-2/fc.txt                       checkout <state> <state> …
checkout/composition/shipping-price.json   {"format":1,"entries":[{"fingerprint", "verdict", "evidence"}]}
checkout/conventions/tests-of-a-held-payment-give-the-time/lint/checkout/refund-window.json
                                           {"format":1,"entries":[{"fingerprint", "verdict", "evidence"}]}
```

The files hold fingerprints only: no dates, no names, no free text. A judgement keeps its last 64
fingerprints, newest first, so branches that verify in parallel add to each other instead of
overwriting.

In a git project they live in the ref `refs/probata/ledger`, not in your branch. A pass rests on
the content of the files, not on a commit, so it holds in any commit with the same content: after
a squash, a rebase or `git clean -fdx`, nothing runs again. Nothing of the ledger is committed,
ignored or shown in a pull request, and there is nothing to set up:

- `status`, `context`, `graph` and `validate --list` read the ledger without the network: your ref
  joined with the copy of the remote's that `git fetch` brings.
- `validate`, `judge` and `rename` share what they write: they fetch the remote's ledger, join it
  with yours file by file, and component by component (the newest of each side in turn, each fingerprint once and, when the
  same fingerprint was recorded both ways, `unmet` wins) and push it. If someone pushed in
  between, they join and push again. There is never a conflict.
- Offline, in a fork or with a read-only token, a write says so, keeps the result in your clone and
  shares it with the next write. `--offline` or `PROBATA_OFFLINE=1` keeps it local on purpose.
  `status` says how many files are not shared yet.
- `--no-share` or `PROBATA_NO_SHARE=1` reads the remote's ledger but never pushes: what the
  command records stays in this clone's ref, and nothing is waiting to be shared.

### The ledger in CI

Give the CI read access only, and run it read-only:

```sh
PROBATA_NO_SHARE=1 probata validate
```

It needs `contents: read` and nothing more: `permissions: contents: read` in GitHub Actions, and
what the token of a CI app such as Bitrise already gives each build. It reads what developers
passed, runs only what is not covered, and pushes nothing.

Why not let the CI write the ledger:

- No git host scopes a token to one ref: write access to `refs/probata/ledger` is write access to
  every branch.
- Branch rulesets cover branches and tags, not `refs/probata/*`.
- Whoever writes the ledger can record a pass that never happened.

With the Bazel extension the CI can also skip each test someone already passed with the same code, cited by a
rule or not, and run the rest itself:

```sh
git fetch origin '+refs/probata/ledger:refs/probata/remotes/origin/ledger'
probata validate --list --targets '//...' > pending.txt || [ $? -eq 1 ]
[ ! -s pending.txt ] || bazel test --target_pattern_file=pending.txt
```

It exits 1 when it lists something and 2 when it could not tell, which must fail the job. A pass on one operating system counts on
another ([Bazel extension](../extensions/bazel/README.md)).

What it costs: the CI's passes are not shared, so developers run `probata validate` before they
open a pull request, and their passes are what the CI finds. To reuse a CI run anyway, the CI
saves `probata validate --all --report probata-ci.json` as an artifact and a developer imports it
with `probata validate --import probata-ci.json` ([method protocol](method-protocol.md)); the CI
still writes nothing.

### Before merging

Two pull requests can pass on their own and leave the default branch with checks nobody ran: each
changed the same component, and no run saw both changes. `validate --merge-with` looks at the merge
before it happens, and runs only what the two cross:

```sh
git fetch origin main
probata validate --merge-with origin/main
```

`--list` only says what they cross and runs nothing.

| Exit | What the queue does |
|---|---|
| 0 | Merges. Nothing is pending in the result. |
| 1 | Does not merge: a check failed, or something is left that no runner can do, such as a judgment. The author merges the default branch into theirs, runs `probata validate`, makes the judgments and pushes. |
| 2 | Does not merge: there is a conflict, or the specs of the merge cannot be read. |

The answer holds only while the default branch does not move, so **one job at a time** validates
and merges. Any queue or CI can run this from a clone with the full history, with the pull
request's branch in `$branch`:

```sh
set -eu
git fetch origin
git switch --detach origin/main
change=$(git rev-parse "origin/$branch")
probata validate --merge-with "$change"
git merge --no-ff --no-edit "$change"
git push origin HEAD:main
```

The push is not forced: if something else moved the branch in between, it is refused, and the job
starts again. If the queue merges in another way (a squash, the host's own button), it checks first that
neither branch moved since the validation.

In GitHub Actions, one job at a time is a `concurrency` group:

```yaml
concurrency:
  group: merge-into-main
  queue: max            # jobs wait their turn; without it a new one cancels the one waiting
permissions:
  contents: write       # pushes the merge, and the ledger with it
jobs:
  merge:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
```

`git merge` needs a `user.name` and a `user.email` there. A host with its own merge queue (GitHub's
`merge_group`, for example) already checks out the merged result: there plain `probata validate` does the same.

What the queue runs is shared with everyone if it can write the ledger. With a token that can only
read (`--no-share`), the merge is just as safe, but its passes stay in the queue's clone and the others
see those checks as pending on the default branch.

Only what the specs link is looked at: code no component implements, or a dependency no component
declares, is not. Run the whole test suite in the queue as well.

A project outside git keeps the ledger in the folder `.probata/ledger/`, with the same files.

## The spec graph

`probata graph` prints the specs as one JSON graph (`probata.graph/0`): components, rules and their
parents, the decisions rules rest on, machine events, tests and runners, with every state:

```sh
probata graph --root examples/shop examples/shop/specs
```

One rule of it:

```json
{
  "component": "checkout",
  "implementation_files": [
    "src/checkout/order.rs",
    "src/checkout/shipping.rs"
  ],
  "parent": "checkout/shipping-price",
  "properties": {
    "then": "shipping costs 12 €",
    "verify": [
      "bazel"
    ],
    "when": "the parcel weighs more than 30 kg"
  },
  "ref": "checkout/shipping-price/heavy-parcels",
  "rests_on": [],
  "source": {
    "file": "examples/shop/specs/checkout.feature",
    "line": 20
  },
  "state": "not-verified",
  "tests": [
    "tests/shipping_test.rs"
  ],
  "title": "Heavy parcels",
  "why": "bazel unrun missing"
}
```

With `--against <git-rev>`, every item is marked new, changed, removed or unchanged since that
revision, compared by meaning, and the graph says which tests and judgements the change re-opens.
`renderers/web/review.html` draws it.

## In the editor

`probata lsp` is a language server for any LSP editor; `editors/vscode/` holds the VS Code
extension. It re-checks the whole workspace as you type, so its diagnostics are those of `check`,
and it works in `.feature` files: it completes what proves a rule after `@`, the ADRs of `Rests on:` and
`@decision:`, the keys of a scenario's description, and anything a `[[` can name. It shows a hover
and goes to the definition of runners, decisions and references. Probata does not format or
highlight Gherkin; a Cucumber extension does that.

If a repository holds several independent sets of specs, list them in the `probata.roots` setting,
relative to the workspace, so each is checked on its own:

```json
{ "probata.roots": ["examples/shop", "specs"] }
```

## The everyday workflow

```sh
probata check specs                 # read and lint; exits 1 on any error
probata view specs --ref checkout   # the views as JSON, for a client to draw
probata coverage --root .           # who cites which rule, and the deletion test
probata validate --root .           # runs pending checks, then lists tests to write and what to judge
probata validate --list --root .    # only lists, runs nothing
probata judge c/rule met --kind adequate --reasoning "…" --nearest-wrong "…"   # on demand, records nothing
probata status --root .             # what passed, failed, went stale or is not verified
probata context src/checkout/       # what applies to some code before working on it
probata graph specs                 # the whole graph as JSON
```

- Run `check` while you write. Warnings (`W…`) do not fail the command; errors (`P…`, `G…`) do.
- When you add a rule, write the test that cites it in the same change: `validate`
  lists it as `untested` until you do.
- Before a pull request whose specs or code changed, have someone who did not write it run a
  round (`validate`, `judge`; the skill `skills/probata-validation/SKILL.md` guides an
  agent through it). Its results reach the remote's ledger by themselves.
- `view`, `coverage`, `validate`, `judge` and `status` refuse to run while `check` finds
  errors.
- In this repository, `bazelisk test //...` runs the unit tests and checks that the example
  passes `check`.

To see the views drawn, write them to a file and drop it on `renderers/web/index.html`:

```sh
probata view examples/shop > /tmp/views.json
open -a "Google Chrome" renderers/web/index.html
```

What Probata leaves to others: which tests are flaky or quarantined, and which run as smoke or
nightly, is the runner's business. Specs have no risk levels or tiers.

Next: the [reference](reference.md) lists every construct, command, file format and diagnostic.
