# Writing your first Probata specs

This guide walks you through Probata from an empty file to a checked, formatted and measured set of
specs. It builds on the example in the repository, a small shop (`examples/shop/`), and on a few
small examples written for it: a basket and a parcel tracker. Every snippet here passes
`probata check`.

For the exact grammar, every diagnostic and the JSON shapes, see the [reference](reference.md).

## What Probata is

Probata is a spec language and a spec engine. A spec says what a part of your system does, as a
list of **rules**. Each rule says when it applies, what must then happen and which **methods**
prove it, so that whoever changes the code later knows what the behaviour protects.

Four ideas shape everything else:

- **Specs are not tests.** A rule states a behaviour; tests, flows and code prove it. They point at
  the rule they prove with a `spec:` comment, and Probata tells you which rules nobody proves.
- **Everything is deterministic.** IDs, references and state machines are checked. The same files
  give the same answer on every machine.
- **Every construct earns its place.** A test cites it, a check analyses it, or a reviewer reads
  it. What none of them would use, the language rejects or warns about: a spec holds nothing that
  only restates the code.
- **Probata never draws.** It parses, checks, formats, measures coverage, runs the tests that
  cite a rule and keeps what verified each rule, and it hands the model's views (rules, state
  machines, glossaries) out as JSON. Drawing them is the job of a client; a demo web renderer
  lives in `renderers/web/`.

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
1 files, 1 components: 5 rules, 1 machines, 0 terms — 0 errors, 0 warnings
```

The repository ships one example, `examples/shop/`: it is its own workspace.

## A first component

Every `.probata` file starts with the component it belongs to. Create `specs/checkout.probata`:

```probata
component checkout;

method unit;

rule "Refund window" {
  when: "the buyer asks for a refund within 48 hours of delivery"
  then: "the refund is granted"
  verify: [unit]
}
```

A few things to notice:

- Whitespace and line breaks mean nothing. A rule is a block in `{ }` that holds `name: value`
  properties; every other fact ends with `;`.
- IDs such as `checkout` are kebab-case: lowercase ASCII letters, digits and single dashes,
  starting with a letter. A rule has no ID of its own: its title is the rule, and its ID is the
  title's slug, here `refund-window`. Its full reference is `checkout/refund-window`.
- Text goes between double quotes, on one line. Inside, `\"` is a quote and `\\` a backslash.
- `#` starts a comment that runs to the end of the line. Comments are not part of the model.
- `method unit;` declares a way of proving rules. It needs no executable yet: a project can write
  its rules first and say how to run them later.

A component can be split across several files: every file that starts with `component checkout;`
adds to the same component, so a large component can keep, say, its pricing rules in
`pricing.probata` and its refunds in `refunds.probata`. IDs are unique across all the files of a
component.

Run `check` on the folder and you get `0 errors`. Run `fmt` and the file is rewritten in the one
canonical layout (there are no options).

## Rules

The rule is the unit of a spec. It holds:

