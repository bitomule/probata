# Probata reference

This is the complete reference of the Probata spec format and of the reference tool, `probata`, as
implemented in `src/`. When this document and the code disagree, the code is right and this
document has a bug. For a tutorial, read the [guide](guide.md) first.

Probata specs are written in three plain formats that editors, review tools and version control
already understand: Gherkin (`.feature`) for the rules, TOML for what Gherkin has no place for, and
Markdown for decisions.

Contents:

1. [Files and components](#1-files-and-components)
2. [Texts and `[[references]]`](#2-texts-and-references)
3. [Names and references](#3-names-and-references)
4. [Declarations](#4-declarations)
5. [Rules](#5-rules)
6. [Machines](#6-machines)
7. [Steps, tables and examples](#7-steps-tables-and-examples)
8. [Namespaces and resolution](#8-namespaces-and-resolution)
9. [Reading order and positions](#9-reading-order-and-positions)
10. [Command line](#10-command-line)
11. [`spec:` marks](#11-spec-marks)
12. [Coverage](#12-coverage)
13. [Views JSON (`probata.views/0`)](#13-views-json-probataviews0)
14. [Ledger](#14-ledger)
15. [Diagnostics](#15-diagnostics)
16. [Graph JSON (`probata.graph/0`)](#16-graph-json-probatagraph0)
17. [Change marks (`--against`)](#17-change-marks---against)

## 1. Files and components

A project's specs are four kinds of file:

| File | Is |
|---|---|
| `<name>.feature` | A Gherkin file: one `Feature`, which is a component (or one rule of a component, §5). Its scenarios are the rules. |
| `probata.toml` | The settings of what runs the tests and of the judgments, and the global files (§4). It may be empty. Read wherever it is under the specs. |
| `<name>.toml` | Beside `<name>.feature`: that component's dependencies, exemptions, terms, boundaries and machines (§4, §6). A TOML file with no feature of its name beside it is not read. |
| `adr/<id>.md` | An architecture decision record of the feature in the folder above `adr/`; its id is the file's name (§4). |

A project may keep every spec in one folder, or one folder per component
(`specs/checkout/checkout.feature`, `specs/checkout/checkout.toml`, `specs/checkout/adr/…`).
The shop example keeps its specs in `examples/shop/specs/`.

- **The component is the feature.** `Feature: Checkout` declares the component `checkout`, the slug of
  its title (§3). Everything in the file belongs to that component. A title with no letter or digit
  is `G002`.
- **Several files may declare the same component.** They are merged into one component, in the order
  the files are read (§9). All of them share one namespace (§8). A feature tagged `@spec:<component>.<name>`
  is one rule of that component instead of a component of its own (§5).
- **Gherkin is read as Gherkin.** The keywords come in the language of the `# language:` line
  (`Característica`, `Regla`, `Escenario`, `Dado`, `Cuando`, `Entonces`); the keys of a description
  (§5) are always English. A file that is not Gherkin is `G001`.
- **Folders.** When the tool is given a folder, it reads every spec file under it, recursively,
  skipping folders whose name starts with `.`, folders named `target` or `node_modules`, and what
  the `.gitignore` and `.probataignore` files of the project ignore (see [Files and bytes](#files-and-bytes)).
  A `<name>.toml` is a spec only beside a `<name>.feature`, and an `adr/<id>.md` only in the folder
  of a feature. When no spec path is given, CLI commands use the project's `specs/` directory if it
  exists, otherwise they search the project root. Explicit paths take precedence. The test index
  covers every file that counts under the chosen root.
- **Comments and prose.** A line starting with `#` is a Gherkin comment and is not part of the model
  (`# language:` is the exception, above). Prose in a description, a `Feature`'s or `Rule`'s
  description lines that are not `Key: value` lines of §5, is for the reader and is not part of the
  model either.

### What proves a rule

```gherkin
Feature: Checkout

  Scenario: Heavy parcels
    When the parcel weighs more than 30 kg
    Then shipping costs 12 €
```

A scenario with no tag is proved by **tests**, and the project's extension runs them
([`extensions/bazel`](../extensions/bazel/README.md), for example). Nothing has to be declared or
installed to write the rule. Tags say the rest (§5): which extension runs the tests when there are
several, and which judgments the rule needs besides them or instead of them.

A test comment such as `// spec: checkout/shipping-price/heavy-parcels` supplies one link (§11). Only
files that count (see [Files and bytes](#files-and-bytes)) supply links.

`probata validate` reports each check once, with each matching location.
In JSON, `method` names the extension that runs the tests, or the judgment; `kind: untested` means the
link is missing and `kind: unrun` means it exists but nothing installed runs it. Both are pending
(exit 1). Once something runs it, `test` names a pending execution. When everything that proves the
rule has passed the rule passes; an adequate review of its tests is made on
demand (`judge --kind adequate`) and never recorded.
See the [method protocol](method-protocol.md) and [runtime contract](contracts/runtime.md)
for execution, staleness and review.

A project written for a version before 0.11 declared its methods (`[method.unit]`) and named them in
each mark (`[unit]`). Both are errors now (`G011`, `C015`): run [`probata migrate`](#migrate) once.

### Decision records and CI

See [architecture decision records](contracts/language.md#append-only-architecture-decision-records).
The optional `probata check --against REV` reports P125 when an existing ADR
is removed or edited. Use a new record with `supersedes` to revise a decision.
See [CI exchange](method-protocol.md) for `validate --report NEW_FILE` and
`validate --import TRUSTED_FILE`. The latter imports results without test
execution. For runner discovery see [Bazel](../extensions/bazel/README.md).

## 2. Texts and `[[references]]`

### Texts

A text is the characters a spec holds: the title and steps of a scenario, a description line, a TOML
string, the body of an ADR. Texts are plain text. Backticks are often used to mark code inside them;
Probata gives them no meaning. A rule's fingerprint (§14) covers every property of the rule, so
changing a text re-opens what rests on it. The keywords, the layout and the comments of a
`.feature` file are not part of a rule's meaning: reformatting a file, adding a comment or moving a
scenario leaves every fingerprint as it was.

A text may be anything Gherkin or TOML can carry. Cells of a table are written between `|` and may
not hold `|` or a line break (`G006`).

### References inside texts

`[[reference]]` inside a text names another part of the spec: `Then after [[Order/deliver]] the
payment is on its way`. The reference is everything between `[[` and the next `]]`, trimmed.
`check` resolves each one from the text's component (§3) and reports one that names nothing
(`P093`); a reference to another component needs `depends` (`P091`).

`[[…]]` is read in a term's `says` and in the texts of a rule: its steps, the rows of its tables and
its list items (`Criteria`, `Crosses`, …), except `Rests on`. It is never read in an ADR's title or
body, which are opaque.

A term is there to be cited: a term that no `[[…]]` names is warning `W107`.

## 3. Names and references

| Name | Rule | Used for |
|---|---|---|
| kebab-case ID | Starts with `a`–`z`; only `a`–`z`, `0`–`9` and `-`; no trailing `-`; no `--`. | components, terms, ADRs, runners, states, events |
| rule ID | The slug of the rule's title (§5), or the text of its `@id:` tag. | rules |
| type name | Starts with `A`–`Z`; only ASCII letters and digits. | machines |

The slug of a title is its lowercase ASCII letters and digits, accented Latin letters without their
accent, and every other run of characters as one `-` (`"Free over 50"` → `free-over-50`,
`"Pago en línea"` → `pago-en-linea`). A name that breaks its rule is `P011`: for example a component
whose title does not give a kebab-case slug, an ADR file name, a machine, a state or an event.

References:

| Reference | Names |
|---|---|
| `component/id` | A rule, term, machine or ADR of a component (`checkout/shipping-price`, `checkout/hold-payments`). A child rule's id is its parent's followed by its own: `checkout/shipping-price/heavy-parcels`. |
| `component/Machine/event` | The transitions of a machine that share an event (`checkout/Order/pay`). |

Inside its own component, a reference may leave out the component: `shipping-price`,
`Order/pay`. That short form is accepted in `[[…]]` (§2) and in `Rests on`; a `spec:` mark (§11),
`view --ref` and `judge` always take the full form.

`spec:` marks accept `component/rule` and `component/Machine/event`. `view --ref` (§10) accepts any of the references above.

## 4. Declarations

A component is the `Feature` of a `.feature` file (§1). What a feature has no place for is written in
TOML and Markdown: runners and judgments in `probata.toml`, the rest of a component in `<name>.toml`,
decisions in `adr/<id>.md`.

### `depends`

```toml
# checkout.toml
depends = ["app"]
```

A list of components. A component may cite the rules, ADRs and other parts of another component
only if it lists that component in `depends`. Citing one without it is `P091`; the message names
the line to add. Citations are `Rests on` or `@decision:` with `component/adr`, `supersedes` with
`component/adr`, and a `[[component/…]]` reference in a text.

- A component that depends on itself, or the same dependency twice, is `P090`.
- A component that does not exist is `P092`; the message lists the known ones.
- A dependency that nothing in the component cites is warning `W106`.

Dependencies need not be acyclic. This declaration grants permission to reference another component
in a specification. It establishes no permission or prohibition on imports in the implementation.
See [boundaries](boundaries.md).

### Runners

```toml
# probata.toml
[runner.bazel]
timeout = "10min"

[runner.e2e]
path = "tools/e2e.sh"
```

What runs the tests of a rule is an installed extension, by its name, or an executable of the project.
`[runner.<extension>]` holds the settings of an installed extension and needs no `path` (one that names
another program is `P119`). `[runner.<name>]` with a `path` is an executable of the project's own that
speaks the [method protocol](method-protocol.md), and counts as one more. A `[runner.<name>]` with
neither an extension of that name nor a `path` is a known name that runs nothing yet: its checks are
`unrun`.

- With **one** in the project, it runs the tests of every rule and event, and no tag is needed.
- With **several**, each rule names one with a tag, `@bazel` or `@e2e`, its own or one it inherits
  from its `Rule` or `Feature`, and each machine with `verify` (§6). One that names none is `P119`,
  and the message lists them.
- A rule names **one** at most: two are `P119`. When two kinds of tests prove a behaviour, they
  prove two rules.
- With **none** the specs are valid and nothing runs.

What runs the tests is not part of what the rule means: installing a second extension reopens nothing
while each rule keeps its own.

A name is kebab-case, not one of `agent`, `person`, `capture`, `video` and `manual`, and is set once
(`P119`). The `path` is relative to the root, without `.` or `..` (`P117`). Every other key is a
setting. The host reads `inputs` (a list of relative paths or globs whose changes
re-open the check), `selectors` (more such paths), `timeout` (`"90s"`, `"10min"` or `"2h"`, more
than zero, one hour by default) and `hang` (the same form, four hours by default: the bound of the
whole call when the extension applies `timeout` to execution alone, [method
protocol](method-protocol.md)); every other setting is sent to the runner as JSON. A setting is a
text, a number, `true` or `false`, or a list of them (`G011` otherwise).

### Judgments

```toml
# probata.toml
[judge.agent]
instructions = "docs/how-to-judge.md"

[judge.capture]
by = "person"
```

Four judgments are built in, and a rule asks for one with its tag: a judge records a verdict with
`probata judge --method` (§10) instead of a test running. `@capture` and `@video` look at the rule's
`Evidence` files; `@agent` and `@person` read the rule and its code. An agent judges a capture or a
video unless its table says `by = "person"`; `agent` and `person` are judged by themselves and take
no `by`. None needs a table.

`instructions = "<file>"` names what the judge follows: the content of the file is part of the
fingerprint of each judgment of that kind, so changing it reopens them. Any other key or kind is
`G011`. A machine's `verify` cannot list a judgment: its events are proved by tests (`P119`).

The rule's tag asks for the judgment, its `Criteria` say what is judged, its `Evidence` what is looked
at, and the table who judges and how. `@manual` is not a judgment but a reminder of what a person
checks by hand: it blocks nothing and records no pass.

### Global files

```toml
# probata.toml, before its tables
global = ["MODULE.bazel", ".bazelversion", "**/*.bzl"]
```

`global` lists the files every test of the project rests on whatever component it is in, such as the
version of the compiler or the build rules, as paths or globs relative to the root (`G011` otherwise).
A change to one of them, a file added or removed that a pattern matches, or a change to the list reopens
every check a runner runs, and `validate --why` says `global` and the file. Judgments and
composition reviews do not reopen: they rest on what they cite. A pattern that matches no file that
counts stops `validate` (exit 2) and names it.

Keep the list short, since each change to it runs everything again. What the tests of one runner rest on
goes in its `inputs`, and code goes in no list: it says `implements:`. TOML reads a key written
below a table as part of that table, so `global` comes first in the file.

### Boundaries

```toml
# method-execution.toml, beside method-execution.feature
[boundary.method-execution]
title = "Method execution"
consumers = ["runners", { outside = "any compatible runner" }]
operations = ["resolve", "run"]
events = ["result-reported"]
data = ["ledger"]
writers = ["host"]
contract = "docs/method-protocol.md"
compatibility = "Fields are only added; a runner of probata.methods/1 keeps working"
```

A contract the component provides: what a consumer can rely on when the provider is replaced
([boundaries](boundaries.md)). The component that declares it is its provider. Its keys:

| Key | Value | Notes |
|---|---|---|
| `title` | non-blank text | Required. |
| `consumers` | a non-empty list: a component by name, or an outside consumer as `{ outside = "…" }` | Required. A name that is no component is `P141`. |
| `operations`, `events`, `data` | non-empty lists of kebab-case names | What crosses it; at least one of the three. A name appears once across them. |
| `writers` | a non-empty list of components | Who may write its `data`; only with `data`. Without it, the provider alone. A name that is no component is `P141`. |
| `contract` | a text: a path relative to the root | Optional. The authoritative representation (a schema, a protocol document); coverage reports `C014` when it is not a file that counts. |
| `compatibility` | non-blank text | Required. What stays compatible and how a consumer detects a break. |

Anything else, a missing required key or a malformed value is `P140`. A boundary's id shares the
namespace of the component's rules, machines, terms and ADRs (`P070`). A rule promises a crossing
with `Crosses` (§5); a crossing that no rule crosses is warning `W111` at the boundary.

### `exempt`

```toml
exempt = ["BUILD.bazel", "docs/"]
```

A list of paths. Each is an exact file, a folder ending in `/` (everything under it), or a glob
(`*` within one segment, `?` one character, `**` any number of segments). It is relative to the
coverage root (§12), without a leading `/`, `.` or `..` (`P010`). A list that is not a list of
texts is `G011`. Exempt files are left out of the deletion test (§12). `exempt` is declared in a
component, but it applies to files whatever component they implement.

### Terms

```toml
[term.peak]
says = "The most disk a node took in one run, kept per project."
```

A table with a kebab-case ID holding exactly one `says`, which is not blank (`P014`). Any other
content is `G011`. A term earns
its place where a text cites it as `[[peak]]` (§2); a term nothing cites is warning `W107`.

### ADRs

```markdown
---
title: Hold the buyer's payment until the item arrives
supersedes: older-adr-id
---
The shop holds the buyer's payment until the buyer confirms the item arrived as described: a buyer
pays a stranger only when someone else holds the money.
```

An architecture decision record: the reason behind several rules, written once, in
`adr/<id>.md`. Rules cite the ADRs they rest on with `Rests on` or a `@decision:<id>` tag (§5).
The id is the file's name (kebab-case, `P011`). The front matter between `---` lines holds:

| Key | Count | What it holds |
|---|---|---|
| `title` | exactly one | A non-blank, single-line text. |
| `supersedes` | at most one | The ID of the ADR this one replaces: local, or `component/id` with `depends`. |
| `component` | optional | The component the ADR belongs to; needed only when several features share the folder. |

The Markdown after the front matter is the body, and must not be blank. A TOML header between `+++`
lines may replace the front matter (`title`, `supersedes`, `component`; `id`, `status`, `date` and
`superseded_by` are accepted and ignored).

- A bad ADR, one with no front matter, an unknown key, or no component to belong to, is `G012`; a
  missing or blank `title` or `body` is `P094`.
- Status is never written. An ADR is `accepted`, or `superseded` when a later ADR supersedes it,
  and a superseded ADR's `superseded_by` names its immediate successor.
- A `supersedes` that names no ADR, the ADR itself, one that closes a cycle, or an ADR that
  another one also supersedes is `P095`.
- Title and body are opaque text: no `[[…]]` is read in them.
- ADRs share the component's namespace with terms, rules and machines (`P070`).
- The meaning of every ADR a rule rests on is part of that rule's meaning, and so of its checks and judgments (§14).
- `probata check --against <git-rev>` reports `P125` when an ADR that existed at that revision is
  removed or edited: append a successor instead.

### Rules and machines

See §5 and §6.

## 5. Rules

```gherkin
@bazel
Feature: Checkout

  @manual
  Scenario: Buyer completes purchase
    Rests on: hold-payments
    When the buyer confirms the item arrived as described
    Then the transaction closes and the held payment reaches the seller within one day

  Rule: Shipping price
    When: a basket is checked out
    Then: shipping is charged by the parcel's weight and the basket's total

    Scenario: Heavy parcels
      When the parcel weighs more than 30 kg
      Then shipping costs 12 €
```

A `Scenario`, `Example` or `Scenario Outline` is a rule. A `Rule:` is a parent rule: the scenarios
under it are its children.

- **The title is the rule.** Its id is the title's slug (§3). `spec:` marks cite that id
  (`spec: checkout/shipping-price/free-over-50`), and it shares the component's namespace
  with every other declaration (`P070`). A title with no letter or digit is `G013`.
- **`@id:<id>`** on a scenario or a `Rule` is its id in place of the slug of its title (lowercase
  letters, digits, dots and hyphens, `G016`), so retitling it keeps its reference, its fingerprint
  and its ledger. `rename --title` leaves such a rule's reference where it was.
- **Child rules.** The scenarios of a `Rule` are its children. A child's id is its parent's id, `/`,
  and its own id, and its parent is recorded: `shipping-price/heavy-parcels` has `parent`
  `checkout/shipping-price`. Gherkin puts a feature's own scenarios before its `Rule`s, so a
  feature's rules are read in that order.
- **`@spec:<component>.<name>`** on a `Feature` makes the feature one rule of that component instead
  of a component of its own: the top-level rule `<name>`, whose `Background` is its `given`. Its
  scenarios are its children, and a `Rule` inside it is a parent below it with its own scenarios:
  three levels in all (`<name>/<rule>/<scenario>`). Several features may name one component. A tag
  that is not `<component>.<name>` is `G015`.
- **What proves it.** A scenario with no tag is proved by tests. `@<extension>` or `@<runner>` says which
  one runs them (§4, *Runners*); `@agent`, `@person`, `@capture` and `@video` ask for a judgment
  (§4, *Judgments*), and `@manual` for a reminder. A rule may have tests and judgments, as
  `@bazel @agent`, and needs all of them; one whose only tags are judgments or `@manual` has no tests.
  The tags of the `Feature`, the `Rule` and the scenario add up, in that order, each once. Other tags
  (`@wip`) are not Probata's; one a typo away from a real one is warning `W115`, since it would be
  silent.
- **A parent's own contract.** A `Rule` (or a `@spec` feature) has a contract of its own when its
  description gives `When:` and `Then:` lines, which Gherkin gives it no steps for. Only then is it
  proved itself, as its tags and those it inherits say. A parent with no contract only groups: its
  children prove it.
- **Description lines.** A line of a scenario's description (between the title and the first step)
  written `Key: value` is one item of the list property of that name, one item per line. Keys are
  always English. Any other line is prose. A key with no value is `G009`; a key a typo away from a
  real one is warning `W116`, since it would be read as prose.
- **Decision tags.** `@decision:<id>` is an item of `Rests on`, inherited by the scenarios below it
  like any other tag.
- **Conventions.** `Applies to: <adr>` makes the rule a convention of that ADR: it is checked on
  every rule that rests on it ([Conventions](#conventions)).

The properties of a rule, with what each means:

| Property | Written as | Notes |
|---|---|---|
| `given` | `Given`, `And` and `But` steps before the first `When`, each optionally followed by a data table | Optional. What holds before `when`, in order. A parent's `Background` is its `given`: a `Background` outside a `Rule` or a `@spec` feature is `G004`, one with `When` or `Then` steps `G008`. |
| `when` | the `When` step; several `When` and `And` steps are a list, one item per step | The condition. Required (`P113`, `P114`). |
| `then` | the `Then` step; several are a list | What must happen. Required. |
| `verify` | the tags of its judgments and `@manual` | Optional. Views and the graph put what runs its tests first in the list, `["bazel", "agent"]`. |
| `examples` | an `Examples` table of a `Scenario Outline` | Optional. Each `<name>` in a step names one of its columns (`P122`); the rule holds for every row. Without `Examples`, `<name>` is plain text. |
| `rests on` | `Rests on: <adr>` lines and `@decision:` tags | Optional. Each must name an ADR (`P096`); one that is superseded is a warning (`W110`) naming its successor; another component's needs `depends` (`P091`). |
| `applies to` | one `Applies to: <adr>` line | Optional. Makes the rule a **convention** of that ADR (see [Conventions](#conventions)). It names one ADR (`P096` for none, an unknown one or two lines), of its component or of one it `depends` on (`P091`); a superseded one is `W110`, and one no rule rests on is `W117`. |
| `criteria` | `Criteria: <text>` lines | What a judge checks. Required when a judgment proves the rule, and only then (`P123`). |
| `crosses` | `Crosses: <boundary>/<name>` or `<component>/<boundary>/<name>` lines | Optional. The operations, events or data of a boundary (§4) the rule promises. One that names nothing is `P142`; another component's needs `depends` (`P091`). |
| `assets` | `Assets: <path or glob>` lines, relative to the root, without `..` | Optional. The approved design resources the rule must match (`P126`). The content of every file they match is part of the rule's meaning: a new version reopens its tests and judgments, and a capture or video judge reads them beside the evidence. A pattern that matches no file stops `validate` (exit 2). A file it matches that cannot be read leaves every check of the rule missing, naming the file, and `judge` refuses until it is back. |
| `evidence` | `Evidence: <path or glob>` lines, relative to the root, without `..` | The files a capture or a video judge looks at. Required when one of them proves the rule, and only then (`P124`). |

The order of properties in the model is fixed: `given`, `when`, `then`, `verify`, `examples`, then
the list properties in the order they are written.

```gherkin
Scenario Outline: Heavy parcels
  Rests on: hold-payments
  Given a basket
    | item | kg |
    | lamp | 31 |
  When the parcel weighs <kg> kg
  Then shipping costs <price>

  Examples:
    | kg | price |
    | 31 | 12 €  |
```

- **Background.** A parent's `given` steps come first in each of its children, the farthest
  ancestor's first (`background` in views and the graph), and are part of what each child means:
  changing them reopens the children.
- **A parent that only groups.** A rule with child rules and no property but `given` is a heading:
  it needs no `when` or `then`, and its children prove it. Any parent also gets a
  composition judgement of its own contract and the contracts of its direct children (§10,
  `judge`).

### Conventions

```gherkin
  @lint
  Rule: Tests of a held payment give the time
    Applies to: hold-payments
    When: a test proves a rule that rests on holding the buyer's payment
    Then: it gives the time as a value and never reads the system clock
```

A convention is a rule written once that holds for every rule resting on one ADR. It is a rule
like any other of the component that owns the ADR (or of one that `depends` on it), with its own
title and contract, and one `Applies to:` line that names the ADR.

- **Its subjects** are the rules, of any component, that rest on that ADR: by a `Rests on:` line, or
  by a `@decision:` tag, including the one a scenario inherits from its `Rule` or `Feature`. The
  convention itself and the other conventions of the same ADR are not subjects. The subjects are
  computed from the specs alone: neither the convention nor its subjects name a file or a path.
  A convention no rule rests on is warning `W117`, which names the ADR: it has nothing to check and
  cannot pass.
- **Its files come from the marks.** A check of a convention on a subject reads the subject's
  tests, each `spec:` mark that cites the subject or a rule under it, with its
  line, and the subject's code, the files whose `implements:` marks name it, a parent or its
  component. Nothing else tells Probata which files a convention looks at.
- **One check per subject.** A convention that tests prove is a check on each subject, named
  `<convention>[<runner>]@<subject>`, sent to its runner with the subject and its files ([method protocol](method-protocol.md)) and
  recorded in the ledger of the convention's component (§14). A subject with neither a test nor
  code leaves its check `untested`.
- **One judgment per judge and subject.** `@agent` or `@person` (§4) is
  a judgment on each subject, of the subject's tests and code against the convention's `criteria`:
  the judge reads the convention, its criteria, the subject, each mark of a test that cites it and
  its code, and records one verdict per subject with `judge --method agent|person --on <subject>`. It is
  kept beside the checks, in the ledger of the convention's component (§14). A subject with neither
  a test nor code cannot be judged until one exists. A `capture` or `video` judgment, or `manual`,
  on a convention is a judgment or a reminder of the convention itself, as for any rule.
- **What a check rests on** is the convention's meaning, its ADR, the subject's meaning, the
  subject's tests and code and the runner (§14): a change to one subject's tests reopens only the
  checks on that subject. A judgment rests on the same, with the convention's criteria and the
  judge instead of the runner.
- **A convention passes** when every check and judgment of it passes on every subject. Its subjects keep their
  own state: a test that breaks the convention fails the convention's check on that subject, not
  the subject.

`validate` lists each pending check and judgment with the subject it is on, `status` shows each check of a
convention under it, `coverage` lists every convention with its checks, and `context` lists, for
each rule, the conventions that apply to it and, for the component that owns a convention, its
subjects (§10, [context](context.md)). How to write a convention without a path:
[boundaries](boundaries.md#conventions).

## 6. Machines

```toml
# checkout.toml
[machine.Order]
states = ["placed*", "paid", "shipped", "delivered!", "cancelled!"]
transitions = [
  { event = "pay", from = "placed", to = "paid" },
  { event = "ship", from = "paid", to = "shipped" },
  { event = "deliver", from = "shipped", to = "delivered" },
  { event = "cancel", from = ["placed", "paid"], to = "cancelled", guard = "the buyer or the seller cancels before shipping" },
]
```

A `[machine.<Name>]` table has a type name (`P011` otherwise) and holds:

- **`verify`**: optional; which extension or runner runs its tests when the project has several, as
  `verify = ["bazel"]` (`P119` for two, an unknown one or a judgment). Each event is a check, cited as
  `component/Machine/event` and run like a rule.
- **`states`**: a list of state names. A trailing `*` marks an initial state and a trailing `!` a
  final one. A state can be both (`"a*!"` or `"a!*"`): the machine may start already done. A state
  that is not a text, or a `states` that is not a list, is `P061`. Names are kebab-case
  (`P011`); a name declared twice is `P060`, and the repeated one is ignored. A machine without
  `states` is `P064`.
- **`transitions`**: a list of `{ event, from, to }` tables, with an optional `guard`. `from` is a state
  name or a list of them, one edge per source. The event is kebab-case. Any other key, or a transition
  that is not such a table, is `P062`.

The `guard` is a text label, never evaluated. It tells apart transitions of the same event from the
same state.

Checks:

| Check | Code |
|---|---|
| No initial state | `P065` |
| A source or target is not a declared state | `P066` |
| A transition leaves a final state | `P067` |
| The same event from the same state with the same guard twice | `P068` |
| A state cannot be reached from any initial state | `W104` |
| A non-final state has no transition out | `W105` |

Tests cite transitions by event, `component/Machine/event` (§11). An event whose transitions carry
different guards cannot be cited (`C003`): give each transition its own event when a test needs
to tell them apart. A transition's line is the line of its `event` in the TOML file.

## 7. Steps, tables and examples

- **Steps.** Steps go `Given`, then `When`, then `Then` (`G003` otherwise): a rule is a context, an
  action and its outcome. `And`, `But` and `*` continue the section before them. A doc string is
  `G005`.
- **One step or many.** One `When` or `Then` step is the text of `when` or `then`. Several are a
  list, one item per step; views and the graph show the list as written.
- **Data tables.** A data table follows the `Given` step it belongs to. A table on a `When` or a
  `Then`, or a cell with `|`, is `G006`. Views and the graph give `given` as
  `[{ "text", "table"? }]`, cells as text, and take it out of `properties`.
- **Tables as text.** A table is stored as text, one `| a | b |` row per line, each cell between
  single spaces, whatever the alignment in the file. The text of a table is part of the rule's
  meaning, so a change of cell changes the fingerprint and a change of alignment does not. Every
  row has the same number of cells (`P121`).
- **Examples.** An `Examples` table is the rule's `examples`: a header row and at least one more
  (`G006` otherwise). A scenario has one `Examples` table (`G007`). Views and the graph give it as
  `{ "columns", "rows" }`. Each `<name>` in a step, or a cell of `given`, that is not a column of
  `examples` is `P122`; without `examples`, `<name>` is plain text.
- **Steps of a parent.** `Given` steps of a `Background` are the parent's `given`. A step of a
  `When:` or `Then:` line of a `Rule`'s description is the parent's own text (§5).

## 8. Namespaces and resolution

- **Components** are global: the same ID in two files is the same component. A component sees
  another one's names only through `depends` (§4).
- **Inside a component**, terms, rules, machines, boundaries and ADRs share one namespace across
  all the component's files. A rule's id is its slug, and a child rule's id is its parent's id and
  its own slug, so a child shares the namespace with its parent. A second declaration with an ID
  already used is `P070`, reported at the later declaration (by file order, then line) and pointing
  at the earlier one.
- **Runners and judgments** are global to the project: each is set once (`P119`).
- **Inside a machine**, state names are unique (`P060`). Events may repeat with different sources or
  guards.

## 9. Reading order and positions

`probata.toml` is read first, because the tags of a feature name its runners. Then the features, in
path order. Then what hangs from them: each `<name>.toml` and each `adr/<id>.md`, in path order. A
component's rules are in the order they are written: a feature's own scenarios, then its `Rule`s
with their scenarios under each. Tables of a TOML file are read in the order written.

Every diagnostic, view and graph item carries the line of the file it comes from: the line of
the `Scenario` or `Rule` keyword (not of its tags), the line of the key of a TOML table, line 1 of
an ADR. A diagnostic that has no line of its own is reported at line 1. A file that
cannot be read is `P000`.

## 10. Command line

```text
probata check [paths…] [--root dir] [--against git-rev]
probata view [paths…] [--ref reference] [--against git-rev] [--root dir]
probata graph [specs…] [--root dir] [--against git-rev]
probata context [specs…] [--root dir] (<path>… | --component <id> | --rule <component/rule> | --changed [<base-rev>]) [--json]
probata coverage [specs…] [--root dir] [--json]
probata validate [specs…] [--root dir] [--json] [--why] [--list [--targets expression [--runner name]] | --all] [--merge-with git-rev] [--report new.json | --import trusted.json] [--offline | --no-share]
probata judge <component/unit> <met|unmet> --kind adequate|composition --reasoning TEXT --nearest-wrong TEXT [--json] [--root dir] [--offline | --no-share] [specs…]
probata judge <component/rule> <met|unmet> --method NAME --by agent|person [--on <component/rule>] --reasoning TEXT [--model NAME] [--json] [--root dir] [--offline | --no-share] [specs…]
probata rename <component/rule> (--title TEXT | --to <component/rule>) [--root dir] [--offline | --no-share] [specs…]
probata migrate [specs…] [--root dir] [--dry-run] [--offline | --no-share]
probata extensions [--root dir] [--json]
probata install <folder> [--root dir] [--replace]
probata status [specs…] [--root dir] [--json] [--strict]
probata lsp
probata version
```

Every command takes `--help` or `-h`: it prints that command's usage and exits 0 without doing
anything else. `probata --help` and `probata help` list every command; `probata help <command>`
prints that command's usage, and exits 2 when there is no such command. `probata verify` is gone: it exits 2 and names `validate`, which runs
the pending checks and lists what is left.

Spec paths default to `specs/` if present, otherwise the project root. Folders are searched for spec files as described in §1. Under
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

Reads every spec file (`.feature`, `probata.toml`, `<name>.toml` and `adr/*.md`), builds the model,
and runs all checks: the files themselves, structure, names, runners, machines, namespaces and
references. It also reads the marks of the files under its root (`--root`, else the one folder given,
else the current one): a mark of the form before 0.11 is `C015`, and a file whose `implements:` marks
name two components `C002`. With `--against <git-rev>` it also compares the ADRs with
the specs at that revision and reports `P125` for one that was removed or edited (§4, ADRs).
It warns when two runners run the same program with the same settings, other than `inputs`
and `selectors` (`W113`; without such settings each runs only the tests of the rules that name it).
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
| 2 | No spec file found. |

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
machine event; and every test with the checks it serves, their runners and state. Reads the specs (default `specs/` if present, otherwise the root). States and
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
probata context [specs…] [--root dir] (<path>… | --component <id> | --rule <component/rule> | --changed [<base-rev>]) [--json]
```

What applies to some code before working on it, for an agent, an editor or a CI job: the
components whose `implements:` marks name the given paths (and the rules they implement or that cite them),
a named component, one rule, or what changed since the merge-base with `<base-rev>` (default: the upstream,
else `main`). For each: its rules with their key properties, how each is proven (what proves it, the tests that cite it and, apart, the documents that do) and its state (from the same code as `status`; `null` is never given: files that cannot be read are an error), the
ADRs they rest on, the conventions that apply to each rule (title, contract, what checks them and the state
of their checks on it) and, for the component that owns a convention, the rules it is checked on,
the rule titles of the components it depends on, and, for paths, what a
change to those files reopens (passes whose fingerprints
hash them, computed without changing anything). Files no spec covers are listed. Specs are the
spec files given, or `--specs dir` (default `specs/` if present, otherwise the root). `--json` prints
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
probata validate [specs…] [--root dir] [--json] [--why] [--list [--targets expression [--runner name]] | --all] [--merge-with git-rev] [--report new.json | --import trusted.json] [--offline | --no-share]
```

Unless `--list` is given, first reads the remote's ledger (§14, *The ledger in git*), so a check a
teammate already passed is not pending; at the end it shares what it recorded. `--offline` (or
`PROBATA_OFFLINE=1`) skips both. `--no-share` (or `PROBATA_NO_SHARE=1`), for a CI whose token can
only read, reads the remote's ledger but never pushes: what the command records stays in the local
ref, where later commands of the same clone read it, and one line on stderr says nothing was
pushed. `judge` and `rename` share what they record the same way and take `--offline` and
`--no-share` too.

Runs the pending `test` checks through their runners (see [Running checks](#running-checks)), then
lists every item that is still not valid at the current fingerprints (§14), as one round of work:
what is left needs a test that does not exist yet, a judge or a person. With `--list` it runs
nothing and only lists, which is what a gate that may not start tests uses (the library's
`validate` with `Validation::List`).

`--list --targets <expression>` lists something else: the targets of a runner that have no pass in the ledger at their
present fingerprint (§14, *Targets*), one per line, cited by a rule or not. The runner reads the expression:
for the Bazel extension it is a query, such as `//...`. With `--json` it prints a list of `{ "target", "fingerprint" }`. `--runner` names
the runner when the project has several. It runs no test, writes nothing and reads the ledger without the network. Exit 0 when none
is left, 1 when some are, 2 when they cannot be told (the library's `unpassed_targets`).

With `--json` it prints `{ "status", "ran", "items" }`: `ran` holds each check run, with
`check`, `passed` and `detail` (empty with `--list`). Reads the specs (default `specs/` if present, otherwise the root) and measures the files that count under
`--root` (default `.`), like `coverage`.

What a test proves on its own is a **unit**: a rule (`component/rule`), or a machine event
(`component/Machine/event`). Its tests are one **check** of it and each judgment another, named
after what proves it: `component/rule[bazel]`, `component/rule[agent]`. There are seven kinds of item:

| Kind | Subject | Valid when | What to read |
|---|---|---|---|
| `untested` | A check no test cites: no test has a `spec:` mark of it; a document that cites it is no test. | A test cites it. Its author writes that test: no validator can. | The rule or machine event (`file:line`). |
| `unrun` | A check that a test cites and nothing runs. | The project installs the extension or gives the runner a `path` (§4). | The test locations. |
| `test` | A check that a test cites and a runner runs. | The ledger holds the current state of its component, or this clone recorded a pass of the check at it. | The test locations. |
| `manual` | A rule tagged `@manual`. | Never: it is a reminder. It blocks nothing and records no pass. | The rule (`file:line`) and what it asks a person to check. |
| `judgment` | A judgment of a rule (§4). | Its latest judgment at the current fingerprint is `met` (`probata judge --method`). | The rule, its criteria and each evidence file, or the evidence pattern that matches no file; the documents or sections that cite the rule; for an agent or a person, the code it reads, or that there is no code to read; or a file it reads that cannot be read. |
| `composition` | A parent rule: one with child rules. | Its latest composition judgement at the current fingerprint is `met`. | The parent and each direct child (`file:line`). |

Each item is in one state: `missing` (nothing recorded yet), `stale` (recorded, but not at the
current fingerprint), `unmet` (judged or run `unmet` at the current fingerprint), `incomplete`
(a run that started it over was interrupted or has not finished), or `advice` (a `manual` item).
The output lists one item per line, kind, state, subject and `[method]`, with what to read below it,
then a count. On the shop, before anything ran (no extension is installed, so the checks that tests
cite are `unrun`):

```text
manual   advice  checkout/buyer-completes-purchase [manual]
                 examples/shop/specs/checkout.feature:4
                 the transaction closes and the held payment reaches the seller within one day
untested missing checkout/refund-window [bazel]
                 examples/shop/specs/checkout.feature:10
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
unrun    missing checkout/Order/pay [bazel]
                 tests/order_test.rs:3
untested missing checkout/Order/ship [bazel]
                 examples/shop/specs/checkout.toml:8
untested missing checkout/Order/deliver [bazel]
                 examples/shop/specs/checkout.toml:9
untested missing checkout/Order/cancel [bazel]
                 examples/shop/specs/checkout.toml:10
1 parent rules to review against their children

pending: 6 untested (its author writes the test), 2 linked without a runner, 0 checks to run (probata validate), 0 judgments to make (probata judge --method)
```

A parent is offered as `composition` always: the author writes the missing tests first.
Adequacy is never an item: it is reviewed on demand with `judge --kind adequate`. A `validate`
that runs (without `--list`) removes the `adequate/` folders an earlier version recorded in the
ledger and names each one on stderr. When nothing is pending:

```text
clean: no automated checks or judgements pending
```

With `--json`, prints `{ "status": "clean" | "pending", "items": [{ "kind", "subject", "state",
"read": [..], "method", "changed": [..], "on" }] }` on one line; `method` is absent for
`composition`. Only `manual` items never make the status `pending`.

A check of a convention (§5, *Conventions*) is an item of its convention, `subject`, with `on`, the
rule it is checked on, which the text prints after the method:

```text
test     missing checkout/tests-of-a-held-payment-give-the-time [lint] on checkout/refund-window
                 examples/shop/specs/checkout.feature:29
                 [lint] on checkout/refund-window examples/shop/specs/checkout.feature:10
                 [lint] test tests/refund_test.rs:3
                 [lint] code src/checkout/refund.rs
```

It reads the convention, the rule it is on, each mark of a test that cites that rule and its code.
Its kind is `test` once a runner runs it, `unrun` without a runner, and `untested` when the rule has
neither a test nor code to read. A convention no rule rests on gives one `untested` item,
with no `on`, that says so: it cannot pass.

A judgment of a convention by an `agent` or a `person` is a `judgment` item on each rule, with the
same `on`. Its `read` is what the judge reads: the convention, the rule, each criterion, each mark
of a test that cites the rule and its code. A rule with neither a test nor code says so on its last
line, and the item stays `missing`; a convention no rule rests on gives one `judgment` item with no
`on` that says it has nothing to judge.

```text
judgment missing checkout/tests-of-a-held-payment-give-the-time [agent] on checkout/refund-window
                 examples/shop/specs/checkout.feature:29
                 [agent] on checkout/refund-window examples/shop/specs/checkout.feature:10
                 [agent] criterion: every test gives the time as a value
                 [agent] test tests/refund_test.rs:3
                 [agent] code src/checkout/refund.rs
```

A `stale` item carries `changed`: what was added, removed or changed since the last result this
clone recorded (§14; for a `test` item, of its component), each `added|removed|changed <role> <id>`, such as `changed implementation src/shop/total.rs` or
`changed test tests/shop_test.rs`. `--why` prints the same lines under each item as
`why: …`. An item this clone never recorded says `recorded without what it rested on: another clone,
or an earlier version, recorded it`.

#### Running checks

For each runner with pending `test` checks, `validate` asks it to resolve them into tasks,
runs each task ([method protocol](method-protocol.md)) and keeps each result in this clone. Once
every `test` check of a component has passed at its present state, it writes that state to the ledger (§14). Nothing runs when no `test` item is pending. A runner is trusted code and
runs with the caller's permissions.

| Option | Meaning |
|---|---|
| `--list` | Run nothing, only list. Takes neither `--all`, `--report` nor `--import`. |
| `--all` | Run every check, even one that already passed at its current fingerprint. Without it, a check that another run passes while this one works, and that this one has not started, keeps its result and does not run. |
| `--root <dir>` | The repository root to measure, run from and write under (default `.`). |
| `--merge-with <git-rev>` | Validate what merging that revision into `HEAD` would give (below). Takes neither `--report` nor `--import`. |
| `--report <file>` | Also write the complete results to a new file for a CI job to exchange; never overwrites one. |
| `--import <file>` | Restore the passes and failures a trusted CI job reported for identical inputs, without running anything or importing a judgement. Takes neither `--all` nor `--report`. |

Before each task it prints `▶ <runner> / <task> (<n> checks)` on stderr; then one line per check,
before the items still not valid:

```text
▶ bazel / bazel-bazel (2 checks)
✓ checkout/shipping-price/heavy-parcels[bazel]  Bazel passed: //examples/shop:shipping_test
✓ checkout/Order/pay[bazel]  Bazel passed: //examples/shop:order_test
```

The line ends with what the runner reported, `✗` instead of `✓` for a check that failed. A check
fails, and no pass is written, when its runner omits it, when a command cannot start, exits with
a status other than 0 or runs out of time, or when its fingerprint changed while it ran. A
response that repeats a check, names one that was not requested or breaks the protocol is
rejected whole and the checks stay pending; `validate` says why on stderr (`not run: …`) and still
lists what is left. Each run writes the complete results to `<root>/.probata/runs/results.json`,
which is never committed, and creates `<root>/.probata/.gitignore` with `*` when it does not
exist.

#### Before a merge

Two branches can each hold every pass and their merge none: both changed one component, and nobody
ran its tests with the two changes together. `probata validate --merge-with <git-rev>` validates that
merge before it happens. Git gives its tree (`git merge-tree --write-tree`, git 2.38 or later), and:

- What is not valid is read from that tree, with nothing checked out. `--list` ends there.
- What a runner can do runs in a checkout of it, a temporary folder removed at the end. The folder
  is the same each time for a work tree, so a tool that keeps its cache by path finds it, and two
  runs of one work tree take turns. It holds what git tracks and nothing else: no installed
  dependencies, no ignored settings and no submodules. What the run left in `.probata/runs` is
  copied to `<root>/.probata/runs/merge`, in place of what the previous one left. An interrupted run
  leaves the folder, and the next one removes it.
- The passes go to the ledger as those of any other run. A pass rests on content, so once the merge
  is made nothing runs again.
- No branch, index or file of the work tree changes. Changes not committed are not in the merge, and
  a line on stderr says so. It can run from a git hook: the repository and index git names to one are not used.
- A conflict exits 2 and names the files. So does a revision git does not know, or specs that have an error once
  merged, such as the same rule added on both sides.

It fetches the ledger, never the branch: run `git fetch` first. The guide says
[how to use it in a merge queue or a CI job](guide.md#before-merging).

| Exit | When |
|---|---|
| 0 | Clean: nothing but `manual` reminders, and every check that ran passed. |
| 1 | At least one item is pending, a check that ran failed, or the checks or the import could not be run or recorded. |
| 2 | A spec has an error (the errors go to stderr), a ledger file cannot be read, a file of the root or an input of a check cannot be read (`missing or unreadable input`) or an asset or a runner input matches no file, the merge of `--merge-with` has conflicts or cannot be made, or the options do not go together. |

### `judge`

```text
probata judge <component/unit> <met|unmet> --kind adequate|composition --reasoning TEXT --nearest-wrong TEXT [--json] [--root dir] [specs…]
probata judge <component/rule> <met|unmet> --method NAME --by agent|person [--on <component/rule>] --reasoning TEXT [--model NAME] [--json] [--root dir] [specs…]
```

Records a validator's judgement of a unit, or, for `--kind adequate`, gives one on demand without
recording it: a rule, `component/rule`, or a machine event,
`component/Machine/event`, always in full form. The verdict is `met` or `unmet`. Positional
arguments after the verdict are spec paths (default `specs/` if present, otherwise the root).

- `--kind adequate` judges, on demand, that the tests citing the unit really check it. Its fingerprint covers the unit's meaning, the ADRs it rests on, the selection
  of runners and every test file that cites it. `--nearest-wrong` names the closest broken
  behaviour the tests would still accept. It prints the verdict, the fingerprint and what was
  read (`--json`: `{"ref", "kind", "verdict", "fingerprint", "read", "recorded": null}`), exits `1`
  when the verdict is `unmet`, and writes nothing: no ledger entry and no local record. No other
  command lists or waits for it.
- `--kind composition` judges that a parent rule and its direct children together say what the
  parent promises. It rests on the contract of the parent and of each direct child. `--nearest-wrong`
  names a possible gap between them.
- `--model NAME` stores the model that judged in the ledger entry. It is not part of the fingerprint: judging again with another model reopens nothing.
- `--method NAME --by agent|person` records the judgment the rule asks for (§4, *Judgments*): NAME is `agent`,
  `person`, `capture` or `video`. `--by` must be its judge. It rests on the rule's meaning (with its
  parents' `given` and the ADRs it rests on), its `criteria`, the kind of judgment, its judge and
  their instructions, the content of every file its `evidence` matches and each document or section
  that cites the rule (`document`, `[<judgment>] document <file#section>` in `validate`); each of those files and its hash go to the
  ledger entry as evidence. An `agent` or a `person` judgment also rests on the content of the code
  it reads, each file whole (`code`), which `validate` lists as `[<judgment>] code <file>`: the files marked `implements:` the
  rule, its component or a parent rule; when nothing is marked as implementing the rule, there is
  no code to read and the judgment is refused. It goes to `.probata/ledger/<component>/methods/<rule>/<method>.json`,
  like a test's pass. `validate` lists it as a `judgment` until it is recorded, again when any of
  those inputs changes, and as failed while it is `unmet`. A pending judgment does not hold back
  an `adequate` review of the rule's tests.
- `--on <component/rule>` names, for a convention (§5, *Conventions*), the rule a judgment of an
  `agent` or a `person` is on: one verdict per convention and rule, recorded at
  `<component>/conventions/<convention>/<method>/<rule>.json`. It reads and rests on the
  convention's meaning and `criteria`, its judge, the ADR the convention
  applies to (`decision`), the meaning of the rule (`subject`), each file of a test that cites the
  rule (`test`) and its code (`code`): the lines `validate` lists for the item. A change to them
  reopens that judgment only. `--json` then also gives `on`, and the text says `on <rule>`.
- `--reasoning` says what was read and why it holds or not. It is required, and so is
  `--nearest-wrong` for `adequate` and `composition`.

For a composition or a judgment, the fingerprint and verdict go to the ledger (§14). The reasoning, the nearest wrong behaviour, the
sources read and the time go, as one JSON line, to `<root>/.probata/runs/judgements.jsonl`, which
is never committed. Probata does not check who judged: the validation skill
(`skills/probata-validation/SKILL.md`) asks for someone who did not write the work.

A judgement is refused when:

- the reference is neither a rule nor an event, the verdict is neither `met` nor `unmet`, the kind
  is neither `adequate` nor `composition`, or `--reasoning` or `--nearest-wrong` is missing or empty;
- `adequate`: no test proves the unit because its children do (judge its composition
  instead), or a test of it has not passed (`every test must pass before an
  adequate review`);
- `composition`: the rule has no child rules;
- a judgment: the rule asks for no judgment of that kind, `--by` is not its judge,
  an `evidence` pattern matches no file, or, for an agent or a person, there is no code to read, or an evidence or code file cannot be read;
- a judgment of a convention: `--on` is missing, or names a rule the convention does not apply to
  (the message lists the rules it applies to); the rule has neither a test that cites it nor code;
  or no rule rests on the convention's ADR, so it has nothing to judge;
- `--on` without `--method`, or on a judgment a rule makes once (a rule that is not a convention, or
  a `capture` or `video` judgment of a convention).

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
· checkout/Order/cancel                  not verified (bazel) — bazel untested missing
· checkout/Order/deliver                 not verified (bazel) — bazel untested missing
· checkout/Order/pay                     not verified (bazel) — bazel unrun missing
· checkout/Order/ship                    not verified (bazel) — bazel untested missing
· checkout/refund-window                 not verified (bazel) — bazel untested missing
· checkout/shipping-price                not verified (bazel, composition missing, checkout/shipping-price/heavy-parcels, checkout/shipping-price/free-over-50) — bazel untested missing
· checkout/shipping-price/free-over-50   not verified (bazel) — bazel untested missing
· checkout/shipping-price/heavy-parcels  not verified (bazel) — bazel unrun missing
! checkout/buyer-completes-purchase      manual (manual) — manual manual advice
1 manual checks

9 rules and events: 0 passed, 0 failed, 0 stale, 8 not verified
```

In brackets, what verifies the unit: what proves it, and for a parent
`composition <state>` and its child rules. After the dash, the reason it has
not passed. Under a convention, one line per check, with the rule it is on and its state:

```text
✗ checkout/tests-of-a-held-payment-give-the-time  failed (lint) — lint test unmet on checkout/refund-window
                                                  lint on checkout/buyer-completes-purchase: passed
                                                  lint on checkout/refund-window: failed
```

With `--json`, prints the rows as `[{ "ref", "state", "by": [what verifies it], "why": text or null }]`,
in model order, where `state` is `failed`, `stale`, `not-verified`, `manual` or `passed`. A
convention's row also has `checks`: `[{ "method", "on", "state" }]`, one per check, `on` being `null` when no rule rests on its ADR.

`status` never uses the network. In a git project it says on stderr, after the rows, how many
ledger files this clone has not shared yet, and that the remote's ledger has not been read in a
clone where Probata never wrote (§14).

| Exit | When |
|---|---|
| 0 | No unit failed (with `--strict`: every unit passed or is a `manual` reminder). |
| 1 | A unit failed, or, with `--strict`, a unit did not pass. |
| 2 | A spec has an error, a ledger file cannot be read, a file of the root or an input of a check cannot be read or matches no file, as for `validate`. |

### `rename`

```text
probata rename <component/rule> --title TEXT
probata rename <component/rule> --to <component/rule>
```

`--title` edits the title line of the rule in its `.feature` file (the text after `Scenario:`,
`Rule:` or `Feature:`), which changes its reference, since the id is the slug of the title. A rule
tagged `@id:` keeps its reference, and so does a feature tagged `@spec:`: only the title changes.
`--to` gives the rule a new reference, in the same component or in another one, after its author
moved it in its spec. Either way `rename` rewrites every `spec:` and `implements:` mark that names
the rule (except in `exempt` files), every `[[reference]]` to it in the spec files, and moves its
ledger files. A destination that already
holds results is refused and nothing is written; so is a non-UTF-8 file that names the rule.

`--to` is meant for specs that are inconsistent until the rename is done, so `check` errors `P093`
(a reference to a rule that does not exist) do not stop it; any other error does.

A `[[reference]]` is not part of a rule's meaning, so rewriting one never reopens the rule that
holds it. A move to another component changes what both components hold, so the tests of both run
again.

### `migrate`

```text
probata migrate [specs…] [--root dir] [--dry-run] [--offline | --no-share]
```

Writes a project of the form before 0.11 in the present one, all at once: its `probata.toml`, the tags of
its features, its machines and every mark of its files (except in `exempt` files). Then it records again,
at their new fingerprints, the tests, judgments, conventions and composition reviews that held; what was
pending stays pending.

- `[method.x]` with `uses = "bazel/test"` and its `[runner.x]` become `[runner.bazel]`, or nothing when it
  has no settings. Several methods of one extension become one: a rule that asked for two of them had
  passed only if both had, and the longest `timeout` stays.
- A method with an executable of its own keeps its name as `[runner.x]`. A judged one becomes `@agent`,
  `@person`, `@capture` or `@video`.
- Tags that would say nothing, because one extension runs everything, go; the others move to the `Feature`
  when all its rules share them.
- What has no equal here stops it: two methods of one extension with different settings, or a rule two
  extensions prove. It says what and where, and changes no file and no result.

`--dry-run` lists each line it would change and writes nothing. It can run again: in a branch written
before the migration, merge the default branch and run it once more to take its brackets out.

| Exit | When |
|---|---|
| 0 | The project was rewritten, would be, or has nothing to migrate. |
| 1 | Something stops it (on stderr), and nothing changed. |

### `extensions` and `install`

```text
probata extensions [--root dir] [--json]
probata install <folder> [--root dir] [--replace]
```

`extensions` lists the extensions under `extensions/`: name, version, description, and each
capability with its name, what it says it does and how many rules it runs the tests of. A folder whose
descriptor cannot be read, or that names another extension, is listed with its `problem` and the
command exits 1. `install` checks the descriptor of the extension in `<folder>` and copies it to
`extensions/<name>`; an installed one is replaced only with `--replace`. The copy goes first to a
staging folder beside it and is checked there: it refuses a link, copies no hidden file, and
needs every command the descriptor declares, executable, in the copy. Only then does it take the
place of the installed one, which is put back if the swap fails; a failed install changes nothing
and leaves no staging folder. Neither runs any command of an extension
([method protocol](method-protocol.md)).

### `lsp`

A language server over stdio for any LSP editor. On every change it re-analyses all the spec
files of the workspace (`.feature`, `probata.toml`, `<name>.toml` and `adr/*.md`; open buffers in
place of their files on disk), so its diagnostics are those of `check`. In `.feature` files it
also offers:

- **Completion**: after `@`, what proves a rule (each extension and runner, the four judgments and `manual`) and the keywords `decision:`, `id:` and
  `spec:`; the ADRs after `@decision:` and the components after `@spec:`; the keys of a
  description (`Rests on:`, `Criteria:`, `Crosses:`, `Assets:`, `Evidence:`, and in a `Rule`
  `When:` and `Then:`); the ADRs after `Rests on:`; the crossings of the boundaries after
  `Crosses:`; and, after `[[` in a text, everything a reference can name.
- **Hover and go to definition** for the tag or the `Rests on:` value under the cursor (what proves a rule,
  an ADR, a rule named by `@spec:`) and for a `[[reference]]` (terms, rules, ADRs, machines and
  transitions: `Machine/event`, `component/Machine/event`). A definition may be in a
  `probata.toml`, a `<name>.toml` or an `adr/<id>.md` file.

Workspaces: by default the editor's workspace folder is one workspace. The client may pass
`initializationOptions.roots`, a list of folders relative to the workspace folder; each is then
analysed on its own, and a file belongs to the deepest root that contains it (a file under no root
is analysed with the others of its folder). The VS Code extension sends its `probata.roots` setting
here.

## 11. `spec:` marks

A test links itself to a rule or a machine event with a mark in a comment:

```text
// spec: checkout/shipping-price/heavy-parcels
# spec: checkout/shipping-price
// spec: checkout/Order/pay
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
same guard. Anything else is a broken mark (`C003`). A mark says nothing of what runs the
test, since the rule does (§4, *Runners*): one with a name in brackets, `[unit]`, the form before 0.11,
is `C015`, which says what to write instead, and stops `validate`, `status` and `judge`. A mark on a
parent rule does not cite its children.

**In a Markdown file** a `spec:` mark is a citation, not a test. It ties to the rule the section it
sits in, from its heading to the next one of the same level or a higher one, or the whole file when it
comes before the first heading. `coverage`, `context` and `graph` list it apart (`documents`, as
`docs/design.md#States > Closing`). It gives the rule no test and the document no component, and an
edit to it reopens no test; each judgment of the rule rests on that section (§14) and reopens with it.

Production code links itself with `// implements: checkout/shipping-price`, on its own comment
line, using the same comment openers. Its references are components (`checkout`, all of the
component's rules) or rules (`component/rule`, the rule and its descendants), separated by spaces.
An unknown reference is `C011`. An implementation link is not a test: it supplies no result, and
only tells `context` and `graph` which code a rule rests on.

Marks are read from every file that counts under the coverage root, except `.feature` files and the TOML and Markdown spec files of a component, files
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
  A file that implements two components is `C002`, which `check` reports too. A file with no marks is
  no error.
- Every `exempt` path must match at least one file that counts (`C004`).
- An exempt file holds no marks: its `spec:` and `implements:` lines are quoted text.

### The report

For every rule of every component:

- the artifacts (test marks) that cite the rule, as a count of files; a rule nobody cites is shown
  as `— no test cites it`;
- the documents that cite it, or their sections, as `cited in …`.

For every convention (§5), under "Conventions", each check: what runs it, the rule it is on, how
many tests and code files it reads and its state, from the ledger as `status` gives it:

```text
Conventions (checked on each rule that rests on their decision)
  checkout/tests-of-a-held-payment-give-the-time  applies to checkout/hold-payments
    lint on checkout/buyer-completes-purchase: no test, 2 code files: passed
    lint on checkout/refund-window: 1 test, 3 code files: passed
```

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
  "counted_files": 11,                    // every file that counts under the root
  "rules": [
    {
      "ref": "checkout/shipping-price/heavy-parcels",
      "cited_by": [ { "file": "tests/shipping_test.rs", "line": 3, "ref": "checkout/shipping-price/heavy-parcels" } ]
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
  "conventions": [
    { "ref": "checkout/tests-of-a-held-payment-give-the-time", "applies_to": "checkout/hold-payments",
      "checks": [ { "method": "lint", "on": "checkout/refund-window", "tests": ["tests/refund_test.rs:3"],
                    "code": ["src/checkout/order.rs", "src/checkout/refund.rs", "src/checkout/shipping.rs"], "state": "passed" } ] }
  ],
  "problems": [
    { "file": "tests/shipping_test.rs", "line": 9, "code": "C003", "message": "…", "severity": "error" }
  ]
}
```

`documents` lists the documents, or their sections, that cite the rule, and is absent when none does. `implements` is absent when a file has no
implementation links. `conventions` is absent when the specs have none; a check's `on` is `null`
when no rule rests on the convention's ADR, and its `state` is one of `status`'s. A problem's `severity` is `error` or `warning`; `line` is `0` in a problem
that has no line (`C002`, `C005`). `C001` and `C004` point at the spec file and line of the
declaration, with the spec path as given on the command line.

## 13. Views JSON (`probata.views/0`)

`probata view` prints one JSON object:

```text
{
  "schema": "probata.views/0",
  "components": [
    {
      "id": "checkout",
      "files": ["examples/shop/specs/checkout.feature", "examples/shop/specs/adr/hold-payments.md", "examples/shop/specs/checkout.toml"],
      "exempt": [ { "path": "BUILD.bazel", "source": { … } } ],
      "depends": [],
      "rules": 5, "machines": 1, "decisions": 1, "boundaries": []
    }
  ],
  "views": [ … ]
}
```

A component written as a `Feature` with a description, and a rule whose description has lines that
are not `Key: value` (§5), also carry that prose as `description`, one text with its paragraphs. It
is absent otherwise, in both `view` and `graph`, and it is part of no meaning or fingerprint.

`components` lists every component (sorted by ID), with its files, its exemptions,
 the components it depends on, the number of rules, machines and ADRs, and its boundaries
(`boundaries`, each with its consumers, its crossings and the rules that cross them). It is not
filtered by `--ref`.

`views` holds, for each component in ID order: its glossary (if it has terms), one state-machine
view per machine, one decision view per ADR, and one rule view per rule, children included. With
`--against`, every component, rule view, state-machine edge and decision view carries a change mark,
and removed rules, decisions and state machines follow (§17). Every item that comes from a spec carries `source`:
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
| `edges` | One per source state: `[{ "event", "from", "to", "guard": text or null, "source" }]`. A transition with several sources (`from = ["a", "b"]`) gives one edge per source, all with the same `source`. |
| `source` | |
| `change` | With `--against`, only on a machine that was removed: `"removed"`. |

### `rule`

| Field | Value |
|---|---|
| `view` | `"rule"` |
| `ref` | `comp/rule` |
| `id`, `component` | |
| `title` | The rule's title as written. |
| `parent` | `comp/rule` of the parent rule, or `null`. |
| `rests_on` | The ADRs the rule rests on, `component/id`. |
| `applies_to` | For a convention only: the ADR it applies to, `component/id`. Absent on any other rule. |
| `properties` | The rule's properties, name → value as written: `when`, `then`, `verify`, `rests on`, `applies to`. |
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

`probata validate`, `probata judge` and `probata rename` (§10) write what verified each component and
each judgement in the ledger of the root: one line per component and one small JSON file per
judgement. There is no database.

- In a git work tree the ledger is the ref `refs/probata/ledger`: a history of commits whose tree
  holds the files below, under the root's path in the work tree. It is never in the work tree, the
  index or a branch, so nothing is committed, ignored or shown in a pull request (§14, *The ledger
  in git*).
- Anywhere else it is the folder `<root>/.probata/ledger/`, with the same files.

`<root>/.probata/runs/` holds the results of the last `validate` that ran checks (`results.json`),
run logs and the reasoning of judgements (`judgements.jsonl`); `<root>/.probata/.gitignore` keeps
the whole of `.probata/` out of git.

```text
_components-2/<xx>.txt
_targets/<runner>/<xx>.txt
<component>/methods/<rule>/<judgment>.json
<component>/composition/<rule>.json
<component>/conventions/<rule>/<runner or judgment>/<subject component>/<subject rule>.json
```

**Tests: one line per component.** `<xx>` are the first two hexadecimal digits of the BLAKE3 of the
component's id, so there are 256 files at most and components verified in parallel rarely share one.
A line is the component and the last sixteen states at which every one of its tests passed, newest first:

```text
_components-2/fc.txt    checkout 0c1f6d1e8a3b4f6a9e2d7c5b 4b8e2a6c0d9f1e3a5c7b9d1f
```

- There is a line only for a state every test passed at. While one fails or has not run, the results
  of the others stay in the clone that ran them, and that clone does not run them again.
- A test that fails, or starts again, at a state in the line takes that state out.
- Going back to a state in the line (a revert, another branch) runs nothing.
- When there is no room the oldest goes, but never the default branch's.

**Targets: one line per target of a runner.** A runner can say which of its targets passed, each at a
fingerprint of everything it depends on, as the Bazel extension does. `<runner>` is the extension, which every
runner whose `path` is in its folder shares, or the name of a runner of the project's own. `<xx>` are the first two digits of the BLAKE3 of
the target, and a line is the target and the last sixteen fingerprints it passed at, newest first:

```text
_targets/bazel/4e.txt    //shop:pay_test 0c1f6d1e8a3b4f6a9e2d7c5b 4b8e2a6c0d9f1e3a5c7b9d1f
```

- A target another clone passed at its present fingerprint does not run again, even when its component is
  pending: a changed rule whose test did not change runs nothing.
- A target that fails writes no pass, and takes its fingerprint out of the line.
- When there is no room the oldest goes, the default branch's too: that target runs again there.
- `probata validate --list --targets <expression>` lists the targets with no pass at their present fingerprint,
  cited by a rule or not (§10).

**The state of the default branch.** Only when a state has to go out of a line, Probata works out which one the
component has on the default branch: what its files, specs and extensions give at that branch's last commit, whoever
recorded it and on whatever branch. It reads that commit from git and from what the clone keeps to go faster, and
checks nothing out. The branch is the remote's `HEAD`, or its `main` or `master`, asked of the remote, and its last commit is
fetched if the clone lacks it, with no branch or ref moved. Offline, or when the remote does not answer, it is the one the
clone last fetched. Without a remote it is `main`, `master` or the only branch.

- **What it guarantees.** The state of the default branch at that commit does not go out of the line for a
  newer one.
- **When it cannot be told** (no copy of the branch, specs with errors there, another repository inside at another
  commit), no state goes. A new state of a component whose line is full stays in the clone that ran the
  tests, and a join that would take one out is not pushed; the command says so, and the next write that can tell records
  and shares it.
- **What it does not.** The state a pull request will leave is not the default branch's until it is merged: if
  more than fifteen newer ones are recorded before that, it can go, and the tests run again on the default branch. Two pull requests that
  change one component and are merged leave a state nobody has verified yet. A clone that works
  offline knows the branch as it last fetched it, so it can take out the state of a later commit. A test that fails takes its state
  out, the default branch's too. Outside git there are no branches, and the oldest goes.

**What a clone keeps to itself.** The results of a component that has not passed whole, and the
inputs of each last result, which `--why` reads, are in `probata/` in the git folder that every
worktree shares, or in `<root>/.probata/runs/local/` outside git. They are never pushed, and
deleting them loses no pass of the ledger.

**What a clone keeps to go faster.** Also there, in `probata/cache/`: what each file it read holds, by its
content, and what the last validation of each worktree listed. `validate` does not read again a file git says is as it
was, and `validate --list` evaluates again only the components a change reaches. Each line, and each list
as a whole, carries a digest: what is damaged is not used. A change to a spec, to an ignore file or to how tests
run validates the whole project. The cache can be deleted at any moment, and its format is not
one another program can rely on. Outside git there is none.

**Ledgers of earlier versions.** Versions before 0.10 wrote one `methods/…` file for each test. Nothing
reopens on upgrading: such a pass counts for its test until the component has a line. The next command that
records results writes the line of each component whose tests all hold, moves each composition review to its new
fingerprint, and removes the files of the tests once the line holds sixteen states. An earlier version
does not read the lines, so upgrade every clone and CI job that shares the ledger together.

**Judgements: one file each.** `methods/` holds the judgments of a rule by an agent or a person,
`composition/` the reviews of parent rules and `conventions/` the checks and judgments of conventions.

A convention's check or judgment on a subject (§5, *Conventions*) is kept under the convention's
component and names the subject by its reference: `rename` moves it with the convention or with the
subject.

```json
{
  "format": 1,
  "entries": [
    {
      "fingerprint": "de93cafe5a25b0162fb2c8cf17a158b9",
      "verdict": "met",
      "evidence": ["captures/cart.png 9fafd6fe91f750989258917441e63e7c"]
    }
  ]
}
```

- `format` is `1`. A file with any other field, or that is not JSON, is not a ledger file: the
  commands that read it fail.
- `entries` holds the verdicts, newest first, each with its fingerprint, `met`, `unmet` or (for a
  convention's check) `incomplete`, and its `evidence`: for a convention's check, `blake3:<hash>` of every
  artifact the runner reported; for a capture or video judgment, `<path> <digest>` of each
  evidence file it judged; empty for any other judgement.
- Only fingerprints: no dates, no names, no free text.
- Each file keeps the last 64 fingerprints, since every branch writes the same ledger. A new verdict
  at a fingerprint already listed replaces the earlier one.
- What a fingerprint was computed from (its inputs) is not in the ledger: a `role`, an `id` (a
  path, a name, a reference, or `rule` for the unit itself) and a `digest` each, never content, kept
  by the clone that recorded it. `validate --why` (§10) compares that list with the current one.
  An entry of an earlier version may hold an `inputs` list, which is still read.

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

Fingerprints are the first 32 hex digits of a BLAKE3 hash of the list of inputs of the entry,
sorted by role and id (24 digits for the state of a component); a child counts in its parent's composition by its meaning, not its
reference, so renaming it keeps the parent's. A rule's meaning is hashed over its
model without source locations, so moving a rule, reformatting the file or editing a comment
keeps it, and so does changing its id, its title or its parent; changing any property or the ADRs
it rests on changes it, and so does gaining its first child or losing its last one. The `given`
steps of its parents and the content of its ADRs and `assets` count beside it. An
event's meaning is hashed over its transitions (sources, target and guard). A file is hashed over its bytes as [Files and bytes](#files-and-bytes) reads them.

Every JSON value a fingerprint hashes is written with the keys of each object sorted at every
depth and arrays in their order, whatever serde_json features the program that links Probata turns
on, so the command line and any program that links the library compute the same fingerprints and
read the same ledger.

- A **component's state** is the fingerprint of every check its tests prove. It covers the meaning of every
  rule and event of the component (`meaning`), which tests prove which rule (`check`), the test
  files (`test`), every file that says it implements the component or one of its rules
  (`implementation`) and, for each extension or runner that runs its tests, its name, program and settings
  (`method`, `runner`) and its `inputs` and `selectors` (`runner-input`).
  For an extension, also the package's own files (`package`) and the files its selectors
  match (`selector`). When a runner runs any of its tests, also the global files of the project
  (`global`, §4). So one change to any of them reopens every test of the component, and of no
  other. The only link between code and a component is an `implements:` mark: rules, tests and code
  count by content, so moving a file or renaming a rule reopens nothing, and a file that no mark claims and no
  pattern matches is in no component. Another component
  counts only through its contract: for each component this one `depends on`, each of its
  boundaries (`boundary`) and the contract file each names (`contract`), never its code. A
  contract that is not a file that counts
  stops `validate` (exit 2) and names it.
- An **adequate review's fingerprint**, printed by `judge --kind adequate` and never recorded,
  covers the unit's meaning, the meaning of every ADR it rests on (its status, texts and
  replacement), the selection of runners and every test that cites it. A test counts as the whole
  file that marks it (`test`).
- A **composition judgement's fingerprint** covers the contract of the parent rule and of each of
  its direct children (their properties and the ADRs they rest on, never their titles) and the state
  of each component its own `depends on` (`dependency`), without the contracts that one rests on in
  turn nor the global files. So a change in a component reopens the reviews of the components that depend on it directly, not
  of those that reach it through another.
- A **convention check's fingerprint**, for one convention, what runs it and one subject (§5,
  *Conventions*), covers the meaning of the convention (`meaning`), the ADR it applies to
  (`decision`, its status, texts and replacement), the meaning of the subject with its parents'
  `given` and its own ADRs (`subject`, counted by its meaning, not its reference, so renaming the
  subject keeps it), the files of the tests that cite the subject or a rule under it (`test`), the
  files that say they implement the subject, a parent or its component (`implementation`), and the
  runner, package and global files as for a component. A change to one subject's tests or code reopens
  only the checks on that subject; a change to the convention or its ADR reopens all of them.
- A **convention judgment's fingerprint**, for one convention, one judgment of an `agent`
  or a `person` and one subject, covers the same `meaning`, `decision` and `subject`, the
  convention's `criteria`, the kind of judgment and its judge (`method`), the files of the tests
  that cite the subject (`test`), the subject's code (`code`) and the documents or sections that cite
  the subject (`document`).
- A **judgment's fingerprint** covers the meaning of its rule and its `criteria`, the kind of judgment, its judge and their
  instructions, the evidence files, the code an agent or a person reads (`code`) and each document or section
  that cites the rule (`document`), so editing another section of the document reopens nothing.

Validation is therefore incremental: a change re-opens only the items whose fingerprint covers it.
A change to one component's code, tests or rules re-opens all the tests of that component and the
composition judgements of the components that depend on it; every other check stays valid. A change to an ADR, part of the
meaning of the rules that rest on it, re-opens the tests of their components and their judgements; a
change to a child rule re-opens the composition judgement of its parent. A judgment reopens only by
what it cites.

### States

`probata status` gives every unit (rule or machine event) one state from its parts:

- Each check the unit requires (for a convention, each check and each judgment of an agent or a person on each subject, §5): **passed** when it has a `met` verdict at
  its current fingerprint, or the ledger holds the state of its component; **failed** when the verdict there is `unmet`; **stale** when there
  is history (for a test, of its component) but nothing at the current fingerprint; **not verified** when there is none, or
  when no test cites the check (`untested`) or no runner runs it (`unrun`).
- A unit tagged `@manual` shows the reminder as **manual**: it blocks nothing, is not a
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
not verified. So a rule passes when everything that proves it passed, or was judged `met`, at its
current fingerprint; an event, the same. Adequacy does not count: it is reviewed on demand. A
parent passes when its composition was judged `met` and every child passed. `probata validate`
lists the same parts as items (§10).

### The ledger in git

A pass rests on the content of the files (§14, *Fingerprints*), not on a commit: it holds in every
commit whose content gives the same fingerprint, so the ledger does not travel with a branch, and a
squash, a rebase or `git clean -fdx` loses nothing.

- **Reading** (`status`, `context`, `graph`, `validate --list`, `view`) never uses the network. It
  joins the local ref with the remote's copy, `refs/probata/remotes/<remote>/ledger`, reading
  every file with one `git cat-file --batch`. The remote is `origin`, or the only remote there is.
- **Writing** saves in this clone first: the files go to blobs (`git hash-object`), a tree is built
  in a temporary index (`git update-index`, `git write-tree`; the user's index is never used) and
  committed (`git commit-tree`, as `Probata <probata@localhost>`), and the ref moves with
  `git update-ref` only while it still holds the commit the write started from; when another
  process of the clone moved it, the two are joined and swapped again. HEAD, the index and the
  branches are never touched, and no hook runs.
- **Sharing**, at the end of a command that wrote: fetch the remote's ref into its copy, join the
  two (below), push fast-forward (`git push --no-verify <remote> <commit>:refs/probata/ledger`);
  when the remote moved in between, wait a random time (half to all of a ceiling that starts at
  50 ms and doubles, up to 1 s), then fetch, join and push again, up to 8 times: under 5 s of
  waiting in all. It never forces. A write that still did not get through keeps its result for the
  next write ([ledger contention](ledger-contention.md) measures it with 40 clones at once).
  `validate`, before it runs checks, also fetches, so what a teammate passed does not run again.
- **Without the network or permission** (offline, a fork, a read-only token) a write says so on
  stderr, keeps its commit in this clone and shares it with the next write; the command does not
  fail for it. `--offline` or `PROBATA_OFFLINE=1` keeps every write in the clone.
- **Read-only** (`--no-share` or `PROBATA_NO_SHARE=1`): fetch as usual, commit to the local ref,
  never push, and say so in one line on stderr. `status` with `PROBATA_NO_SHARE=1` does not count
  those files as waiting to be shared.
- The first fetch adds `+refs/probata/ledger:refs/probata/remotes/<remote>/ledger` to the clone's
  `remote.<remote>.fetch`, so a plain `git fetch` brings the teammates' passes from then on. Until a
  clone has read the remote's ledger, `status` says so.
- In CI, give the job `contents: read` only (`permissions: contents: read` in GitHub Actions; the
  token a CI app such as Bitrise gives each build already is) and run
  `PROBATA_NO_SHARE=1 probata validate`. It reads the teammates' passes, runs what is not covered
  and pushes nothing.
- Why the CI should not write: no git host scopes a token to one ref, branch rulesets cover
  branches and tags but not `refs/probata/*`, and whoever can write the ref can record a pass that
  never happened. Anyone who can push can write it, as anyone could commit the ledger before.
- What that costs: the CI's passes are not shared, so developers validate before they open a pull
  request. To reuse a CI run anyway, the CI writes `validate --report` as an artifact and a
  developer imports it with `validate --import` (see the method protocol); the CI still writes
  nothing.

### Joining two versions

Two versions of the ledger, the local ref and the remote's, are joined file by file against their
common base: a file changed on one side only takes that side, a file removed on one side and
unchanged on the other is removed (so what `rename` moved stays moved), and a file removed on one
side and changed on the other keeps the change. A file changed on both sides is joined, a file of components
line by line:

- The result takes the newest fingerprint of each side in turn, ours first, then the next of each,
  and so on; each fingerprint once; at most 64, or 16 states in the line of a component, and among them the default
  branch's (*The state of the default branch*).
- What either side took out since the common base stays out, so a state a test failed at on one side
  does not come back from the other.
- When the same fingerprint was recorded on both sides, `unmet` wins over `incomplete`, which wins
  over `met`, and the evidence of both is kept.
- Joining a file with itself changes nothing.
- When either side is not a ledger file Probata can read, nothing is joined: this clone's version
  is kept, the command says which file on stderr, and the other stays in the history of the ref
  (the join is a commit with both as parents).

There is never a conflict to resolve.

## 15. Diagnostics

Codes are stable, and each appears once below. `P` codes are errors from `check` (and block `view`,
`coverage`, `validate`, `judge` and `status`) about the model the files give, `G` codes are errors
in the files themselves, `W` codes are warnings, and `C` codes are problems found by `coverage`.
A diagnostic is printed with the file and line it is found at (§9).

### Errors (`P`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `P000` | cannot read: … | A spec file could not be read, or is not UTF-8. |
| `P010` | `p`: paths are relative to the repository root, without `.` or `..` | An `exempt` path that is empty, absolute or has a `.` or `..` segment. |
| `P011` | `x` is not a valid … name | A component (the slug of a feature's title), ADR (its file name), state or event name that is not kebab-case, or a machine name that is not a type name. |
| `P014` | term `x` needs `says` | A term whose `says` is blank. |
| `P060` | state `s` is declared twice | A duplicate state in a machine (the repeat is ignored). |
| `P061` | states are listed as `states = ["a*", "b", "c!"]` | A `states` that is not a list of texts. |
| `P062` | a transition is `{ event = "…", from = ["…"], to = "…" }` / a machine holds `verify`, `states` and `transitions` | A transition that is not such a table, or a key a machine does not hold. |
| `P064` | machine `M` needs `states = […]` | A machine without states. |
| `P065` | machine `M` has no initial state | No state marked `*`. |
| `P066` | `s` is not a state of `M` | A transition names an undeclared state. |
| `P067` | `s` is final and cannot have transitions out | A transition from a final state. |
| `P068` | `e` from `s` is declared twice with the same guard | Duplicate event, source and guard. |
| `P070` | `comp/id` is already declared at file:line | Two declarations with the same ID in a component (terms, rules, machines, boundaries and ADRs share one namespace). Reported at the later one. |
| `P090` | a component does not depend on itself / `depends on c` is already declared | A self or repeated dependency. |
| `P091` | `c/Name` belongs to `c`: add `c` to the dependencies of `comp` | A citation of another component without depending on it. |
| `P092` | there is no component `c` (known: …) | A dependency names no component. |
| `P093` | `[[r]]` names nothing declared in `comp` | A `[[reference]]` in a text that resolves to nothing. |
| `P094` | ADR `d` requires a nonblank title and body | A malformed ADR (§4). |
| `P095` | ADR `d` supersedes unknown decision `x` / cannot supersede itself / is already superseded / conflicts with `y` / cyclic ADR replacement | A supersession that does not hold: it names no ADR, the ADR itself, one already replaced, one another ADR also replaces, or it closes a cycle. |
| `P096` | `Rests on c/d` names no decision / repeated decision `d` / `applies to c/d` names no decision / a convention applies to one decision | An unknown or repeated item of `Rests on`, counting `@decision:` tags; an `Applies to` that names no ADR, or more than one `Applies to` line. |
| `P112` | unknown property `p` | A property the model does not have (§5). |
| `P113` | rule `r` needs `p` | A required property is missing: a scenario with no `When` or no `Then`. |
| `P114` | `p` needs non-empty text, or a list of them | A `when` or `then` whose text is blank. |
| `P117` | not a valid runner name / a runner's path is relative to the root | A malformed runner (§4). |
| `P119` | what runs the tests is missing, repeated or not valid | With several extensions or runners a rule or a machine names one, and one only; a runner has one table and a kebab-case name of its own; an extension's `path` is the extension's; an extension offers one capability; a machine lists no judgment (§4, *Runners*). |
| `P120` | a table in `given` follows the step it belongs to / a step needs text | A malformed `given` (§7). |
| `P121` | every row of a table has the same number of cells / `examples` is a table | A table with rows of different widths, or `examples` that is not a table of a header and at least one row (§7). |
| `P122` | `<name>` names no column of the rule's `examples` | A placeholder in a step that is not a column of `examples` (§7). |
| `P123` | rule `r` is judged: give `criteria` | `Criteria` missing on a rule a judgment proves, present on one none does, or not a non-empty list of texts (§5). |
| `P124` | rule `r` is judged on a capture or a video: give `evidence` | `Evidence` missing on a rule a capture or a video proves, present on one none does, or not a list of relative paths (§5). |
| `P125` | ADR changed or removed since the baseline | Preserve the earlier record and append a successor with `supersedes`. |
| `P126` | assets needs a non-empty list of paths or globs | `Assets` that is not a non-empty list of relative paths inside the root (§5). |
| `P127` | units whose ledger files differ only by case: `a` and `b` | Two units whose ledger paths differ only by upper or lower case collide on case-insensitive disks. Rename one of them. |
| `P140` | boundary `b` needs `p` / `p` of boundary `b` is empty or malformed | A boundary without its title, consumers, compatibility or crossings, with an unknown key, a malformed value, a repeated crossing, or writers without data (§4). |
| `P141` | consumer or writer `x` of boundary `b` names no component | A consumer or writer given by name that is not a component; write an outside consumer as `{ outside = "…" }` (§4). |
| `P142` | `x` names no operation, event or data of a boundary | A `Crosses` item that names no crossing (§5). |

### Files (`G`)

| Code | Meaning |
|---|---|
| `G001` | A `.feature` file is not Gherkin. |
| `G002` | A feature's title has no letter or digit: its slug is the component's id. |
| `G003` | Steps are not in the order `Given`, `When`, `Then`. |
| `G004` | A `Background` outside a `Rule` and outside a `@spec` feature. |
| `G005` | A doc string in a step. |
| `G006` | A table on a `When` or `Then`, a cell that holds `|`, or an `Examples` with no table. |
| `G007` | A scenario with more than one `Examples`. |
| `G008` | A `Background` with `When` or `Then` steps. |
| `G009` | A description line `Key: value` with no value. |
| `G010` | A TOML file that does not parse. |
| `G011` | A table or key `probata.toml` or a component's TOML file does not hold, or one with a bad value. |
| `G012` | A bad ADR: no front matter, an unknown key, an unclosed header, or no component to belong to. |
| `G013` | A scenario or `Rule` whose title has no letter or digit. |
| `G014` | A component's TOML file with no `.feature` of its name beside it, given to the reader directly. |
| `G015` | A `@spec:` that is not `<component>.<name>`. |
| `G016` | An `@id:` that is not lowercase letters, digits, dots and hyphens. |

### Warnings (`W`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `W104` | state `s` of `M` cannot be reached from an initial state | Unreachable state. |
| `W105` | state `s` of `M` has no way out and is not final | A dead end not marked `!`. |
| `W106` | `depends on c` is never used | A dependency nothing in the component cites. |
| `W107` | term `t` is cited by no `[[t]]` | A term no text cites: say where it applies, or drop it. |
| `W110` | rule `r` rests on `c/d`, which is superseded: rest on `c/e` instead | A rule resting on an ADR that a later one superseded, or a convention applying to one: the rule still checks, but what it was judged against no longer stands. |
| `W111` | boundary `b` declares operation `x`, but no rule crosses it | A crossing of a boundary without a rule that says what it does (§4). |
| `W113` | runners `a` and `b` run `p` with the same settings | Each pass runs the same tests twice: verify the rules with one of them (§10, `check`). |
| `W114` | proposed file `f` is not a spec under the paths read: it is not read | A library caller's proposal adds or replaces a file that reading the folder would not read once written: outside the spec paths, inside a hidden, `target` or `node_modules` folder, ignored by `.gitignore` or `.probataignore`, or not a spec file by its name ([library](library.md)). |
| `W115` | tag `@t` says nothing of how the rule is proved, and `@m` does | A tag a typo away from one that says what proves a rule: any other tag is not Probata's, so a typo would be silent. |
| `W116` | `k:` is not a key of a description, and `r:` is | A description line whose key is a typo away from `Rests on`, `Applies to`, `Criteria`, `Crosses`, `Assets`, `Evidence` (or, in a `Rule`, `When`, `Then`): it would be read as prose. |
| `W117` | convention `r` applies to `c/d`, and no rule rests on it | A convention whose ADR no rule rests on: it has nothing to check and cannot pass (§5, *Conventions*). |
| `W118` | `f` has N lines and its `implements:` marks bind it whole | A Markdown document of more than 500 lines whose `implements:` marks all sit before its first heading: any edit to it reopens everything that cites it. Put each mark under the heading of the section it implements ([implementation links](impact.md)). Reported by `probata check`, which reads the files of the root. |

### Size limits (`W119`, `P150`–`P152`)

`check` reads the files of the root and warns about a component that has grown past what one component
should hold, or fails on one too large to validate on its own, because a change to anything it
rests on reopens its results.

| Code | Message (abridged) | Meaning |
|---|---|---|
| `W119` | component `c` has n rules, or n files that say `implements:` it; split it by spec file… | More than 30 rules or more than 40 files. A rule that tests or a judgment prove counts, and so does each event of a machine; a parent rule that only groups does not. The message says [how to split it](#how-w119-says-to-split-a-component). |
| `P150` | component `c` has n files that say `implements:` it | More than 100 files mark the component or one of its rules. Split it. |
| `P151` | `f` is an input of n components | A file implements or tests more than 3 components. A document that cites rules is no input of their components, and a runner's program, inputs, selectors and package are declared in `probata.toml`: neither counts. |
| `P152` | rule `r` is judged but no file says `implements:` it | An agent or person judgment with no mark on the rule or a parent rule would read the code of the whole component. Mark the files that implement the rule. |

#### How `W119` says to split a component

The parts are its spec files, joined two by two, those that changed together most first, while the result
has at most 30 rules and 40 files. Two spec files changed together in a commit that changed both, or the
code marked as implementing their rules. They are joined when at least a third of the commits of either
are of both, or when one has fewer than 10 rules and they share any. A file that marks the whole component
goes to the part it changed most with, and one that changed with none is named as `still to place`. When all
the rules are in one spec file, the message names the implementing files that changed together instead.

It reads the last 1000 commits that are not merges, and leaves out those that changed more than half of the
parts. A folder without git, or a clone without history, gives one part per spec file. It is a
suggestion: whether two rules are about the same thing is for the author to decide.

### Coverage problems (`C`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `C002` | implements `a` and `b` | A file whose `implements:` marks name two components. Error, of `check` too. |
| `C003` | `ref` is not a reference / there is no component / has no rule / has no machine / has no event / event `e` has n transitions with different guards | A broken `spec:` mark. Error. |
| `C004` | `exempt p` matches no file that counts | An exemption that matches nothing. Error. |
| `C008` | `spec: x` has `c`, which no reference has | A mark with characters no reference has; it is not read. Warning. |
| `C011` | Invalid implementation link | A production annotation must name a declared component or rule. |
| `C014` | contract `p` of boundary `b` is not a file that counts | Error. |
| `C015` | `spec: x [m]` names a method, the form before 0.11: write `spec: x` | The rule says what runs its tests, not the mark. Error, of `check` too, and it stops `validate`, `status` and `judge`. [`probata migrate`](#migrate) rewrites every mark. |

Positions: a Gherkin error carries the line the parser stopped at, and a model error the line of the
scenario, `Rule`, key or table it is about (§9). `P070`, the dependency and reference checks
(`P090`–`P093`), the decision checks of `P095` that need the whole model, `P096`, `W110` and `W117` (at the
line of the rule or of its `Applies to:`), the unused check `W107`, and the machine checks `P066`–`P068`, `W104` and `W105`
point at column 1 of the line involved (for `W104` and `W105`, the machine's first line).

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
      "properties": { "when": "the parcel weighs more than 30 kg", "then": "shipping costs 12 €", "verify": ["bazel"] },
      "implementation_files": ["src/checkout/shipping.rs"],
      "source": { "file": "examples/shop/specs/checkout.feature", "line": 20 },
      "tests": ["tests/shipping_test.rs"],
      "state": "not-verified",                       // passed, failed, stale, not-verified, manual, or null
      "why": "bazel test missing"
    }
  ],
  "decisions": [
    { "ref": "checkout/hold-payments", "component": "checkout", "id": "hold-payments", "status": "accepted",
      "title": "…", "body": "…", "supersedes": null, "superseded_by": null,
      "rested_on_by": ["checkout/buyer-completes-purchase", "checkout/refund-window"], "source": { … } }
  ],
  "machines": [
    { "ref": "checkout/Order", "component": "checkout", "id": "Order", "verify": ["bazel"],
      "states": [ { "id": "placed", "initial": true, "final": false }, … ], "source": { … } }
  ],
  "events": [
    { "ref": "checkout/Order/pay", "component": "checkout", "machine": "Order", "event": "pay",
      "transitions": [ { "from": ["placed"], "to": "paid", "guard": null } ],
      "tests": ["tests/order_test.rs"], "state": "not-verified", "why": "…" }
  ],
  "tests": [
    { "file": "tests/order_test.rs", "cites": ["checkout/Order/pay"],
      "methods": [ { "rule": "checkout/Order/pay", "method": "bazel", "lines": [3],
                     "runner": "extensions/bazel/probata-bazel", "state": "missing" } ] }
  ]
}
```

| Field | Value |
|---|---|
| `components` | Every component, sorted by ID: the components it depends on, its `exempt` paths, and where it is first declared (`source`, or `null`). |
| `rules[].title` | The rule's title as written. |
| `rules[].description`, `components[].description` | The prose, when there is any (§13). |
| `rules[].parent` | The parent rule, `component/rule`, when the rule is a child; absent otherwise. |
| `rules[].properties` | The rule's properties, name → value as written. |
| `rules[].rests_on` | The ADRs the rule rests on, `component/adr`; their status is in `decisions`. |
| `rules[].applies_to` | For a convention only (§5): the ADR it applies to, `component/adr`. Absent on any other rule. |
| `rules[].implementation_files` | The files whose `implements:` link names the rule, its parents or its component. |
| `rules[].composition` | For a rule with child rules: `missing`, `stale`, `met` or `unmet`. |
| `rules[].tests`, `events[].tests` | The test files that cite the unit. Production code that carries a mark is not listed. |
| `rules[].documents` | The documents, or their sections, that cite the rule (§11). Absent when none does. |
| `machines`, `events` | Every machine with its states (`initial`, `final`) and what runs their tests (`verify`), for drawing it; each event once, with its transitions. |
| `decisions` | Every ADR: its status, title, body, the ADR it replaces and its successor, and the rules that rest on it. |
| `state`, `why` | As `probata status --json` gives them (§10, §14). |
| `tests[]` | Every test file and the units it cites; `methods` lists, for each rule or event it serves, what runs it (`method`), the lines of its marks, the program (`runner`) (or `null`), its `state` as `validate` sees it (`valid`, `missing`, `stale`, `unmet`, `incomplete`) and, when the runner reported them, its `artifacts`. |

When the files of the root cannot be read, every `state` and `why` is `null` and `tests` lists
nothing. Every rule and event appears once, in model order; absent lists are `[]`.

## 17. Change marks (`--against`)

A change to the specs is read over a baseline: `probata view --against <git-rev>` and `probata graph
--against <git-rev>` read the spec files under the same spec paths at that revision (with
`git ls-tree` and `git show <rev>:<path>` from the current directory; nothing is checked out) and
mark every item of their output against them. A client then draws each spec and ADR as a sheet
with its mark, folds what did not change, and shows what each changed item held before.

| Mark | Meaning |
|---|---|
| `"change": "new"` | The baseline has no item with this reference. |
| `"change": "changed"` | Its meaning differs. `"was"` holds the previous value of exactly the fields that changed, as the model holds them (`null` for a field the item lacked). |
| `"change": "renamed"` | A rule only: the baseline held the same meaning under another reference in the same component and under the same parent, with another title. `"was"` holds its old `ref`, and its old `title` and `parent` when they differ. A parent's rename renames its children. |
| `"change": "moved"` | A rule: the baseline held it, same title and meaning, under another parent or component. `"was"` holds its old `ref` and `parent`. An ADR: the baseline held it, same ID and content, in another component. `"was"` holds its old `ref`. An ADR that only moved is the same one for the rules that rest on it, so a rule that moves with it is `moved` too; a rule that stays and names its new reference is `changed`. |
| `"change": "removed"` | The baseline had it and the working tree does not, nor under another reference. It is kept, with its old content. |
| `"change": "unchanged"` | Same meaning. |

Items are compared by meaning (§14), never by layout: moving a rule, reformatting it or editing a
comment leaves it `unchanged`.

Prose is not meaning. A component or rule whose `description` differs keeps its mark and counts as
before, and `"was"` also holds `description`, the earlier text or `null`: this is the one case where
an `unchanged` item carries `was`.

A rule marked `changed` whose steps differ also carries `step_changes`, its `given`, `when` and
`then` steps before and after as one list each, in order:

```text
"step_changes": {
  "given": [ { "text": "a buyer", "change": "unchanged" },
             { "text": "a seller", "change": "removed" },
             { "text": "an escrow", "table": [["holds"], ["money"]], "change": "added" } ],
  "when":  [ { "text": "the buyer pays", "change": "unchanged" } ]
}
```

A step that was reworded is one removed and one added. A section neither version has is absent. The
steps of a parent's `Background` are compared on the parent.

| Item | Compared over | Marked in |
|---|---|---|
| component | `depends`, `exempt` | `components[]` of both outputs |
| rule | its meaning: `title`, `properties`, `parent`, `rests_on` | `rules[]` (graph); the `rule` view (views) |
| event | its `transitions` | `events[]` (graph); each edge of the `state-machine` view |
| ADR | `status`, `title`, `body`, `supersedes`, `superseded_by` | `decisions[]` (graph); the `decision` view (views) |

A removed rule or ADR keeps its old content (in the graph, with `tests` empty and `state` and
`why` `null`); a removed event comes back as its old edges, and a removed state machine whole, with
its `states` and `"change": "removed"` (`machines[]` of the graph; its `state-machine` view, every
edge removed). Each entry of `components` gains `counts`, its own `rules`, `events` and
`decisions` in the shape of the totals below, which they add up to; a moved item counts where it is
now. Both outputs gain a top-level
`against`:

```text
"against": {
  "rev": "HEAD~1",
  "counts": {
    "components": { "new": 0, "changed": 0, "removed": 0, "unchanged": 1 },
    "rules":      { "new": 0, "changed": 1, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 4 },
    "events":     { … },
    "decisions":  { "new": 0, "changed": 0, "moved": 0, "removed": 0, "unchanged": 1 }
  },
  "reopens": {
    "tests": ["tests/shipping_test.rs"],
    "judgements": [
      { "ref": "checkout/shipping-price", "kind": "composition" },
      { "ref": "checkout/shipping-price/heavy-parcels", "kind": "judgment", "method": "agent", "by": "agent" }
    ]
  }
}
```

`reopens` says what the change opens again in validation, in the working tree (§14). A component
reopens when a rule or an event of it is new, changed or removed, a rule moves into or out of it, an ADR one of its
rules rests on changes or moves, or the settings of a runner of its tests change: `tests` then has every test file of it that
a runner runs, and `judgements` the composition of each parent rule of the components that depend on
it. A rule that is new, changed, renamed or moved also reopens the composition of its parent, of the parent it left, or its own when it has
children.

`judgements` also has one entry of `"kind": "judgment"` for each judgment (§4) that the
change to the specs leaves pending: the rule (`ref`), the judgment (`method`) and who judges it (`by`, `agent`
or `person`). That is a new, renamed or moved rule, or one whose meaning, parent's `given`, ADRs,
judgment, judge or instructions path changed. A convention judged on each rule that follows it
gives one entry per rule, with `on`. As with `tests`, a change to code or evidence alone is not
listed: `validate` says what is pending. Entries are ordered by `ref`, `kind`, `method` and `on`.
When the files under the root cannot be read, both lists are empty.

The specs at the revision may have errors: they are compared as far as they can be read, with a
note on stderr. A revision git does not know exits `2`.
