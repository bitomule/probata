# Probata reference

This is the complete reference of the Probata language and of the reference tool, `probata`, as
implemented in `src/`. When this document and the code disagree, the code is right and this
document has a bug. For a tutorial, read the [guide](guide.md) first.

Contents:

1. [Files and components](#1-files-and-components)
2. [Lexical rules](#2-lexical-rules)
3. [Names and references](#3-names-and-references)
4. [Top-level declarations](#4-top-level-declarations)
5. [Rules](#5-rules)
6. [Machines](#6-machines)
7. [Types and literals](#7-types-and-literals)
8. [Namespaces and resolution](#8-namespaces-and-resolution)
9. [Formatter](#9-formatter)
10. [Command line](#10-command-line)
11. [`spec:` marks](#11-spec-marks)
12. [Coverage](#12-coverage)
13. [Views JSON (`probata.views/0`)](#13-views-json-probataviews0)
14. [Ledger](#14-ledger)
15. [Diagnostics](#15-diagnostics)
16. [Graph JSON (`probata.graph/0`)](#16-graph-json-probatagraph0)
17. [Change marks (`--against`)](#17-change-marks---against)

## 1. Files and components

- A spec file has the extension `.probata`, or is one of the files of a component written as
  Gherkin ([below](#gherkin-toml-and-markdown-files)).
- Its first statement is `component <id>;`, or the block form `component <id> { … }` (§4), which
  also holds the component's ownership. Everything in the file belongs to that component.
  Another `component` statement later in the file is an error (`P021`); a file whose first
  statement is something else is an error (`P020`), and so is a file with no statements at all.
- Several files may declare the same component. They are merged into one component, in the order
  the files are read (paths sorted). All of them share one namespace (§8).
- When the tool is given a folder, it reads every `.probata` file under it, recursively, skipping
  folders whose name starts with `.`, folders named `target` or `node_modules`, and what the
  `.gitignore` and `.probataignore` files of the project ignore (see [Files and bytes](#files-and-bytes)).

### Gherkin, TOML and Markdown files

A component may be written as Gherkin instead of `.probata`. The two formats live in one project
and give one model: a `.feature` file and its companions read as the rules, machines and decisions
a `.probata` file would, with the same fingerprints. `fmt`, `rename --title` and the language
server work on `.probata` files only; `rename --to` does not rewrite references in the other
formats.

| File | Is |
|---|---|
| `<name>.feature` | One component: the `Feature`, whose id is the slug of its title. |
| `probata.toml` | The project's methods and runners. Read wherever it is under the specs. |
| `<name>.toml` | Beside `<name>.feature`: that component's dependencies, exemptions, terms, boundaries and machines. A TOML file with no feature of its name beside it is not read. |
| `adr/<id>.md` | An ADR of the feature in the folder above `adr/`; its id is the file's name. |

**Feature.** A `Scenario`, `Example` or `Scenario Outline` is a rule whose id is the slug of its
title. A `Rule:` is a parent rule: the scenarios under it are its children, and its `Background`
is its `given`. `Given` steps are `given`, a data table following the step it belongs to; one
`When` or `Then` step is the text of `when` or `then`, and several are a list (§5). An `Examples`
table is `examples`. Cells are written between `|` with single spaces, as in `| kg | price |`:
the text of a table is part of the rule's meaning, so a `.probata` table with aligned columns has
another fingerprint than the same table in a `.feature`. The keywords come in the language of the
`# language:` line (`Característica`, `Regla`, `Escenario`, `Dado`, `Cuando`, `Entonces`).

Gherkin puts a feature's own scenarios before its `Rule`s, so a feature's rules are read in that
order. A `Background` outside a `Rule` is `G004`: it has no rule to be the `given` of. Steps go
`Given`, `When`, `Then` (`G003`); a doc string is `G005`; a table on `When` or `Then`, or a cell
with `|`, is `G006`; a second `Examples` is `G007`.

**Methods.** A tag that names a declared method is part of the scenario's `verify`, in the order
of the tags of the `Feature`, the `Rule` and the scenario, each once. Other tags (`@wip`) are not
Probata's. A `Rule`'s tags are inherited by its scenarios; the `Rule` itself is verified only when
it has a contract of its own (below).

**Tags with a value.** `@spec:<component>.<name>` on a `Feature` makes the feature one rule of that
component instead of a component of its own: the rule `<name>`, whose `Background` is its `given` and
whose scenarios are the rules under it (a `Rule` inside it is `G015`: a rule has two levels). Several
features may name one component. `@id:<id>` on a scenario or a `Rule` is its id in place of the slug of
its title (lowercase letters, digits, dots and hyphens, `G016`), so retitling it keeps its reference,
its fingerprint and its ledger. `@decision:<id>` is an item of `rests on`, inherited by the scenarios
below it like any other tag.

**Description lines.** A line of a scenario's description written `Key: value` is one item of the
list property of that name: `Rests on`, `Criteria`, `Crosses`, `Assets`, `Evidence`. A `Rule`'s
description may also give `When:` and `Then:`, the contract of the parent rule itself, which Gherkin
gives no steps. Keys are always English. Any other line is prose. A key with no value is `G009`.

```gherkin
@unit
Feature: Checkout

  @manual
  Scenario: Buyer completes purchase
    Rests on: hold-payments
    When the buyer confirms the item arrived as described
    Then the transaction closes and the held payment reaches the seller within one day

  @unit
  Rule: Shipping price
    When: a basket is checked out
    Then: shipping is charged by the parcel's weight and the basket's total

    Scenario: Heavy parcels
      When the parcel weighs more than 30 kg
      Then shipping costs 12 €
```

**`probata.toml`.**

```toml
[method.unit]
uses = "bazel/test"

[method.review]
judged = "agent"        # or "person", "capture", "video"; `by = "person"` for the last two

[runner.unit]
path = "tools/unit"     # every other key is a setting, as in `runner unit "…" { … }`
```

**`<name>.toml`.** `depends = ["pay"]` and `exempt = ["BUILD.bazel"]` are lists; `[term.<id>]`
has `says`; `[boundary.<id>]` has the properties of §4, where a consumer that is not a component is
`{ outside = "any client" }` and the other names are bare; `[machine.<Name>]` has `verify`, `states`
(`"placed*"`, `"delivered!"`) and `transitions`, each `{ event, from, to, guard? }` with `from` a
name or a list. Tables are read in the order written.

```toml
[machine.Order]
verify = ["unit"]
states = ["placed*", "paid", "cancelled!"]
transitions = [
  { event = "pay", from = "placed", to = "paid" },
  { event = "cancel", from = ["placed", "paid"], to = "cancelled", guard = "before shipping" },
]
```

**`adr/<id>.md`.** Front matter between `---` lines gives `title`, and optionally `supersedes` and
`component` (needed when several features share the folder); the Markdown after it is the body.

```markdown
---
title: Hold the buyer's payment until the item arrives
---
The shop holds the buyer's payment until the buyer confirms…
```

A file that is not Gherkin is `G001`; a TOML file that does not parse, `G010`; a key or table
those files do not hold, `G011`; a bad ADR, `G012`; a feature with no usable title, `G002` or
`G013`; a component's TOML file with no feature of its name, `G014`.

When no spec paths are given, CLI commands use the project's `specs/` directory
if it exists. Otherwise they search the project root. Explicit paths take precedence.
The test index covers every file that counts under the chosen root.

### Project verification methods

```probata
component formatting;

method unit uses bazel/test;
method cli;

rule "Formatting is stable" {
  when: "A developer formats a valid spec twice"
  then: "The second run leaves the file byte for byte as it was after the first run."
  verify: [unit, cli]
}
```

A method can be declared once anywhere in the loaded specs. No executable is needed.
`method unit uses bazel/test;` binds the method to an installed package, here
[`extensions/bazel`](../extensions/bazel/README.md). A rule requires non-empty `when` and `then`
texts and a non-empty `verify` list. All listed methods are required. The title supplies the
rule's id, its slug (§5).

A test comment such as `// spec: formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/formatting-is-stable [unit]` supplies
one link. The bracketed method must match exactly. A bare reference supplies no method.
Only files that count (see [Files and bytes](#files-and-bytes)) supply links.

`probata validate` reports each rule and method pair once, with each matching location.
In JSON, `method` names the method, `kind: untested` means the link is missing and
`kind: unrun` means it exists but execution evidence is missing. Both are pending
(exit 1). With a configured runner, `test` names a pending execution. Once every
automated method passes the rule passes; an adequate review of its tests is made on
demand (`judge --kind adequate`) and never recorded. The reserved
method `manual` must be declared and gives a nonblocking reminder. A project can
bind a runner with `runner cli "path/to/executable" { command: ["make", "test"] }`.
See the [method protocol](method-protocol.md) and [runtime contract](contracts/runtime.md)
for execution, staleness and review.

### Decision records and CI

See [architecture decision records](contracts/language.md#append-only-architecture-decision-records).
The optional `probata check --against REV` reports P125 when an existing ADR
is removed or edited. Use a new record with `supersedes` to revise a decision.
See [CI exchange](method-protocol.md) for `validate --report NEW_FILE` and
`validate --import TRUSTED_FILE`. The latter imports method results without test
execution. For runner discovery see [Bazel](../extensions/bazel/README.md).

## 2. Lexical rules

### Whitespace and statements

Whitespace and line breaks carry no meaning. A file is a sequence of statements of two forms:

- a **fact**: `head… ;`
- a **block**: `head… { statements }`

Every fact ends with `;`, including the last one in a block. A `;` right after a closing `}` is
accepted and dropped (`machine M { … };` is valid; `fmt` removes the `;`). A `;` on its own is
also dropped.

### Tokens

| Token | Form |
|---|---|
| Punctuation | `;` `{` `}` `[` `]` `,` `:` `\|` `=` `->` |
| String | `"…"` (see below) |
| Word | Any run of other non-whitespace characters, up to whitespace, punctuation, `"` or `#`. A word stops before `->`. |

Words include identifiers, keywords, numbers with units (`1.5GB`, `10%`), paths and globs
(`src/checkout/`, `docs/captures/*.png`), and marked states (`unstarted*`, `completed!`). The
characters `/ . * ! ? % -` (except a `-` followed by `>`) are ordinary word characters.

A colon normally ends a word, with one exception: a colon between an all-digit word and a digit
stays inside the word, so `09:58` is one word (a `Time` literal).

### Comments

`#` outside a string starts a comment that runs to the end of the line. Comments are not part of
the model. A comment alone on its line is attached to the statement that follows it; a comment
after a statement on the same line stays on that line. `fmt` keeps both (§9).

Because `#` always starts a comment outside strings, quote a path that contains `#`.

### Strings

- A string is enclosed in `"` and must end on the same line (`P001` otherwise).
- Escapes: `\"` is a double quote and `\\` a backslash. A backslash before any other character is
  kept as is (`"\n"` is the two characters `\` and `n`).
- Strings are plain text. Backticks are often used to mark code inside them; Probata gives them no
  meaning.

### Text

Quoted text is plain text. Backticks are often used to mark code inside it; Probata gives them no
meaning. A rule's fingerprint (§14) covers every property of the rule, so changing a text re-opens
what rests on it.

### References inside texts

`[[reference]]` inside a text names another part of the spec: `then: "after [[Order/deliver]] the
payment is on its way"`. The reference is everything between `[[` and the next `]]`, trimmed.
`check` resolves each one from the text's component (§3) and reports one that names nothing
(`P093`); a reference to another component needs `depends on` (`P091`).

`[[…]]` is read in a term's `says` and in the text properties of a rule (`when` and `then`). It is
never read in an ADR's title or body, which are opaque.

A term is there to be cited: a term that no `[[…]]` names is warning `W107`.

## 3. Names and references

| Name | Rule | Used for |
|---|---|---|
| kebab-case ID | Starts with `a`–`z`; only `a`–`z`, `0`–`9` and `-`; no trailing `-`; no `--`. | components, terms, ADRs, methods, states, events |
| rule ID | The slug of the rule's title (§5). | rules |
| type name | Starts with `A`–`Z`; only ASCII letters and digits. | machines |

A name that breaks its rule is `P011`.

References:

| Reference | Names |
|---|---|
| `component/id` | A rule, term, machine or ADR of a component (`checkout/shipping-price`, `checkout/hold-payments`). A child rule's id is its parent's followed by the slug of its own title: `checkout/shipping-price/heavy-parcels`. |
| `component/Machine/event` | The transitions of a machine that share an event (`checkout/Order/pay`). |

Inside its own component, a reference may leave out the component: `shipping-price`,
`Order/pay`. That short form is accepted in `[[…]]` (§2) and in `rests on`; a `spec:` mark (§11),
`view --ref` and `judge` always take the full form.

`spec:` marks accept `component/rule` and `component/Machine/event`, each with an optional
`[method]`. `view --ref` (§10) accepts any of the references above.

## 4. Top-level declarations

After `component`, a file holds any number of the declarations below, in any order: `depends on`,
`exempt`, `method`, `runner`, `term`, `rule`, `machine` and `adr`. Any other
keyword is `P016`.

### `component`

```probata
component checkout;
```

Exactly two tokens: the keyword and a kebab-case ID. Or the block form, written without `;`,
which holds what the component leaves out and depends on:

```probata
component checkout {
  exempt "BUILD.bazel"
  depends on app
}
```

Each entry starts with `exempt` or `depends` and means what the statement of the same name
means (below); anything else in the block is `P110`. `owns`, `owns not`, `owns rest`, `scope` and
`regenerates` no longer exist and are `P016`: a file says which component or rule it implements
with an `implements:` mark (§11).

### `depends on`

```probata
depends on app;
```

Exactly `depends on <component>;`. A component may cite the rules, ADRs and other parts of another
component only if it declares `depends on` that component. Citing one without it is `P091`; the
message names the line to add. Citations are `rests on` with `component/adr` or `supersedes` with
`component/adr`, and a `[[component/…]]` reference in a text.

- Any other form, a component that depends on itself, or the same `depends on` twice is `P090`.
- A component that does not exist is `P092`; the message lists the known ones.
- A `depends on` that nothing in the component cites is warning `W106`.

Dependencies need not be acyclic. This declaration grants permission to
reference another component in a specification. It establishes no permission
or prohibition on imports in the implementation. See [boundaries](boundaries.md).

### `method`

```probata
method unit;
method cli uses bazel/test;
method manual;
method look judged capture;
method demo judged video by person;
method review judged person;
```

Declares a way of proving a rule, by name. A method is declared once anywhere in the loaded
specs, with a kebab-case name (`P119` otherwise). `uses <package>/<capability>` binds it to an
installed package of the project's extensions (`extensions/bazel` offers `bazel/test`); without
`uses`, a `runner` can still supply an executable. `manual` is reserved: a method a person checks,
which gives a reminder and has no runner and no ledger pass.
A method's name carries no meaning of its own and no method ranks above another: a rule requires
every method its `verify` lists, and the reviewer judges whether their combined evidence
demonstrates the rule.

`judged <kind> [by <judge>]` declares a judgment method: a judge records a verdict with
`probata judge --method` (§10) instead of a runner running a test. The kind says what the judge
looks at: `capture` and `video` look at the rule's `evidence` files; `agent` and `person` read the
rule and its code. A capture or a video is judged by an agent unless it says `by person`; an agent
or a person method is judged by itself and takes no `by`. A judgment method takes no `uses` or runner, `manual` cannot be
one, and a machine's `verify` cannot list one: its events are proved by tests (`P119`). Obligation,
criteria, evidence and judge stay apart: the rule's `verify` asks for the judgment, its `criteria`
say what is judged, its `evidence` what is looked at, and the method who judges.

### `runner`

```probata
runner e2e "tools/e2e.sh" {
  timeout: "10min"
}
```

`runner <method> "<path>"` binds an automated method to a local executable that speaks the
[method protocol](method-protocol.md). The method must be declared and not `manual`, a method has
one runner, and the path is relative to the root, without `.` or `..` (`P117`, `P119`). The
optional settings block holds `name: value` properties. The host reads `inputs` (a list of
relative paths or globs whose changes re-open the check), `selectors` (more such paths),
`timeout` (`"90s"`, `"10min"` or `"2h"`, more than zero, one hour by default) and `hang` (the
same form, four hours by default: the bound of the whole call when the extension applies
`timeout` to execution alone, [method protocol](method-protocol.md)); every other setting is
sent to the runner as JSON. 

### `boundary`

```probata
boundary method-execution {
  title: "Method execution"
  consumers: [runners, "any compatible runner"]
  operations: [resolve, run]
  events: [result-reported]
  data: [ledger]
  writers: [host]
  contract: "docs/method-protocol.md"
  compatibility: "Fields are only added; a runner of probata.methods/1 keeps working"
}
```

A contract the component provides: what a consumer can rely on when the provider is replaced
([boundaries](boundaries.md)). The component that declares it is its provider. Its properties:

| Property | Value | Notes |
|---|---|---|
| `title` | non-blank text | Required. |
| `consumers` | a non-empty list: a component by name, or an outside consumer as quoted text | Required. A name that is no component is `P141`. |
| `operations`, `events`, `data` | non-empty lists of kebab-case names | What crosses it; at least one of the three. A name appears once across them. |
| `writers` | a non-empty list of components | Who may write its `data`; only with `data`. Without it, the provider alone. A name that is no component is `P141`. |
| `contract` | a quoted path relative to the root | Optional. The authoritative representation (a schema, a protocol document); coverage reports `C014` when it is not a file that counts. |
| `compatibility` | non-blank text | Required. What stays compatible and how a consumer detects a break. |

Anything else, a missing required property or a malformed value is `P140`. A boundary's id shares
the namespace of the component's rules, machines, terms and ADRs (`P070`). A rule promises a
crossing with `crosses` (§5); a crossing that no rule crosses is warning `W111` at the boundary.

### `exempt`

```probata
exempt "BUILD.bazel";
```

Exactly `exempt <path>;`. The path is a word or a quoted string: an exact file, a folder ending in
`/` (everything under it), or a glob (`*` within one segment, `?` one character, `**` any number of
segments). It is relative to the coverage root (§12), without a leading `/`, `.` or `..` (`P010`).
Any other form is `P017`. Exempt files are left out of the deletion test (§12). `exempt` is
declared in a component, but it applies to files whatever component they implement.

### `term`

```probata
term peak {
  says "The most disk a node took in one run, kept per project.";
}
```

A block with a kebab-case ID holding exactly one `says "…";`. Any other fact is `P013`; a missing
`says` is `P014`. A term earns its place where a text cites it as `[[peak]]` (§2); a term nothing
cites is warning `W107`.

### `adr`

```probata
adr hold-payments {
  title: "Hold the buyer's payment until the item arrives"
  body: """
The shop holds the buyer's payment until the buyer confirms the item arrived as described: a buyer
pays a stranger only when someone else holds the money.
"""
  supersedes: "older-adr-id"
}
```

An architecture decision record: the reason behind several rules, written once. Rules cite the
ADRs they rest on with `rests on` (§5).

| Property | Count | What it holds |
|---|---|---|
| `title` | exactly one | A non-blank, single-line quoted text. |
| `body` | exactly one | A non-blank text: an ordinary quoted string, or a literal between three double quotes (`"""`) that keeps whitespace, newlines and quotes as written (Markdown). |
| `supersedes` | at most one | The quoted ID of the ADR this one replaces: local, or `component/id` with `depends on`. |

- An ADR with a missing or blank `title` or `body`, or any other property, is `P094`; a property
  given twice is `P116`; an unclosed `"""` is `P001`.
- Status is never written. An ADR is `accepted`, or `superseded` when a later ADR supersedes it,
  and a superseded ADR's `superseded_by` names its immediate successor.
- A `supersedes` that names no ADR, the ADR itself, one that closes a cycle, or an ADR that
  another one also supersedes is `P095`.
- Title and body are opaque text: no `[[…]]` is read in them.
- ADRs share the component's namespace with terms, rules and machines (`P070`).
- The meaning of every ADR a rule rests on is part of that rule's meaning, and so of its checks and judgments (§14).
- `probata check --against <git-rev>` reports `P125` when an ADR that existed at that revision is
  removed or edited: append a successor instead.

### `rule` and `machine`

See §5 and §6.

### The `<id> { … }` form

`term`, `machine` and `adr` take exactly one name and a block. `rule` takes a quoted title and a
block. Missing the name, adding extra words, or ending with `;` instead of a block is `P012`.

## 5. Rules

```probata
rule "Shipping price" {
  when: "a basket is checked out"
  then: "shipping is charged by the parcel's weight and the basket's total"
  verify: [unit]
  rests on: ["hold-payments"]

  rule "Heavy parcels" {
    when: "the parcel weighs more than 30 kg"
    then: "shipping costs 12 €"
    verify: [unit]
  }
}
```

`rule "<Title>" { … }`, written without `;`; braces delimit the body and whitespace carries no
meaning.

- **The title is the rule.** Its id is the title's slug: lowercase ASCII letters and digits,
  accented Latin letters without their accent, every other run of characters one `-`
  (`"Free over 50"` → `free-over-50`, `"Pago en línea"` → `pago-en-linea`). `spec:` marks cite that id
  (`spec: checkout/shipping-price/free-over-50 [unit]`), and it shares the component's namespace with every other
  declaration (`P070`). A title with no letter or digit is `P110`.
- **Properties** are `<name>: <value>`; the name is every word up to the colon, so `rests on` is
  one. Each appears once (`P116`), and a name not listed below is `P112`.

| Property | Value | Notes |
|---|---|---|
| `given` | a non-empty list of steps: texts, each optionally followed by a table | Optional. What holds before `when`, in order. A table belongs to the step before it (`P120`). |
| `when` | non-blank text, or a non-empty list of them, one per step | The condition. Required (`P113`, `P114`). |
| `then` | non-blank text, or a non-empty list of them, one per step | What must happen. Required. |
| `verify` | a non-empty list of distinct declared method names, unquoted: `[unit, flow]` | Every listed method is required. Required (`P113`, `P119`). |
| `examples` | a table: a header row and at least one more | Optional. Each `<name>` in `when`, `then` or `given` names one of its columns (`P122`); the rule holds for every row. Without `examples`, `<name>` is plain text. |
| `rests on` | a non-empty list of distinct quoted ADR ids, local or `component/id` | Optional. Each must name an ADR (`P096`); one that is superseded is a warning (`W110`) naming its successor; another component's needs `depends on` (`P091`). |
| `criteria` | a non-empty list of non-blank texts | What a judge checks. Required when `verify` lists a judgment method, and only then (`P123`). |
| `crosses` | a non-empty list of quoted `boundary/name` or `component/boundary/name` | Optional. The operations, events or data of a boundary (§4) the rule promises. One that names nothing is `P142`; another component's needs `depends on` (`P091`). |
| `assets` | a non-empty list of quoted paths or globs relative to the root, without `..` | Optional. The approved design resources the rule must match (`P126`). The content of every file they match is part of the rule's meaning: a new version reopens its tests and judgments, and a capture or video judge reads them beside the evidence. A pattern that matches no file stops `validate` (exit 2). A file it matches that cannot be read leaves every check of the rule missing, naming the file, and `judge` refuses until it is back. |
| `evidence` | a non-empty list of quoted paths or globs relative to the root, without `..` | The files a capture or a video judge looks at. Required when `verify` lists one, and only then (`P124`). |

- **Tables** are triple-quoted text with one `| a | b |` row per line; every row has the same
  number of cells (`P121`). Views and the graph give `given` as `[{ "text", "table"? }]` and
  `examples` as `{ "columns", "rows" }`, cells as text, and take both out of `properties`.

```probata
rule "Heavy parcels" {
  given: ["a basket", """
    | item | kg |
    | lamp | 31 |
  """]
  when: "the parcel weighs <kg> kg"
  then: "shipping costs <price>"
  verify: [unit]
  examples: """
    | kg | price |
    | 31 | 12 €  |
  """
}
```

- **Child rules.** A rule may hold nested `rule "Title" { … }` blocks after its properties. A child's
  id is its parent's id, `/`, and the slug of its own title, and its parent is recorded:
  `shipping-price/heavy-parcels` has `parent` `checkout/shipping-price`. Any other block in a rule is `P110`.
- **Background.** A parent's `given` steps come first in each of its children, the farthest
  ancestor's first (`background` in views and the graph), and are part of what each child means:
  changing them reopens the children.
- **A parent that only groups.** A rule with child rules and no property but `given` is a heading:
  it needs no `when`, `then` or `verify`, and its children prove it. Any parent also gets a
  composition judgement of its own contract and the contracts of its direct children (§10,
  `judge`).

Values are text, whole numbers, `true`/`false`, bare names and lists (§7).

## 6. Machines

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

A `machine` has a type name and holds:

- **`verify`**: `verify: [unit];`, required (`P113`): the methods that prove its events. Each
  event is a check of each listed method, cited as `component/Machine/event`, and run like a rule. An unknown or repeated method is `P119`.
- **`states`** — `states a*, b, c!;`: state names separated by commas. A trailing `*` marks an
  initial state and a trailing `!` a final one. A state can be both (`a*!` or `a!*`): the machine
  may start already done. Any token other than a name or a comma is `P061`. Names are kebab-case
  (`P011`); a name declared twice is `P060`, and the repeated one is ignored. A machine without
  `states` is `P064`.
- **transitions** — `event: from -> to;`, `event: a | b -> to;`, optionally followed by a guard
  `[label]`. The event is kebab-case. Any other fact is `P062`; anything after the target other than
  one non-empty `[…]` is `P063`.

The guard is a text label built from the words between the brackets, never evaluated. It tells
apart transitions of the same event from the same state. (It is a sequence of tokens, not a
string: `#` inside it starts a comment.)

Checks:

| Check | Code |
|---|---|
| No initial state | `P065` |
| A source or target is not a declared state | `P066` |
| A transition leaves a final state | `P067` |
| The same event from the same state with the same guard twice | `P068` |
| A state cannot be reached from any initial state | `W104` |
| A non-final state has no transition out | `W105` |

A word `states` followed by `:` is a transition whose event is `states`, not the states list.

Tests cite transitions by event, `component/Machine/event` (§11). An event whose transitions carry
different guards cannot be cited (`C003`): give each transition its own event when a test needs
to tell them apart.

## 7. Property values

A property (§4 `runner` settings, §5 rules) is `<name>: <value>`. A value is one of:

| Value | Written | Example |
|---|---|---|
| Text | a quoted string, or triple-quoted text over several lines | `"a basket is checked out"` |
| Number | a whole number, optionally signed | `3`, `-3` |
| Boolean | `true` or `false` | `true` |
| Name | one bare word | `unit` |
| List | `[a, b, …]` of any of these, nested or empty | `[unit, flow]`, `["hold-payments"]` |

Anything else is `P110`. A value of the wrong kind for its property is `P114` for `when` and `then`,
which take text or a list of texts, and `P119` for `verify`, which takes bare names: a quoted method name is not a name. Value kinds are never
guessed: `"unit"` and `unit` are different values. There is no expression language.

## 8. Namespaces and resolution

- **Components** are global: the same ID in two files is the same component. A component sees
  another one's names only through `depends on` (§4).
- **Inside a component**, terms, rules, machines and ADRs share one namespace across all
  the component's files. A rule's id is the slug of its title, and a child rule's id is its own
  slug, so a child shares the namespace with its parent. A second declaration with an ID already
  used is `P070`, reported at the later declaration (by file order, then line) and pointing at the
  earlier one.
- **Methods and runners** are global to the project: a method name is declared once (`P119`), and
  a method has one runner.
- **Inside a machine**, state names are unique (`P060`). Events may repeat with different sources or
  guards.

## 9. Formatter

`probata fmt` has one layout and no options. It works on the syntax tree, so it formats files that
have model errors, but not files with syntax errors (`P001`–`P004`). Formatting never changes the
model, and formatting twice gives the same result.

- Two-space indentation; one statement per line; every fact ends with `;`, except the properties
  of a rule, an ADR or a runner and the entries of a component block, which have none.
- Child rules follow the properties after a blank line. The body of an ADR written between `"""` is kept as written.
- Every block opens with `{` at the end of its head line and closes with `}` on its own line, even
  when it holds one fact, so lengthening a text never changes the block's layout.
- A stray `;` after a `}` is removed.
- Tokens are separated by one space, except: no space before `;`, `,`, `:` or `]`, and none after
  `[`. So `[ under the limit ]` becomes `[under the limit]` and `empty|full->full` becomes
  `empty | full -> full`.
- Strings are rewritten with `\"` and `\\` escapes.
- At the top level, a blank line goes before and after every block. Between two facts, a blank line
  is kept if the author left one. Inside blocks, a blank line the author left between statements is
  kept. Several blank lines become one. There is never a blank line right after `{` or right before
  `}`.
- Comments are kept as `# text`. Own-line comments stay before the statement they precede, with a
  blank line kept where the author left one; trailing comments stay at the end of their statement's
  line, after two spaces. A comment after `{` on the head line becomes the first own-line comment
  inside the block. Comments before a closing `}` stay at the end of the block. Comments at the end
  of the file come after one blank line.
- Columns are never aligned, so a change never touches neighbouring lines.

## 10. Command line

```text
probata check [paths…] [--root dir] [--against git-rev]
probata fmt [--check] [paths…]
probata view [paths…] [--ref reference] [--against git-rev] [--root dir]
probata graph [specs…] [--root dir] [--against git-rev]
probata context [specs…] [--root dir] (<path>… | --component <id> | --changed [<base-rev>]) [--json]
probata coverage [specs…] [--root dir] [--json]
probata validate [specs…] [--root dir] [--json] [--why] [--list | --all] [--report new.json | --import trusted.json]
probata judge <component/unit> <met|unmet> --kind adequate|composition --reasoning TEXT --nearest-wrong TEXT [--json] [--root dir] [specs…]
probata judge <component/rule> <met|unmet> --method NAME --by agent|person --reasoning TEXT [--json] [--root dir] [specs…]
probata rename <component/rule> (--title TEXT | --to <component/rule>) [--root dir] [specs…]
probata extensions [--root dir] [--json]
probata install <folder> [--root dir] [--replace]
probata status [specs…] [--root dir] [--json] [--strict]
probata merge-ledger <base> <ours> <theirs> [path]
probata register-merge-driver [program] [--root dir]
probata lsp
probata version
```

Every command takes `--help` or `-h`: it prints that command's usage and exits 0 without doing
anything else. `probata --help` and `probata help` list every command; `probata help <command>`
prints that command's usage, and exits 2 when there is no such command. `probata verify` is gone: it exits 2 and names `validate`, which runs
the pending checks and lists what is left.

Spec paths default to `specs/` if present, otherwise the project root. Folders are searched for `.probata` files as described in §1. Under
`bazel run`, the tool changes to the directory where the command was typed
(`BUILD_WORKING_DIRECTORY`), so relative paths are the user's:

```sh
bazelisk run //:probata -- check examples/shop
```

Any other first argument, or none, prints the usage to stderr and exits `2`.

### `check`

```text
probata check [paths…] [--root dir] [--against git-rev]
```

Reads every file, builds the model, and runs all checks: syntax, structure, names, methods,
machines, namespaces and references. With `--against <git-rev>` it also compares the ADRs with
the specs at that revision and reports `P125` for one that was removed or edited (§4, `adr`).
It also warns when two methods run the same runner with the same settings, other than `inputs`
and `selectors` (`W113`; without such settings each method runs only the tests marked with it).
Prints every diagnostic as

```text
<file>:<line>:<col>: error[<code>]: <message>
<file>:<line>:<col>: warning[<code>]: <message>
```

sorted by file and position, then a summary line with the number of files, components, rules,
machines, terms, errors and warnings.

| Exit | When |
|---|---|
| 0 | No errors (warnings allowed). |
| 1 | At least one error. |
| 2 | No `.probata` file found. |

### `fmt`

Rewrites every file not already in the canonical layout (§9) and prints `formatted <file>` for
each. With `--check`, it rewrites nothing and prints the name of each file that is not canonical.
Files with syntax errors are reported on stderr and left untouched.

| Exit | When |
|---|---|
| 0 | Every file was or is now canonical (also when no file is found). |
| 1 | A file could not be read, parsed or written; or, with `--check`, a file is not canonical. |

### `view`

Prints the views of the model as JSON (§13). With `--ref <reference>`, keeps only the views that
the reference names, that sit under it, or that contain it:

- `--ref checkout` keeps everything of the component, including its glossary.
- `--ref checkout/shipping-price` keeps the rule view of that rule; a child rule is cited the same
  way (`--ref checkout/shipping-price/heavy-parcels`).
- `--ref checkout/peak` (a term) keeps its glossary.
- `--ref checkout/Order` or `--ref checkout/Order/pay` (a machine or one of its events) keeps the
  state-machine view.
- `--ref checkout/hold-payments` (an ADR) keeps its decision view.

With `--against <git-rev>`, every component, rule, event edge and ADR is marked
against the specs at that revision (§17), removed items come back with their old content, and the
object carries an `against` summary. `--root` (default `.`) is where the files are read, to say
which tests the change re-opens.

| Exit | When |
|---|---|
| 0 | The JSON was printed. |
| 1 | `check` would report an error (the errors go to stderr), or no view matches. |
| 2 | `--against` names no revision git knows, or `git` cannot be run. |

### `graph`

```text
probata graph [specs…] [--root dir] [--against git-rev]
```

Prints the spec graph as JSON (§16): every component, every rule with its parent, the ADRs it
rests on, the files that implement it, the tests that cite it and its state; every ADR with its status; every
machine event; and every test with the methods it serves, their runners and state. Reads the specs (default `specs/` if present, otherwise the root). States and
tests come from the same code as `status`, over the files that count under `--root` (default `.`). With
`--against <git-rev>`, every item is marked against the specs at that revision (§17).
`renderers/web/review.html` draws it: the map of levels, and the change review.

| Exit | When |
|---|---|
| 0 | The JSON was printed. |
| 1 | A spec has an error (the errors go to stderr), or a ledger file cannot be read. |
| 2 | `--against` names no revision git knows, or `git` cannot be run. |

### `context`

```text
probata context [specs…] [--root dir] (<path>… | --component <id> | --changed [<base-rev>]) [--json]
```

What applies to some code before working on it, for an agent, an editor or a CI job: the
components whose `implements:` marks name the given paths (and the rules they implement or that cite them),
a named component, or what changed since the merge-base with `<base-rev>` (default: the upstream,
else `main`). For each: its rules with their key properties, how each is proven (its methods and the
tests that cite it) and its state (from the same code as `status`; `null` is never given: files that cannot be read are an error), the
ADRs they rest on, the rule titles of the components it depends on, and, for paths, what a
change to those files reopens (method passes whose fingerprints
hash them, computed without changing anything). Files no spec covers are listed. Specs are the
`.probata` files given, or `--specs dir` (default `specs/` if present, otherwise the root). `--json` prints
`probata.context/0`, normative in [context.md](context.md). No hooks: integration is the
integrator's.

| Exit | When |
|---|---|
| 0 | The context was printed. |
| 1 | A spec has an error, an unknown `--component`, or a ledger file cannot be read. |
| 2 | Usage error (no scope, or more than one), `--changed` outside git, or a revision git does not know. |

### `coverage`

Reads the specs (default `specs/` if present, otherwise the root), then measures the files that count under `--root` (default
`.`). Prints the report described in §12, or, with `--json`, the report as JSON.

| Exit | When |
|---|---|
| 0 | No coverage error (warnings such as `C008` allowed). |
| 1 | A spec has an error (nothing is measured), or the report has at least one error (`C…`). |
| 2 | The root cannot be read. |

Spec paths are relative to the current directory; `exempt` paths are
relative to `--root`.

### `validate`

```text
probata validate [specs…] [--root dir] [--json] [--why] [--list | --all] [--report new.json | --import trusted.json]
```

Runs the pending `test` checks through their runners (see [Running checks](#running-checks)), then
lists every item that is still not valid at the current fingerprints (§14), as one round of work:
what is left needs a test that does not exist yet, a judge or a person. With `--list` it runs
nothing and only lists, which is what a gate that may not start tests uses (the library's
`validate` with `Validation::List`).
With `--json` it prints `{ "status", "ran", "items" }`: `ran` holds each check run, with
`check`, `passed` and `detail` (empty with `--list`). Reads the specs (default `specs/` if present, otherwise the root) and measures the files that count under
`--root` (default `.`), like `coverage`.

What a test proves on its own is a **unit**: a rule (`component/rule`), or a machine event
(`component/Machine/event`). Each method a unit requires is a **check** of that unit, named
`component/rule[method]`. There are seven kinds of item:

| Kind | Subject | Valid when | What to read |
|---|---|---|---|
| `untested` | A check no test cites: no file has a `spec:` mark with that method. | A test cites it. Its author writes that test: no validator can. | The rule or machine event (`file:line`). |
| `unrun` | A check that a test cites but whose method has no runner. | The project declares a runner for the method (§4). | The test locations. |
| `test` | A check that a test cites and a runner runs. | The ledger holds a pass at its current fingerprint. | The test locations. |
| `manual` | A check of the reserved method `manual`. | Never: it is a reminder. It blocks nothing and records no pass. | The rule (`file:line`) and what it asks a person to check. |
| `judgment` | A check of a judgment method (§4). | Its latest judgment at the current fingerprint is `met` (`probata judge --method`). | The rule, its criteria and each evidence file, or the evidence pattern that matches no file; for an agent or a person method, the code it reads, or that there is no code to read; or a file it reads that cannot be read. |
| `composition` | A parent rule: one with child rules. | Its latest composition judgement at the current fingerprint is `met`. | The parent and each direct child (`file:line`). |

Each item is in one state: `missing` (nothing recorded yet), `stale` (recorded, but not at the
current fingerprint), `unmet` (judged or run `unmet` at the current fingerprint), `incomplete`
(an earlier run was interrupted), or `advice` (a `manual` item). The output lists one item per
line, kind, state, subject and `[method]`, with what to read below it, then a count. On the shop,
before anything ran:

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

A parent is offered as `composition` always: the author writes the missing tests first.
Adequacy is never an item: it is reviewed on demand with `judge --kind adequate`. A `validate`
that runs (without `--list`) removes the `adequate/` folders an earlier version recorded in the
ledger and names each one on stderr. When nothing is pending:

```text
clean: no automated checks or judgements pending
```

With `--json`, prints `{ "status": "clean" | "pending", "items": [{ "kind", "subject", "state",
"read": [..], "method", "changed": [..] }] }` on one line; `method` is absent for
`composition`. Only `manual` items never make the status `pending`.

A `stale` item carries `changed`: what was added, removed or changed since its newest entry
(§14), each `added|removed|changed <role> <id>`, such as `changed implementation src/shop/total.rs` or
`changed test tests/shop_test.rs`. `--why` prints the same lines under each item as
`why: …`. An entry recorded before Probata kept its inputs says `recorded before Probata kept its
inputs`.

#### Running checks

For each method with pending `test` checks, `validate` asks the runner to resolve them into tasks,
runs each task ([method protocol](method-protocol.md)) and writes a pass to the ledger (§14) for
each check that passes. Nothing runs when no `test` item is pending. A runner is trusted code and
runs with the caller's permissions.

| Option | Meaning |
|---|---|
| `--list` | Run nothing, only list. Takes neither `--all`, `--report` nor `--import`. |
| `--all` | Run every check, even one that already passed at its current fingerprint. |
| `--root <dir>` | The repository root to measure, run from and write under (default `.`). |
| `--report <file>` | Also write the complete method results to a new file for a CI job to exchange; never overwrites one. |
| `--import <file>` | Restore the passes and failures a trusted CI job reported for identical inputs, without running anything or importing a judgement. Takes neither `--all` nor `--report`. |

Before each task it prints `▶ <method> / <task> (<n> checks)` on stderr; then one line per check,
before the items still not valid:

```text
▶ unit / bazel-unit (2 checks)
✓ checkout/shipping-price/heavy-parcels[unit]  Bazel passed: //examples/shop:shipping_test
✓ checkout/Order/pay[unit]  Bazel passed: //examples/shop:order_test
```

The line ends with what the runner reported, `✗` instead of `✓` for a check that failed. A check
fails, and no pass is written, when its runner omits it, when a command cannot start, exits with
a status other than 0 or runs out of time, or when its fingerprint changed while it ran. A
response that repeats a check, names one that was not requested or breaks the protocol is
rejected whole and the checks stay pending; `validate` says why on stderr (`not run: …`) and still
lists what is left. Each run writes the complete results to `<root>/.probata/runs/results.json`,
which is never committed, and creates `<root>/.probata/.gitignore` with `runs/` when it does not
exist.

| Exit | When |
|---|---|
| 0 | Clean: nothing but `manual` reminders, and every check that ran passed. |
| 1 | At least one item is pending, a check that ran failed, or the checks or the import could not be run or recorded. |
| 2 | A spec has an error (the errors go to stderr), a ledger file cannot be read, a file of the root or an input of a check cannot be read (`missing or unreadable input`) or an asset or a runner input matches no file, or the options do not go together. |

### `judge`

```text
probata judge <component/unit> <met|unmet> --kind adequate|composition --reasoning TEXT --nearest-wrong TEXT [--json] [--root dir] [specs…]
probata judge <component/rule> <met|unmet> --method NAME --by agent|person --reasoning TEXT [--json] [--root dir] [specs…]
```

Records a validator's judgement of a unit, or, for `--kind adequate`, gives one on demand without
recording it: a rule, `component/rule`, or a machine event,
`component/Machine/event`, always in full form. The verdict is `met` or `unmet`. Positional
arguments after the verdict are spec paths (default `specs/` if present, otherwise the root).

- `--kind adequate` judges, on demand, that the tests citing the unit really check it, all its
  methods together. Its fingerprint covers the unit's meaning, the ADRs it rests on, the selection
  of runners and every test file that cites it. `--nearest-wrong` names the closest broken
  behaviour the tests would still accept. It prints the verdict, the fingerprint and what was
  read (`--json`: `{"ref", "kind", "verdict", "fingerprint", "read", "recorded": null}`), exits `1`
  when the verdict is `unmet`, and writes nothing: no ledger entry and no local record. No other
  command lists or waits for it.
- `--kind composition` judges that a parent rule and its direct children together say what the
  parent promises. It rests on the contract of the parent and of each direct child. `--nearest-wrong`
  names a possible gap between them.
- `--method NAME --by agent|person` records the judgment a judgment method of the rule asks for
  (§4, `method`). `--by` must be the method's judge. It rests on the rule's meaning (with its
  parents' `given` and the ADRs it rests on), its `criteria`, the method, its kind and judge, and
  the content of every file its `evidence` matches; each of those files and its hash go to the
  ledger entry as evidence. An `agent` or a `person` judgment also rests on the content of the code
  it reads, each file whole (`code`), which `validate` lists as `[<method>] code <file>`: the files marked `implements:` the
  rule, its component or a parent rule; when nothing is marked as implementing the rule, there is
  no code to read and the judgment is refused. It goes to `.probata/ledger/<component>/methods/<rule>/<method>.json`,
  like a test's pass. `validate` lists it as a `judgment` until it is recorded, again when any of
  those inputs changes, and as failed while it is `unmet`. A pending judgment does not hold back
  an `adequate` review of the rule's tests.
- `--reasoning` says what was read and why it holds or not. It is required, and so is
  `--nearest-wrong` for `adequate` and `composition`.

For a composition or a judgment, the fingerprint and verdict go to the ledger (§14). The reasoning, the nearest wrong behaviour, the
sources read and the time go, as one JSON line, to `<root>/.probata/runs/judgements.jsonl`, which
is never committed. Probata does not check who judged: the validation skill
(`skills/probata-validation/SKILL.md`) asks for someone who did not write the work.

A judgement is refused when:

- the reference is neither a rule nor an event, the verdict is neither `met` nor `unmet`, the kind
  is neither `adequate` nor `composition`, or `--reasoning` or `--nearest-wrong` is missing or empty;
- `adequate`: the unit lists no methods because its children prove it (judge its composition
  instead), or an automated check of it has not passed (`every automated method must pass before an
  adequate review`);
- `composition`: the rule has no child rules;
- a judgment: the rule lists no judgment method of that name, `--by` is not the method's judge,
  an `evidence` pattern matches no file, or, for an agent or a person method, there is no code to read, or an evidence or code file cannot be read.

A new judgement at the same fingerprint replaces the previous one.

```text
judged checkout/shipping-price composition met: examples/shop/.probata/ledger/checkout/composition/shipping-price.json
judged checkout/Order/pay adequate met at <fingerprint> (on demand: nothing recorded)
  read …
```

| Exit | When |
|---|---|
| 0 | The judgement was written and the ledger path is printed, or an adequate review on demand is `met`. |
| 1 | An adequate review on demand is `unmet`, a spec has an error, the judgement was refused (`not judged: <reason>` on stderr), or a file cannot be read or written. |
| 2 | Missing arguments (usage on stderr), or a file of the root cannot be read. |

### `status`

Computes the state of every unit, rules and machine events, from the ledger against the present
(§14) and prints one line per unit, worst first, then a count per state:

```text
· checkout/Order/cancel              not verified (unit) — unit untested missing
· checkout/Order/deliver             not verified (unit) — unit untested missing
· checkout/Order/pay                 not verified (unit) — unit test missing
· checkout/Order/ship                not verified (unit) — unit untested missing
· checkout/shipping-price/free-over-50              not verified (unit) — unit untested missing
· checkout/shipping-price/heavy-parcels             not verified (unit) — unit test missing
· checkout/refund-window             not verified (unit) — unit untested missing
· checkout/shipping-price            not verified (unit, composition missing, checkout/shipping-price/heavy-parcels, checkout/shipping-price/free-over-50) — unit untested missing
! checkout/buyer-completes-purchase  manual (manual) — manual manual advice
1 manual checks

9 rules and events: 0 passed, 0 failed, 0 stale, 8 not verified
```

In brackets, what verifies the unit: the methods it requires, and for a parent
`composition <state>` and its child rules. After the dash, the reason it has
not passed.

With `--json`, prints the rows as `[{ "ref", "state", "by": [what verifies it], "why": text or null }]`,
in model order, where `state` is `failed`, `stale`, `not-verified`, `manual` or `passed`.

| Exit | When |
|---|---|
| 0 | No unit failed (with `--strict`: every unit passed or is a `manual` reminder). |
| 1 | A unit failed, or, with `--strict`, a unit did not pass. |
| 2 | A spec has an error, a ledger file cannot be read, a file of the root or an input of a check cannot be read or matches no file, as for `validate`. |

### `merge-ledger`

```text
probata merge-ledger <base> <ours> <theirs> [path]
```

The git merge driver for ledger files, called by git as `probata merge-ledger %O %A %B %P`. It
joins the two versions (§14) and writes the result into `<ours>`. The base is not read: the join of
two ledger files does not depend on it.

| Exit | When |
|---|---|
| 0 | The join was written. |
| 1 | Fewer than three arguments, a file cannot be read or written, or one side is not a ledger file Probata can read (`invalid_ledger`): not JSON, a field Probata does not know, a `format` other than `1` or a verdict other than `met`, `unmet` or `incomplete`. `<ours>` is left untouched, and git reports a conflict. |

### `rename`

```text
probata rename <component/rule> --title TEXT
probata rename <component/rule> --to <component/rule>
```

`--title` changes the title of a rule, which changes its reference. `--to` gives the rule a new
reference, in the same component or in another one. Either way `rename` rewrites the spec file,
every `spec:` and `implements:` mark that names the rule (except in `exempt` files), every
`[[reference]]` to it in other rules' texts, and moves its ledger files. A destination that already
holds results is refused and nothing is written; so is a non-UTF-8 file that names the rule.

`--to` is meant for specs that are inconsistent until the rename is done, so `check` errors `P093`
(a reference to a rule that does not exist) do not stop it; any other error does.

A `[[reference]]` is not part of a rule's meaning, so rewriting one never reopens the rule that
holds it. The rule's own meaning does not change either, but its fingerprints cover the files that
say they implement it: after a move to another component, results stay valid only if those files
name the new component or rule.

### `extensions` and `install`

```text
probata extensions [--root dir] [--json]
probata install <folder> [--root dir] [--replace]
```

`extensions` lists the extensions under `extensions/`: name, version, description, and each
capability with its `uses` name, what it says it does and the methods that use it. A folder whose
descriptor cannot be read, or that names another extension, is listed with its `problem` and the
command exits 1. `install` checks the descriptor of the extension in `<folder>` and copies it to
`extensions/<name>`; an installed one is replaced only with `--replace`. The copy goes first to a
staging folder beside it and is checked there: it refuses a link, copies no hidden file, and
needs every command the descriptor declares, executable, in the copy. Only then does it take the
place of the installed one, which is put back if the swap fails; a failed install changes nothing
and leaves no staging folder. Neither runs any command of an extension
([method protocol](method-protocol.md)).

### `register-merge-driver`

```text
probata register-merge-driver [program] [--root dir]
```

Routes the ledger of the repository at `--root` (default `.`) through `merge-ledger`. `program` is
the path of the `probata` binary git should call (default: the running binary); it is refused
unless `program --version` answers `probata …`. It sets, in that repository's git configuration:

```text
merge.probata-ledger.name    Probata ledger join
merge.probata-ledger.driver  <program> merge-ledger %O %A %B %P
```

and adds the line `.probata/ledger/** merge=probata-ledger` to `<root>/.gitattributes` when it is
not there; commit that file. The git configuration is not part of the repository: run the command once in every
clone. A merge done on GitHub does not run git merge drivers; update a pull request branch locally
so the ledger is joined.

| Exit | When |
|---|---|
| 0 | Registered (the message says whether `.gitattributes` changed). |
| 1 | The program does not answer as Probata, or the root is not a git repository. |

### `lsp`

A language server over stdio for any LSP editor. On every change it re-analyses all the `.probata`
files of the workspace (open buffers in place of their files on disk), so its diagnostics are those
of `check`. It also offers:

- **Formatting**: the `fmt` layout; nothing when the file has syntax errors.
- **Completion**: the keywords of the enclosing block; components after `depends on`; the
  properties of a rule (`when:`, `then:`, `verify:` and `rests on:`) and of an ADR; method names
  inside `verify: […]`; ADR ids inside `rests on: […]`; state names in transitions; and, after
  `[[` in a text, everything a reference can name.
- **Hover and go to definition** for terms, rules (by title or reference), methods, ADRs,
  machines, states and transitions (`Machine/event`, `component/Machine/event`).

Workspaces: by default the editor's workspace folder is one workspace. The client may pass
`initializationOptions.roots`, a list of folders relative to the workspace folder; each is then
analysed on its own, and a file belongs to the deepest root that contains it (a file under no root
is analysed with the others of its folder). The VS Code extension sends its `probata.roots` setting
here.

## 11. `spec:` marks

A test links itself to a rule or a machine event, and the method it exercises, with a mark in a
comment:

```text
// spec: checkout/shipping-price/heavy-parcels [unit]
# spec: checkout/shipping-price [unit, cli]
// spec: checkout/Order/pay [unit]
```

Rules for a mark, line by line:

1. The line contains `spec:`.
2. The text before `spec:` on that line, with trailing whitespace removed, ends with a comment
   opener: `//`, `//!`, `#`, `--`, `/*`, `/*!`, `*`, `<!--` or `;`. So `// spec:`, `/// spec:`,
   `//! spec:`, `/* spec:`, `/** spec:`, `/*! spec:`, ` * spec:`, `# spec:`, `## spec:`,
   `-- spec:`, `<!-- spec:` and `; spec:` are marks. `// TODO spec:`, `#! spec:` (a shebang),
   `let spec: Spec` and `"spec: a/b"` are not.
3. After `spec:` and any spaces, the mark is the next run of non-space characters, without a
   trailing comment closer (`*/`, `-->`), trailing `.`, `,`, `;`, `:` or `)`, and trailing `/`.
   If nothing is left, there is no mark.
4. A reference is made of ASCII letters, digits, `-` and `/`. A mark with any other character
   (`spec: checkout/shipping_price`) is not read; `coverage` reports it as warning `C008` rather
   than cut it short.
5. A line may hold several marks.

A reference must be `component/rule`, where `rule` is any rule, a child rule included, or
`component/Machine/event`, where `event` is an event of the machine whose transitions all have the
same guard. Anything else is a broken mark (`C003`). The reference may be followed by a bracketed
method name, `[unit]`, or a list of them: a mark proves a check only for the methods it names, so a
bare reference supplies no method and satisfies none (§10, `validate`). A mark on a parent rule does
not cite its children.

Production code links itself with `// implements: checkout/shipping-price`, on its own comment
line, using the same comment openers. Its references are components (`checkout`, all of the
component's rules) or rules (`component/rule`, the rule and its descendants), separated by spaces.
An unknown reference is `C011`. An implementation link is not a test: it supplies no result, and
only tells `context` and `graph` which code a rule rests on.

Marks are read from every file that counts under the coverage root, except `.probata` files, files
larger than 4 MiB, and files containing a NUL byte. The fingerprint of a file is another matter:
it leaves the references of marks out of every file that is valid UTF-8, those too ([ledger](#14-ledger),
the digest of a file).

## 12. Coverage

`probata coverage` answers two questions: which artifacts cite which rules, and how much code no
spec answers for (the **deletion test**: if this code were deleted, which spec would notice?).

It is deterministic: only the files that count (see [Files and bytes](#files-and-bytes)) are read, and their paths are
taken relative to the root.

### Membership

- A file belongs to the component its `implements:` marks name (a component or one of its rules).
  A file that implements two components is `C002`.
- Every `exempt` path must match at least one file that counts (`C004`).
- An exempt file holds no marks: its `spec:` and `implements:` lines are quoted text.

### The report

For every rule of every component:

- the artifacts (test marks) that cite the rule, as a count of files; a rule nobody cites is shown
  as `— no artifact cites it`.

For every machine, its events in order of first appearance, each with the number of marks that cite
it (`✓` when at least one does, `·` otherwise), under "Machines (transitions cited by event)".

For every readable text file that is not a spec (see §11 for what is skipped): its line count, its
owner, the valid references it cites, and its exemption reason. Non-exempt files fall into three
groups:

| Group | Meaning |
|---|---|
| cites a rule | The file holds at least one valid `spec:` mark or an `implements:` mark that names a rule. |
| implements a component, no rule | The file says `implements:` a component, but cites and implements no rule. |
| no spec at all | No mark. |

The text report prints, per group, the number of files and lines (and the file names for the last
two groups), and the share of lines in the last group, rounded to the nearest percent. Exempt files
are listed apart with their reason. Problems are printed last as
`<file>[:<line>]: error[<code>]: <message>` (or `warning[…]`).

### JSON (`--json`)

```text
{
  "root": "examples/shop",
  "counted_files": 8,                    // every file that counts under the root
  "rules": [
    {
      "ref": "checkout/shipping-price/heavy-parcels",
      "cited_by": [ { "method": "unit", "file": "tests/shipping_test.rs", "line": 3, "ref": "checkout/shipping-price/heavy-parcels" } ]
    }
  ],
  "machines": [
    { "ref": "checkout/Order", "events": [ ["pay", 1], ["ship", 0], ["deliver", 0], ["cancel", 0] ] }
  ],
  "files": [
    { "file": "src/checkout/shipping.rs", "lines": 12, "component": "checkout",
      "cites": [], "implements": ["checkout/shipping-price", "checkout/shipping-price/heavy-parcels", "checkout/shipping-price/free-over-50"],
      "exempt": false }
  ],
  "problems": [
    { "file": "tests/shipping_test.rs", "line": 9, "code": "C003", "message": "…", "severity": "error" }
  ]
}
```

A mark's `method` is absent when the mark names none. `implements` is absent when a file has no
implementation links. A problem's `severity` is `error` or `warning`; `line` is `0` in a problem
that has no line (`C002`, `C005`). `C001` and `C004` point at the spec file and line of the
declaration, with the spec path as given on the command line.

## 13. Views JSON (`probata.views/0`)

`probata view` prints one JSON object:

```text
{
  "schema": "probata.views/0",
  "components": [
    {
      "id": "checkout", "files": ["…/checkout.feature", "…/checkout.toml"],
      "exempt": [ { "path": "BUILD.bazel", "source": { … } } ],
      "depends": ["app"],
      "rules": 4, "machines": 1, "decisions": 1
    }
  ],
  "views": [ … ]
}
```

`components` lists every component (sorted by ID), with its files, its exemptions,
 the components it depends on, and the number of rules, machines and ADRs. It is not
filtered by `--ref`.

`views` holds, for each component in ID order: its glossary (if it has terms), one state-machine
view per machine, one decision view per ADR, and one rule view per rule, children included. With
`--against`, every component, rule view, state-machine edge and decision view carries a change mark,
and removed rules and decisions follow (§17). Every item that comes from a spec carries `source`:
`{ "file": "…", "line": N }`, so a client can go back to the text. Fields that are absent in the
spec are `null` (single values) or `[]` (lists).

### `glossary`

| Field | Value |
|---|---|
| `view` | `"glossary"` |
| `ref`, `component` | The component ID. |
| `terms` | `[{ "ref": "comp/term", "id", "says", "source" }]` |

### `state-machine`

| Field | Value |
|---|---|
| `view` | `"state-machine"` |
| `ref` | `comp/Machine` |
| `id`, `component` | |
| `states` | `[{ "id", "initial": bool, "final": bool }]` in declaration order. |
| `edges` | One per source state: `[{ "event", "from", "to", "guard": text or null, "source" }]`. `close: a \| b -> c;` gives two edges with the same `source`. |
| `source` | |

### `rule`

| Field | Value |
|---|---|
| `view` | `"rule"` |
| `ref` | `comp/rule` |
| `id`, `component` | |
| `title` | The rule's title as written. |
| `parent` | `comp/rule` of the parent rule, or `null`. |
| `rests_on` | The ADRs the rule rests on, `component/id`. |
| `properties` | The rule's properties, name → value as written: `when`, `then`, `verify`, `rests on`. |
| `source` | |

### `decision`

| Field | Value |
|---|---|
| `view` | `"decision"` |
| `ref` | `comp/adr` |
| `id`, `component` | |
| `status` | `accepted` or `superseded` |
| `title`, `body` | The ADR's texts as written. |
| `supersedes` | `comp/adr` of the ADR it replaces, or `null` |
| `superseded_by` | `comp/adr` of its immediate successor, or `null` |
| `rested_on_by` | the rules that rest on it, `comp/rule` |
| `source` | |

## 14. Ledger

`probata validate` and `probata judge` (§10) write what verified each check and each judgement in
the repository, one small JSON file each, under `<root>/.probata/ledger/`. Commit the folder;
there is no database. `<root>/.probata/runs/` holds the results of the last `validate` that ran checks
(`results.json`), run logs and the reasoning of judgements (`judgements.jsonl`), and is ignored by
git.

```text
.probata/ledger/<component>/methods/<rule>/<method>.json
.probata/ledger/<component>/methods/<Machine>/<event>/<method>.json
.probata/ledger/<component>/composition/<rule>.json
```

```json
{
  "format": 1,
  "entries": [
    {
      "fingerprint": "de93cafe5a25b0162fb2c8cf17a158b9",
      "verdict": "met",
      "evidence": ["blake3:9fafd6fe91f750989258917441e63e7c"],
      "inputs": [
        { "role": "meaning", "id": "rule", "digest": "0c1f6d1e8a3b4f6a9e2d7c5b3a1f0e9d" },
        { "role": "test", "id": "tests/shipping_test.rs", "digest": "4b8e2a6c0d9f1e3a5c7b9d1f3e5a7c9b" }
      ]
    }
  ]
}
```

- `format` is `1`. A file with any other field, or that is not JSON, is not a ledger file: the
  commands that read it fail.
- `entries` holds the verdicts, newest first, each with its fingerprint, `met`, `unmet` or (for a
  method check) `incomplete`, and its `evidence`: for a method check, `blake3:<hash>` of every
  artifact the runner reported; for a capture or video judgment, `<path> <digest>` of each
  evidence file it judged; empty for any other judgement.
- Only fingerprints: no dates, no names, no free text. Who ran what, and when, is in the commit.
- Each file keeps the last 8 fingerprints. A new verdict at a fingerprint already listed replaces
  the earlier one.
- The newest entry keeps `inputs`: what its fingerprint was computed from, each a `role`, an `id` (a
  path, a name, a reference, or `rule` for the unit itself) and a `digest`, never content. Older
  entries keep only their fingerprints, so the file stays small. `validate --why` (§10) compares
  the stored list with the current one.

### Files and bytes

Which files count and how their bytes are read are the same with or without a git repository:

1. Walk the root. Skip `.git`. Do not follow symbolic links; a link to a regular file counts, any other
   entry does not. A file matched by a `.gitignore` or a `.probataignore` (gitignore syntax) at or
   below the root does not count. Every `.probataignore` outranks every `.gitignore`, in whatever
   folder each is: ask the `.probataignore` files first and the `.gitignore` files after, the deepest
   folder first in each, and the first matching line decides (a later line of one file outranks an
   earlier one). `!x` in a `.probataignore` counts a file a `.gitignore` ignores. A folder that is ignored is
   never entered, so nothing under it can be brought back. The user's global git ignore, `.git/info/exclude` and ignore files
   above the root are not read, because they differ between machines. A file that is not on disk
   does not count, whatever git holds. Folders named `.probata` (the state of Probata: ledger,
   caches), at any depth, never count. Operating-system and editor leftovers do not count either:
   `.DS_Store`, `Thumbs.db`, `desktop.ini`, `.idea/`, `.vscode/`, `*.swp`, `*.swo`, `*~` and `.#*`;
   a `!` line in a `.probataignore` brings one back. A file whose name is not valid UTF-8 is an
   error (exit 2), because paths are text in the ledger and in every report.
2. Name each file by its path from the root with `/` as separator, whatever the system, and sort the
   paths by their UTF-8 bytes.
3. Read each file as bytes. A file is text unless its first 8000 bytes hold a NUL byte, as git decides.
   In text, every `\r\n` is read as `\n`; a lone `\r` stays. A binary file is read as it is. Spec files
   are read the same way, and one that is not UTF-8 is `P000`.

```normalization
"a\r\nb\r\n"  ->  "a\nb\n"
"a\rb\r\r\n"  ->  "a\rb\r\n"
"\0a\r\n"      ->  "\0a\r\n"
```

`git ls-files` is never asked. To validate an old commit, deploy it (`git worktree add <folder> <rev>`)
and validate that folder.

### Fingerprints

Fingerprints are the first 32 hex digits of a BLAKE3 hash of the list of inputs the entry stores,
sorted by role and id; a child counts in its parent's composition by its meaning, not its
reference, so renaming it keeps the parent's. A rule's meaning is hashed over its
model without source locations, so moving a rule, reformatting the file or editing a `#` comment
keeps it, and so does changing its id, its title or its parent; changing any property or the ADRs
it rests on changes it, and so does gaining its first child or losing its last one. The `given`
steps of its parents and the content of its ADRs and `assets` count beside it. An
event's meaning is hashed over its transitions (sources, target and guard) and the methods its
machine lists. A file is hashed over its bytes as [Files and bytes](#files-and-bytes) reads them.

Every JSON value a fingerprint hashes is written with the keys of each object sorted at every
depth and arrays in their order, whatever serde_json features the program that links Probata turns
on, so the command line and any program that links the library compute the same fingerprints and
read the same ledger.

- A **method check's fingerprint**, for one rule or event and one method, covers the check's
  identity, the meaning of the rule or event, the runner and its settings, and every file that counts and
  file the check can depend on: the test files that cite it for that method (`test`), the files
  the files that say they implement the rule, one of its parents or its component (`implementation`),
  the runner's `inputs` and `selectors` (`runner-input`) and the runner executable (`runner`).
  For an extension method, also the package's own files (`package`) and the files its selectors
  match (`selector`). A file that no mark claims and no pattern matches is not an input, so
  changing it reopens no check. Another component
  counts only through its contract: for each component this one `depends on`, each of its
  boundaries (`boundary`) and the contract file each names (`contract`), never its code. A
  contract that is not a file that counts
  stops `validate` (exit 2) and names it.
- An **adequate review's fingerprint**, printed by `judge --kind adequate` and never recorded,
  covers the unit's meaning, the meaning of every ADR it rests on (its status, texts and
  replacement), the selection of runners and every test that cites it. A test counts as the whole
  file that marks it (`test`).
- A **composition judgement's fingerprint** covers the contract of the parent rule and of each of
  its direct children: their properties and the ADRs they rest on, never their titles.

Validation is therefore incremental: a change re-opens only the items whose fingerprint covers it.
A change to one component's code, tests or rules re-opens that component's checks; every other
check stays valid. A change to the code re-opens the checks; a change to
a test re-opens the checks of the units it cites; a change to a file that says `implements:` a rule re-opens the checks of
that rule; a change to an ADR, part of the meaning of the rules that
rest on it, re-opens their checks and judgements; a change to a child rule re-opens the composition
judgement of its parent.

### States

`probata status` gives every unit (rule or machine event) one state from its parts:

- Each check of each method the unit requires: **passed** when the ledger holds a `met` verdict at
  its current fingerprint; **failed** when the verdict there is `unmet`; **stale** when the ledger
  has history but nothing at the current fingerprint; **not verified** when the ledger has none, or
  when no test cites the check (`untested`) or no runner runs it (`unrun`).
- A unit that requires `manual` shows the reminder as **manual**: it blocks nothing, is not a
  pass and is never written to the ledger.
- A parent rule takes the worst state of its own checks, its composition judgement and its child
  rules; a parent with no properties of its own has no checks.

| State | Mark | JSON |
|---|---|---|
| failed | `✗` | `failed` |
| stale | `⟳` | `stale` |
| not verified | `·` | `not-verified` |
| manual | `!` | `manual` |
| passed | `✓` | `passed` |

A unit takes the worst state of its parts, in the order of the table. A unit that no test cites is
not verified. So a rule passes when every method it requires passed, or was judged `met`, at its
current fingerprint; an event, the same. Adequacy does not count: it is reviewed on demand. A
parent passes when its composition was judged `met` and every child passed. `probata validate`
lists the same parts as items (§10).

### Joining two versions

`probata merge-ledger`, registered with `probata register-merge-driver` (§10), joins two versions
of a ledger file when git merges branches:

- The result takes the newest fingerprint of each side in turn, ours first, then the next of each,
  and so on; each fingerprint once; at most 8.
- When the same fingerprint was recorded on both sides, `unmet` wins over `incomplete`, which wins
  over `met`, and the evidence of both is kept.
- Joining a file with itself changes nothing, and the base version is not used.
- When either side is not a ledger file Probata can read, nothing is joined and git reports a
  conflict.

A merge done on GitHub does not run git merge drivers. Update pull request branches locally, or
re-run the join, so the ledger is joined rather than conflicted.

## 15. Diagnostics

Codes are stable, and each appears once below. `P` codes are errors from `check` (and block `view`,
`coverage`, `validate`, `judge` and `status`), `W` codes are warnings, and `C` codes are problems found by
`coverage`.

### Errors (`P`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `P000` | cannot read: … | A spec file could not be read. |
| `P001` | unterminated string | A string has no closing `"` on its line. |
| `P002` | `}` without a matching `{` | A stray closing brace. |
| `P003` | fact without its closing `;` | A fact is not ended by `;` before the end of the file or before `}`. |
| `P004` | block `{` is never closed with `}` | A block runs to the end of the file. |
| `P010` | `kw` takes one quoted text / scope needs a distinct nonempty quoted relative path / paths are relative… | A text fact without exactly one quoted string; an `exempt` path that is empty, absolute or has a `.` or `..` segment. |
| `P011` | `x` is not a valid … name / an ADR identifier must be kebab-case | A component, term, ADR, state or event name that is not kebab-case, or a machine name that is not a type name. |
| `P012` | expected `kw <id> { … }` | A `term` or `machine` without exactly one name and a block. |
| `P013` | a `term` only holds `says "…";` | Anything but `says` inside a term. |
| `P014` | term `x` needs `says "…";` | A term without `says`. |
| `P016` | unknown declaration `x` / a declaration starts with a keyword | A top-level statement that is not `term`, `rule`, `machine`, `adr`, `method`, `runner`, `exempt` or `depends on`; the removed `owns`, `owns not`, `owns rest`, `scope` and `regenerates` are `P016` too, and the message names `implements:`. |
| `P017` | expected `exempt "<path>";` | An exemption in another form. |
| `P020` | a file starts with `component <id>;` / empty file | The first statement is not `component <id>;`, or the file has no statements. |
| `P021` | one `component` per file, on its first line | A second `component` statement. |
| `P060` | state `s` is declared twice | A duplicate state in a machine (the repeat is ignored). |
| `P061` | states are listed as `states a*, b, c!;` | A token in `states` that is neither a name nor a comma. |
| `P062` | a machine holds `states …;` and transitions… / sources are state names separated by `\|` / a transition is `event: from -> to;` | A fact in a machine that is not `states` or a well-formed transition. |
| `P063` | after the target state only a guard label `[…]` may follow | Extra tokens after the target. |
| `P064` | machine `M` needs `states …;` | A machine without states. |
| `P065` | machine `M` has no initial state | No state marked `*`. |
| `P066` | `s` is not a state of `M` | A transition names an undeclared state. |
| `P067` | `s` is final and cannot have transitions out | A transition from a final state. |
| `P068` | `e` from `s` is declared twice with the same guard | Duplicate event, source and guard. |
| `P070` | `comp/id` is already declared at file:line | Two declarations with the same ID in a component (terms, kinds, rules and machines share one namespace). Reported at the later one. |
| `P090` | expected `depends on <component>;` / a component does not depend on itself / `depends on c` is already declared | A malformed, self or repeated dependency. |
| `P091` | `c/Name` belongs to `c`: add `depends on c;` to `comp` | A citation of another component without `depends on` it. |
| `P092` | there is no component `c` (known: …) | `depends on` names no component. |
| `P093` | `[[r]]` names nothing declared in `comp` | A `[[reference]]` in a text that resolves to nothing. |
| `P094` | expected an ADR with an identifier and a property block / an ADR holds title, body and optional supersedes as text / ADR `d` requires a nonblank title and body | A malformed ADR (§4). |
| `P095` | decision `d` is superseded: name the decision that replaces it / decision `d` is accepted, not superseded / `superseded by x` names no decision / cannot be superseded by itself / `x` replaces `d` but is rejected itself / expected one `superseded by <decision>;` | A supersession that does not hold: a superseded decision must name a replacement that stands, and only a superseded one names one. |
| `P096` | expected `rests on <decision>;` / `rests on c/d` names no decision / `rests on d` is already declared | A malformed, unknown or repeated `rests on`. |
| `P110` | a rule is `rule "Title" { … }` / a property is `name: value` / `p` has a value that is not "text", a number, true or false, a name, or a list / write properties before child rules / a component block holds `exempt` and `depends on` / needs a title with letters or digits | A malformed rule, property, value or component block (§5). |
| `P112` | a `t` rule has no property `p` (it has …) | A property its type does not have. |
| `P113` | a `t` rule needs `p: T`: … | A required property is missing. |
| `P114` | `p` is T, and a text was written | A value of the wrong type. |
| `P116` | `p` is given twice in rule `r` | A property given twice. |
| `P117` | a runner is declared as `runner <method> "<path>"` / not a valid runner name / a runner's path is relative to the root | A malformed runner declaration (§4). |
| `P119` | invalid method declaration or verification list | Methods need unique kebab-case names, then optionally `uses <package>/<capability>` (`manual` takes none), or `judged <kind> [by <judge>]` (§4). Each verify list names one or more distinct declared methods. |
| `P120` | a table in `given` follows the step it belongs to / each step is a text or a table / a step needs text / `given` is a list of steps | A malformed `given` (§5). |
| `P121` | every row of a table has the same number of cells / `examples` is a table | A table with rows of different widths, or `examples` that is not a table of a header and at least one row (§5). |
| `P122` | `<name>` names no column of the rule's `examples` | A placeholder in `when`, `then` or `given` that is not a column of `examples` (§5). |
| `P123` | rule `r` is judged: give `criteria` | `criteria` missing on a rule a judgment method verifies, present on one none does, or not a non-empty list of texts (§5). |
| `P124` | rule `r` is judged on a capture or a video: give `evidence` | `evidence` missing on a rule a capture or video method verifies, present on one none does, or not a list of relative paths (§5). |
| `P125` | ADR changed or removed since the baseline | Preserve the earlier record and append a successor with supersedes. |
| `P126` | assets needs a non-empty list of paths or globs | `assets` that is not a non-empty list of relative paths inside the root (§5). |
| `P127` | units whose ledger files differ only by case: `a` and `b` | Two units whose ledger paths differ only by upper or lower case collide on case-insensitive disks. Rename one of them. |
| `P140` | boundary `b` needs `p` / `p` of boundary `b` is empty or malformed | A boundary without its title, consumers, compatibility or crossings, with an unknown property, a malformed value, a repeated crossing, or writers without data (§4). |
| `P141` | consumer or writer `x` of boundary `b` names no component | A consumer or writer given by name that is not a component; quote an outside consumer (§4). |
| `P142` | `x` names no operation, event or data of a boundary | A `crosses` entry that names no crossing, or that is not a list of quoted references (§5). |

### Gherkin and companion files (`G`)

| Code | Meaning |
|---|---|
| `G001` | A `.feature` file is not Gherkin. |
| `G002` | A feature's title has no letter or digit: its slug is the component's id. |
| `G003` | Steps are not in the order `Given`, `When`, `Then`. |
| `G004` | A `Background` outside a `Rule`. |
| `G005` | A doc string in a step. |
| `G006` | A table on a `When` or `Then`, with a cell that holds `|`, or an `Examples` with no table. |
| `G007` | A scenario with more than one `Examples`. |
| `G008` | A `Background` with `When` or `Then` steps. |
| `G009` | A description line `Key: value` with no value. |
| `G010` | A TOML file that does not parse. |
| `G011` | A table or key `probata.toml` or a component's TOML file does not hold, or one with a bad value. |
| `G012` | A bad ADR: no front matter, an unknown key, or no component to belong to. |
| `G013` | A scenario or `Rule` whose title has no letter or digit. |
| `G014` | A component's TOML file with no `.feature` of its name beside it, given to the reader directly. |
| `G015` | A `@spec:` that is not `<component>.<name>`, or a `Rule` inside a feature that has one. |
| `G016` | An `@id:` that is not lowercase letters, digits, dots and hyphens. |

### Warnings (`W`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `W104` | state `s` of `M` cannot be reached from an initial state | Unreachable state. |
| `W105` | state `s` of `M` has no way out and is not final | A dead end not marked `!`. |
| `W106` | `depends on c` is never used | A dependency nothing in the component cites. |
| `W107` | term `t` is cited by no `[[t]]` | A term no text cites: say where it applies, or drop it. |
| `W110` | rule `r` rests on `c/d`, which is superseded: rest on `c/e` instead | A rule resting on an ADR that a later one superseded: the rule still checks, but what it was judged against no longer stands. |
| `W111` | boundary `b` declares kind `x`, but no rule crosses it | A crossing of a boundary without a rule that says what it does (§4). |
| `W113` | methods `a` and `b` run `p` with the same settings | Each pass runs the same tests twice: verify the rules with one of them (§10, `check`). |
| `W114` | proposed file `f` is not a spec under the paths read: it is not read | A library caller's proposal adds or replaces a file that reading the folder would not read once written: outside the spec paths, inside a hidden, `target` or `node_modules` folder, ignored by `.gitignore` or `.probataignore`, or not a `.probata` file ([library](library.md)). |
| `W115` | tag `@t` names no method, and `m` is declared | A tag that is a typo away from a declared method: a tag that is not a method is not Probata's, so a typo would be silent. |
| `W116` | `k:` is not a key of a description, and `r:` is | A description line whose key is a typo away from `Rests on`, `Criteria`, `Crosses`, `Assets`, `Evidence` (or, in a `Rule`, `When`, `Then`): it would be read as prose. |

### Coverage problems (`C`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `C002` | implements `a` and `b` | A file whose `implements:` marks name two components. Error. |
| `C003` | `ref` is not a reference / there is no component / has no rule / has no machine / has no event / event `e` has n transitions with different guards | A broken `spec:` mark. Error. |
| `C004` | `exempt p` matches no file that counts | An exemption that matches nothing. Error. |
| `C008` | `spec: x` has `c`, which no reference has | A mark with characters no reference has; it is not read. Warning. |
| `C011` | Invalid implementation link | A production annotation must name a declared component or rule. |
| `C014` | contract `p` of boundary `b` is not a file that counts | Error. |

Positions: syntax and structure errors carry the exact line and column. `P070`, the dependency and
reference checks (`P090`–`P093`), the decision checks of `P095` that need the whole model,
`P096` and `W110` (at the line of the `rests on`), the unused check `W107`, and the machine checks
`P066`–`P068`, `W104` and `W105` point at column 1 of the line involved (for `W104` and `W105`,
the machine's first line).

## 16. Graph JSON (`probata.graph/0`)

`probata graph` (§10) prints one JSON object. It is the specs as one graph, for clients that draw
them at several zoom levels (an overview per component, a short explanation per rule, full detail on
demand) instead of as text: components, rules and their parents, the ADRs rules rest on, machine
events, the tests that cite them and the runners that run those tests, with every state.

```text
{
  "schema": "probata.graph/0",
  "components": [
    { "id": "checkout", "depends": [],
      "exempt": ["BUILD.bazel"],
      "source": { "file": "examples/shop/specs/checkout.feature", "line": 1 } }
  ],
  "rules": [
    {
      "ref": "checkout/shipping-price/heavy-parcels",
      "component": "checkout",
      "title": "Heavy parcels",
      "parent": "checkout/shipping-price",
      "rests_on": [],
      "properties": { "when": "the parcel weighs more than 30 kg", "then": "shipping costs 12 €", "verify": ["unit"] },
      "implementation_files": ["src/checkout/shipping.rs"],
      "source": { "file": "examples/shop/specs/checkout.feature", "line": 20 },
      "tests": ["tests/shipping_test.rs"],
      "state": "not-verified",                       // passed, failed, stale, not-verified, manual, or null
      "why": "unit test missing"
    }
  ],
  "decisions": [
    { "ref": "checkout/hold-payments", "component": "checkout", "id": "hold-payments", "status": "accepted",
      "title": "…", "body": "…", "supersedes": null, "superseded_by": null,
      "rested_on_by": ["checkout/buyer-completes-purchase", "checkout/refund-window"], "source": { … } }
  ],
  "machines": [
    { "ref": "checkout/Order", "component": "checkout", "id": "Order", "verify": ["unit"],
      "states": [ { "id": "placed", "initial": true, "final": false }, … ], "source": { … } }
  ],
  "events": [
    { "ref": "checkout/Order/pay", "component": "checkout", "machine": "Order", "event": "pay",
      "transitions": [ { "from": ["placed"], "to": "paid", "guard": null } ],
      "tests": ["tests/order_test.rs"], "state": "not-verified", "why": "…" }
  ],
  "tests": [
    { "file": "tests/order_test.rs", "cites": ["checkout/Order/pay"],
      "methods": [ { "rule": "checkout/Order/pay", "method": "unit", "lines": [3],
                     "runner": "extensions/bazel/probata-bazel", "state": "missing" } ] }
  ]
}
```

| Field | Value |
|---|---|
| `components` | Every component, sorted by ID: the components it depends on, its `exempt` paths, and where it is first declared (`source`, or `null`). |
| `rules[].title` | The rule's title as written. |
| `rules[].parent` | The parent rule, `component/rule`, when the rule is a child; absent otherwise. |
| `rules[].properties` | The rule's properties, name → value as written. |
| `rules[].rests_on` | The ADRs the rule rests on, `component/adr`; their status is in `decisions`. |
| `rules[].implementation_files` | The files whose `implements:` link names the rule, its parents or its component. |
| `rules[].composition` | For a rule with child rules: `missing`, `stale`, `met` or `unmet`. |
| `rules[].tests`, `events[].tests` | The test files that cite the unit. A test is a file linked to a method, or a file with a mark that implements nothing; production code that carries a mark is not listed. |
| `machines`, `events` | Every machine with its states (`initial`, `final`) and the methods that verify it, for drawing it; each event once, with its transitions. |
| `decisions` | Every ADR: its status, title, body, the ADR it replaces and its successor, and the rules that rest on it. |
| `state`, `why` | As `probata status --json` gives them (§10, §14). |
| `tests[]` | Every test file and the units it cites; `methods` lists, for each rule or event and method it serves, the lines of its marks, the method's `runner` (or `null`), its `state` as `validate` sees it (`valid`, `missing`, `stale`, `unmet`, `incomplete`) and, when the runner reported them, its `artifacts`. |

When the files of the root cannot be read, every `state` and `why` is `null` and `tests` lists
nothing. Every rule and event appears once, in model order; absent lists are `[]`.

## 17. Change marks (`--against`)

A change to the specs is read over a baseline: `probata view --against <git-rev>` and `probata graph
--against <git-rev>` read the `.probata` files under the same spec paths at that revision (with
`git ls-tree` and `git show <rev>:<path>` from the current directory; nothing is checked out) and
mark every item of their output against them. A client then draws each spec and ADR as a sheet
with its mark, folds what did not change, and shows what each changed item held before.

| Mark | Meaning |
|---|---|
| `"change": "new"` | The baseline has no item with this reference. |
| `"change": "changed"` | Its meaning differs. `"was"` holds the previous value of exactly the fields that changed, as the model holds them (`null` for a field the item lacked). |
| `"change": "renamed"` | A rule only: the baseline held the same meaning under another reference in the same component and under the same parent, with another title. `"was"` holds its old `ref`, and its old `title` and `parent` when they differ. A parent's rename renames its children. |
| `"change": "moved"` | A rule only: the baseline held it, same title and meaning, under another parent or component. `"was"` holds its old `ref` and `parent`. |
| `"change": "removed"` | The baseline had it and the working tree does not, nor under another reference. It is kept, with its old content. |
| `"change": "unchanged"` | Same meaning. |

Items are compared by meaning (§14), never by layout: moving a rule, reformatting it or editing a
comment leaves it `unchanged`.

| Item | Compared over | Marked in |
|---|---|---|
| component | `depends`, `exempt` | `components[]` of both outputs |
| rule | its meaning: `title`, `properties`, `parent`, `rests_on` | `rules[]` (graph); the `rule` view (views) |
| event | its `transitions` and the methods that verify it | `events[]` (graph); each edge of the `state-machine` view |
| ADR | `status`, `title`, `body`, `supersedes`, `superseded_by` | `decisions[]` (graph); the `decision` view (views) |

A removed rule or ADR keeps its old content (in the graph, with `tests` empty and `state` and
`why` `null`); a removed event comes back as its old edges. Both outputs gain a top-level
`against`:

```text
"against": {
  "rev": "HEAD~1",
  "counts": {
    "components": { "new": 0, "changed": 0, "removed": 0, "unchanged": 1 },
    "rules":      { "new": 0, "changed": 1, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 4 },
    "events":     { … }, "decisions": { … }
  },
  "reopens": {
    "tests": ["tests/shipping_test.rs"],
    "judgements": [ { "ref": "checkout/shipping-price", "kind": "composition" } ]
  }
}
```

`reopens` says what the change opens again in validation, in the working tree (§14): for each rule
that is new, changed, renamed or moved, the test files a runner runs that cite it, and the
composition of its parent, or its own when it has children; for each event new or changed, its
tests; for each ADR new, changed or removed, the tests of every rule that rests on it; for each rule
whose runner settings changed, its tests. When the files under the root cannot be read, it is empty.

The specs at the revision may have errors: they are compared as far as they can be read, with a
note on stderr. A revision git does not know exits `2`.