| Property | What it says |
|---|---|
| `when:` | The condition: the event, state or situation the rule covers. |
| `then:` | What must happen. |
| `verify:` | The methods that prove it, as a list of names: `[unit]` or `[unit, flow]`. All of them are required. |
| `rests on:` | Optional. The decisions behind the rule (see [Decisions](#decisions)). |

A shop's basket, with one rule per behaviour:

```probata
component basket;

method unit;
method manual;

rule "Reserve on add" {
  when: "the buyer adds an item to the basket"
  then: "one unit of the item's stock is held for 30 minutes, so two buyers do not both pay for the last unit"
  verify: [unit]
}

rule "Release when expired" {
  when: "a hold is older than 30 minutes"
  then: "the unit goes back on sale"
  verify: [unit]
}

rule "Stock left is visible" {
  when: "an item is in the basket"
  then: "the basket shows how many units are left next to it"
  verify: [manual]
}
```

`manual` is a method a person checks: Probata shows a reminder and never records a pass for it.
Any other method is automated: a test cites the rule with its method, and a runner runs it (see
[Methods and runners](#methods-and-runners)).

A lesson learned is also a rule: write what the system does now, and put the incident in the
decision it rests on. A property that always holds is a rule too, so a property-based test can
cite it by name. An end-to-end journey is a rule; the flow cites it like any other test. There is
no separate "journey" or "flow" construct.

### Nested rules

A rule can hold child rules, so a group of related behaviours has a heading:

```probata
rule "Shipping price" {
  when: "a basket is checked out"
  then: "shipping is charged by the parcel's weight and the basket's total"
  verify: [unit]

  rule "Heavy parcels" {
    when: "the parcel weighs more than 30 kg"
    then: "shipping costs 12 €"
    verify: [unit]
  }

  rule "Free over 50" {
    when: "the basket is over 50 € and the parcel is not heavy"
    then: "shipping is free"
    verify: [unit]
  }
}
```

A child is a rule of its own: its ID is its parent's followed by the slug of its own title,
`checkout/shipping-price/heavy-parcels`, and a test cites it by that ID. Two children with the
same title under different parents are different rules; moving a rule to another parent changes
its ID, and `probata rename <old> --to <new>` rewrites the marks and moves its results, to another component's ledger too when the rule
moved there. A rename that would overwrite results already recorded is refused and writes nothing. A parent may hold no properties of its own, as a plain heading; its
children then prove it. Whoever validates a parent also reviews that it and its direct children
say what it promises (see [Judging](#judging)).

### Text and references

Quoted text is plain text. Explanation can point at other parts of the spec with `[[reference]]`.
Here `[[Order/deliver]]` names the `deliver` event of the shop's `Order` machine (see
[State machines](#state-machines)):

```probata
rule "Refund window" {
  when: "the buyer asks for a refund within 48 hours of delivery"
  then: "the refund is granted, because after [[Order/deliver]] the payment is still on its way to the seller"
  verify: [unit]
}
```

`check` resolves every `[[…]]` and reports one that names nothing (`P093`). A reference is
written from the current component: `rule`, `Machine/event`, a term or an ADR, or `component/…`
for another component's (which needs `depends on`, below). `[[…]]` is read in the `when` and
`then` of a rule and in a term's `says`.

## Terms

A `term` is a glossary entry. It holds one `says`:

```probata
term basket {
  says "The items a buyer has chosen and not paid for yet.";
}
```

`probata view` collects the terms of a component into a glossary view. A term earns its place
when the spec uses it: cite it as `[[basket]]` where a text means it, as in
`then: "empty the [[basket]] after payment"`. A term no `[[…]]` cites gives warning `W107`: say
where it applies, or drop it.

## Depending on other components

Rules, terms and ADRs are shared across components by qualifying them with the component,
`component/id`. A component that cites another one says so first, with `depends on`:

```probata
component app;

term localization {
  says "The strings the app shows, one set per language.";
}
```

```probata
component checkout;

depends on app;

method manual;

rule "Summary in every language" {
  when: "the checkout summary is shown"
  then: "it uses the strings of [[app/localization]]"
  verify: [manual]
}
```

Without `depends on app;`, citing `app/localization` is an error (`P091`) that says which line to
add. A `depends on` that names no component is `P092`, one declared twice or on the component
itself is `P090`, and one that nothing cites is warning `W106`. Dependencies are the map of who
relies on whom: the top of a file tells you what else to read.

## State machines

A `machine` lists the methods that prove it, its states and one line per transition:

A parcel tracker:

```probata
component parcel-tracking;

method unit;

machine Delivery {
  verify: [unit];
  states registered*, in-transit, out-for-delivery, delivered!, returned!, lost!;  # * initial, ! final
  pick-up: registered -> in-transit;
  load: in-transit -> out-for-delivery;
  attempt: out-for-delivery -> delivered [someone signs for the parcel];
  attempt: out-for-delivery -> in-transit [nobody is home];
  give-up: in-transit -> returned;
  lose: registered | in-transit | out-for-delivery -> lost;
}
```

- `verify: [unit];` says which methods prove the machine. Every event is a check of each of
  them, as a rule is.
- `*` marks an initial state (at least one is required) and `!` a final one (no transitions may
  leave it). A state can be both: in `states pending*, empty*!, done!;` the machine may start
  already done, in `empty`.
- A transition is `event: from -> to;`. Several sources are separated by `|`.
- The text in `[ ]` is a guard **label**: it tells two transitions of the same event apart and is
  never evaluated.
- The same event from the same state with the same guard twice is an error. A state that cannot be
  reached from an initial state, or a non-final state with no way out, gives a warning.

The machine name is a type name (`Delivery`); states and events are kebab-case. `probata view`
gives a state-machine view with one edge per source state.

The shop's `checkout` component has a smaller one, the life of an order:

```probata
machine Order {
  verify: [unit];
  states placed*, paid, shipped, delivered!, cancelled!;
  pay: placed -> paid;
  ship: paid -> shipped;
  deliver: shipped -> delivered;
  cancel: placed | paid -> cancelled [the buyer or the seller cancels before shipping];
}
```

A test cites a transition by its event, `component/Machine/event`, with the method it exercises.
An event is a unit of verification of its own, like a rule: it needs a test that cites it for each
method, and a validator judges whether those tests really check it. The shop's order test cites
one:

```rust
// spec: checkout/Order/pay [unit]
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
holds the payment, why a flow is checked on a device. An **architecture decision record** (`adr`)
writes that decision down once:

```probata
adr hold-payments {
  title: "Hold the buyer's payment until the item arrives"
  body: """
The shop holds the buyer's payment until the buyer confirms the item arrived as described: a buyer
pays a stranger only when someone else holds the money. Paying the seller at once and refunding
through a dispute was considered.
"""
}

rule "Buyer completes purchase" {
  when: "the buyer confirms the item arrived as described"
  then: "the transaction closes and the held payment reaches the seller within one day"
  verify: [manual]
  rests on: ["hold-payments"]
}
```

- `title` is one line and `body` is free text, Markdown if you like. Between `"""` it keeps its
  line breaks and quotes as written. Neither is searched for `[[…]]`.
- `rests on: ["hold-payments"]` lists the ADRs behind a rule, by ID. A decision of another
  component is `"component/id"` and needs `depends on`.
- A decision is never edited once it is recorded. To change one, write a new ADR with
  `supersedes: "hold-payments"`: the old one becomes `superseded`, keeps its text, and a rule
  that still rests on it gets a warning (`W110`) that names the ADR to rest on instead.
  `probata check --against HEAD` reports an ADR that was removed or edited since a revision
  (`P125`).
- The meaning of the decisions a rule rests on is part of what the rule means, so changing one
  reopens the rule's checks and judgments.

## Methods and runners

A method says how a rule is proven, by name. The shop declares one backed by an installed package:

```probata
method unit uses bazel/test;
method manual;
```

`uses bazel/test` binds `unit` to the Bazel package of the project's `extensions/bazel` folder:
it finds each test file's Bazel targets and runs them. Another method can run any executable of
the project, with a `runner`:

```probata
runner e2e "tools/e2e.sh" {
  timeout: "10min"
}
```

A runner speaks the [method protocol](method-protocol.md). The settings block is optional: `inputs`
lists files whose changes re-open the checks, and `timeout` limits a run (`"90s"`, `"10min"`,
`"2h"`). A runner is trusted code and runs with your permissions: only run `validate` in a checkout
you trust, or `validate --list`, which runs nothing.

## Linking code and tests with `spec:` marks

A test says which rule it proves, and with which method, with a comment that starts with `spec:`,
in whatever comment syntax the file uses:

```rust
// spec: checkout/shipping-price/heavy-parcels [unit]
#[test]
fn heavy_parcel_costs_twelve() {
    assert_eq!(shipping_price(31.0, 10.0), 12.0);
}
```

A mark names a rule (`component/rule`) or a transition (`component/Machine/event`), followed by
the bracketed method it exercises. It must come right after the comment opener (`//`, `//!`,
`///`, `#`, `--`, `/*`, `*`, `<!--` or `;`): `// spec: a/b [unit]` is a mark, `// TODO spec: a/b`
is not, and neither is `spec:` inside a string or after a `#!` shebang. A mark proves a rule only
for the methods it names: a rule that requires `unit` and `flow` needs a mark for each. A mark that
names something that does not exist is reported by `coverage` (the shop's `tests/shipping_test.rs`
cites `checkout/shipping-price/fre-over-50` and `tests/order_test.rs` cites `checkout/Order/refund` on purpose).
A mark with characters no reference has, such as `spec: checkout/shipping_price`, is reported as
warning `C008` instead of being cut short.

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
- A file belongs to the component named by its marks. Two components in one file is error `C002`.

A check rests on the tests that cite the rule, the files that `implements:` the rule, its parent or
its component, the runner's `inputs` and `selectors`, and the boundary and contract of the
components it `depends on`. A change to one of those files re-opens the check. A judgment of the
code with no implementing file is refused: "no code to read".

A file that cannot carry a comment (JSON, a lock file, a licence) cannot be tied to a rule. List it
with `exempt` in its component:

```probata
component checkout {
  exempt "BUILD.bazel"
}
```

`exempt "path"` takes a file, a folder ending in `/`, or a glob (`*` stays inside one folder, `**`
crosses folders) out of the deletion test. The report lists exempt files, so nothing is hidden
silently. Paths are relative to the root that `coverage` measures, with `/`, and without `.` or `..`.

## The deletion test

The **deletion test** asks: if this code were deleted, which spec would say something is missing?
`probata coverage` sorts every file that counts under the root into three groups: files that cite a
rule, files that only `implements:` a component, and files no spec answers for at all.

```sh
probata coverage --root examples/shop
```

```text
Coverage of examples/shop (8 counted files)

Rules
  checkout/shipping-price            — no artifact cites it
  checkout/shipping-price/heavy-parcels             1 artifact
  checkout/shipping-price/free-over-50              — no artifact cites it
  checkout/buyer-completes-purchase  — no artifact cites it
  checkout/refund-window             — no artifact cites it

Machines (transitions cited by event)
  checkout/Order   [pay ✓, ship ·, deliver ·, cancel ·]

Deletion test (counted files, without specs)
  cites a rule             3 files     41 lines
  implements only           1 file     27 lines   src/checkout/order.rs
  no spec at all           2 files     15 lines   src/checkout/generated/api.rs, src/legacy/coupons.rs
  → 18% of the lines have no spec (15 of 83)

Exempt (left out of the test)
  BUILD.bazel

tests/order_test.rs:9: error[C003]: `checkout/Order/refund`: machine `checkout/Order` has no event `refund` (events: cancel, deliver, pay, ship)
tests/shipping_test.rs:9: error[C003]: `checkout/shipping-price/fre-over-50`: component `checkout` has no rule `shipping-price/fre-over-50`
```

Reading it: `heavy-parcels` has one test; `free-over-50` has a test, but its mark misspells the rule,
so nothing valid cites it, and nobody proves `refund-window`. Of the order machine, only `pay` has
a test. `order.rs` belongs to `checkout` but cites no rule. `coupons.rs` is code no spec answers
for: either it needs a spec or it can go. The errors make the command fail; a `C008` warning alone
would not.

Only the files that count are read (see [Files and bytes](reference.md#files-and-bytes)), so the result is the same on every machine. A file can belong to one
component only: two components in one file (`C002`), or a file both marked and exempt, are errors.

## Verifying rules

A spec says what must hold; the **ledger** says what verified it. Nobody types "pass": a method's
pass is written only when its runner says it passed, and a judgement rests on fingerprints of what
was read.

What a test proves on its own is a **unit**: a rule, or an event of a machine
(`checkout/Order/pay`). Each method a unit requires is one **check** of it, named
`checkout/shipping-price/heavy-parcels[unit]`. A unit proven by tests needs two things:

- a test that cites each check, with its method, run by a runner;
- every such check passed.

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
probata validate --root examples/shop
```

```text
untested missing checkout/shipping-price [unit]
                 examples/shop/specs/checkout.probata:19
test     missing checkout/shipping-price/heavy-parcels [unit]
                 tests/shipping_test.rs:3
untested missing checkout/shipping-price/free-over-50 [unit]
                 examples/shop/specs/checkout.probata:30
manual   advice  checkout/buyer-completes-purchase [manual]
                 examples/shop/specs/checkout.probata:46
                 the transaction closes and the held payment reaches the seller within one day
untested missing checkout/refund-window [unit]
                 examples/shop/specs/checkout.probata:53
test     missing checkout/Order/pay [unit]
                 tests/order_test.rs:3
untested missing checkout/Order/ship [unit]
                 examples/shop/specs/checkout.probata:40
untested missing checkout/Order/deliver [unit]
                 examples/shop/specs/checkout.probata:41
untested missing checkout/Order/cancel [unit]
                 examples/shop/specs/checkout.probata:42
composition missing checkout/shipping-price
                 checkout/shipping-price examples/shop/specs/checkout.probata:19
                 checkout/shipping-price/free-over-50 examples/shop/specs/checkout.probata:30
                 checkout/shipping-price/heavy-parcels examples/shop/specs/checkout.probata:24
1 parent rules to review against their children

pending: 6 untested (its author writes the test), 2 checks to run (probata validate), 0 judgments to make (probata judge --method)
```

Each item has a kind, a state and what to read:

- `untested`: a check no test cites with its method. Only its author can resolve it, by writing
  the test; a validator reports it and moves on.
- `unrun`: a test cites the check, but its method has no runner. Declare one.
- `test`: a check with a test but no pass at its current fingerprint. `probata validate` runs it.
- `manual`: a reminder for a person. It blocks nothing and is never recorded as passed.
- `judgment`: a check of a judgment method waiting for its judge (see "Judging what tests
  cannot" below).
- `composition`: a parent rule waiting for a validator to judge it against its direct children.

The state is `missing` (never recorded), `stale` (recorded, but something it rested on changed),
`unmet` (it did not hold) or `advice` (a `manual` reminder). `validate` exits `0` when nothing but
reminders is left, `1` when something is pending and `2` when the specs or the ledger cannot be
read; `--json` prints the same items as data.

The shop's `untested` items are on purpose, and each one is the author's work: `free-over-50` has a
test, but its mark misspells the rule (`fre-over-50`), so nothing valid cites it; `shipping-price`,
`refund-window` and three of the order's events have no test at all.

### Running the tests

Fix the mark in `examples/shop/tests/shipping_test.rs` (`fre-over-50` → `free-over-50`), then:

```sh
probata validate --root examples/shop
```

```text
▶ unit / bazel-unit (3 checks)
✓ checkout/Order/pay[unit]  Bazel passed: //examples/shop:order_test
✓ checkout/shipping-price/free-over-50[unit]  Bazel passed: //examples/shop:shipping_test
✓ checkout/shipping-price/heavy-parcels[unit]  Bazel passed: //examples/shop:shipping_test
```

`validate` asks the runner to group the pending checks into tasks, runs each task, and writes a pass
to the ledger for each check that passes. The fingerprint of a check covers the test files that
cite it, the files that `implements:` the rule, its parent or its component, the runner and the meaning of the rule.
Run it again with nothing changed and nothing runs. `--all` runs every check, even those that
already passed. The complete results of each run go to `.probata/runs/results.json`, which `validate`
keeps out of git. A check that fails or runs out of time is recorded `unmet` at its fingerprint, so `validate` lists
it as unmet, does not run it again until something it rests on changes, and exits `1`. If its files change while it runs, a check that passed writes nothing either: the pass would
claim code it never saw.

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
judged checkout/Order/pay adequate met at <fingerprint> (on demand: nothing recorded)
  read …   (one line each: the event in its spec, the runner and every test that cites it)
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
direct children, say what it promises, with no gap between them?

```sh
probata judge checkout/shipping-price met --kind composition --root examples/shop \
  --reasoning "the two child rules cover a heavy parcel and a basket over 50 €" \
  --nearest-wrong "a light parcel in a basket of exactly 50 € has no rule: which price applies?"
```

It rests on the title and properties of the parent and of each direct child, and on the decisions
they rest on, not on code or tests.

### Judging what tests cannot

Some promises are seen, not asserted: a screen that reads well, a flow that feels right. Declare a
judgment method for them, and say on the rule what is judged and on what:

```probata
method look judged capture;
method review judged person;

rule "The receipt reads well" {
  when: "An order is paid"
  then: "The receipt shows the total, the shipping and the date"
  verify: [look]
  criteria: ["The total is the largest figure", "Shipping has its own line"]
  evidence: ["captures/receipt-*.png"]
}
```

A `capture` or a `video` looks at the `evidence` files and is judged by an agent unless the method
says `by person`; an `agent` or a `person` method reads the rule and its code. The judge records
the verdict:

```sh
probata judge checkout/the-receipt-reads-well met --method look --by agent \
  --reasoning "the total is the largest figure and shipping has its own line"
```

The judgment rests on the rule, its criteria, the method and its judge, and the content of each
evidence file: a new capture asks for it again. An `agent` or a `person` judgment also rests on the
code it reads: the files marked `implements:` the rule (or its component or a parent rule) and the
the files its runner selects. A change to that code asks for it again; a change elsewhere does not. The rule can be
written before its code: until a file `implements:` the rule and there is code to read, validate lists the
judgment as missing and `probata judge` refuses it. When the rule must match an approved design, name
it with `assets: ["design/receipt.png"]`: its content becomes part of what the rule means, so a
new version of the design reopens the rule's tests and judgments, and the judge reads it beside
the captures. A pending judgment does not hold back an adequate review of the rule's tests.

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
· checkout/Order/cancel              not verified (unit) — unit untested missing
· checkout/Order/deliver             not verified (unit) — unit untested missing
· checkout/Order/ship                not verified (unit) — unit untested missing
· checkout/refund-window             not verified (unit) — unit untested missing
· checkout/shipping-price            not verified (unit, composition missing, checkout/shipping-price/heavy-parcels, checkout/shipping-price/free-over-50) — unit untested missing
! checkout/buyer-completes-purchase  manual (manual) — manual manual advice
✓ checkout/Order/pay                 passed (unit)
✓ checkout/shipping-price/free-over-50 passed (unit)
✓ checkout/shipping-price/heavy-parcels passed (unit)
1 manual checks

9 rules and events: 3 passed, 0 failed, 0 stale, 5 not verified
```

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

### Staleness

Change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs`, which `implements: checkout`:

```sh
probata validate --list --root examples/shop
```

The checks of `heavy-parcels`, `free-over-50` and `Order/pay` are `test stale` again and need
a run, because every pass belongs to the old fingerprint and no longer counts. `probata validate` runs the checks
again; the order test passes, the shipping tests fail, and nothing is written for them:

```text
▶ unit / bazel-unit (3 checks)
✓ checkout/Order/pay[unit]  Bazel passed: //examples/shop:order_test
✗ checkout/shipping-price/free-over-50[unit]  //examples/shop:shipping_test (FAILED)
✗ checkout/shipping-price/heavy-parcels[unit]  //examples/shop:shipping_test (FAILED)
```

Put `12.0` back and the checks are valid again without running anything, because the ledger still
holds the pass of that fingerprint.

Validation is **incremental**. Fingerprints are per check and per unit, and each covers only what
that item rests on:

- a check's pass: the tests that cite it, the files that `implements:` the rule, its parent or its component, the
  runner and the meaning of the rule or event;
- a composition judgement: the contracts of the parent and of its direct children.

So a change re-opens only the items that rest on it. Above, the code changed but neither the rule
nor the tests did: only the checks must run again. Changing one
component re-opens only that component's items; everything else stays valid. An ADR is part of the
meaning of the rules that rest on it, so a change to it re-opens their checks and judgements. Moving a rule or
reformatting its file changes nothing, because a rule's meaning is its model without positions.
Nothing stays green by inertia.

### The ledger and merges

The ledger is a few small files, one per check and per judgement:

```text
checkout/methods/heavy-parcels/unit.json   {"format":1,"entries":[{"fingerprint", "verdict", "evidence"}]}
checkout/methods/Order/pay/unit.json       {"format":1,"entries":[{"fingerprint", "verdict", "evidence"}]}
checkout/composition/shipping-price.json   {"format":1,"entries":[{"fingerprint", "verdict", "evidence"}]}
```

The files hold fingerprints only: no dates, no names, no free text. Each keeps its last 32
fingerprints, newest first, so branches that verify in parallel add to each other instead of
overwriting.

In a git project they live in the ref `refs/probata/ledger`, not in your branch. A pass rests on
the content of the files, not on a commit, so it holds in any commit with the same content: after
a squash, a rebase or `git clean -fdx`, nothing runs again. Nothing of the ledger is committed,
ignored or shown in a pull request, and there is nothing to set up:

- `status`, `context`, `graph` and `validate --list` read the ledger without the network: your ref
  joined with the copy of the remote's that `git fetch` brings.
- `validate`, `judge` and `rename` share what they write: they fetch the remote's ledger, join it
  with yours file by file (the newest of each side in turn, each fingerprint once and, when the
  same fingerprint was recorded both ways, `unmet` wins) and push it. If someone pushed in
  between, they join and push again. There is never a conflict.
- Offline, in a fork or with a read-only token, a write says so, keeps the result in your clone and
  shares it with the next write. `--offline` or `PROBATA_OFFLINE=1` keeps it local on purpose.
  `status` says how many files are not shared yet.
- In CI, run `probata validate`: with `contents: write` it shares its passes, without it only reads
  them.

A project that committed `.probata/ledger/` with an earlier version keeps reading it; the first
write moves it into the ref and tells you to run `git rm -r --cached .probata/ledger`. The merge
driver and its `.gitattributes` line are no longer needed. A project outside git keeps the ledger in
the folder `.probata/ledger/`.

## In the editor

`probata lsp` is a language server for any LSP editor; `editors/vscode/` holds the VS Code
extension. It re-checks the whole workspace as you type, so its diagnostics are those of `check`.
It formats on save, completes keywords per block, the properties of a rule, the methods of
`verify`, the ADRs of `rests on`, machine states, components after `depends on`, and anything a
`[[` can name. It shows a hover and goes to the definition of terms, rules, methods, ADRs,
machines, states and transitions.

If a repository holds several independent sets of specs, list them in the `probata.roots` setting,
relative to the workspace, so each is checked on its own:

```json
{ "probata.roots": ["examples/shop", "specs"] }
```

## The everyday workflow

```sh
probata check specs                 # parse and lint; exits 1 on any error
probata fmt specs                   # rewrite in the canonical layout
probata fmt --check specs           # in CI: exits 1 if a file is not canonical
probata view specs --ref checkout   # the views as JSON, for a client to draw
probata coverage --root .           # who cites which rule, and the deletion test
probata validate --root .           # runs pending checks, then lists tests to write and what to judge
probata validate --list --root .    # only lists, runs nothing
probata judge c/rule met --kind adequate --reasoning "…" --nearest-wrong "…"   # on demand, records nothing
probata status --root .             # what passed, failed, went stale or is not verified
probata context src/checkout/       # what applies to some code before working on it
```

- Run `check` while you write. Warnings (`W…`) do not fail the command; errors (`P…`) do.
- When you add a rule, write the test that cites it with its method in the same change: `validate`
  lists it as `untested` until you do.
- Run `fmt` before committing. The layout has no options: two-space indent, one fact per line,
  every block unfolded even when it holds one fact, no aligned columns. Comments are kept.
- Before a pull request whose specs or code changed, have someone who did not write it run a
  round (`validate`, `judge`; the skill `skills/probata-validation/SKILL.md` guides an
  agent through it). Its results reach the remote's ledger by themselves.
- `view`, `coverage`, `validate`, `judge` and `status` refuse to run while `check` finds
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

Next: the [reference](reference.md) lists every construct, command, file format and diagnostic.
