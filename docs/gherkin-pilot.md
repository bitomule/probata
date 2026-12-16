<!-- implements: language -->
# Gherkin pilot

Can Probata's own language give way to Gherkin? This pilot reads `.feature` files as specs, next
to `.probata` ones, and converts two real components to see what fits, what is missing and what
the options are. It decides nothing: the last section lists what a decision would rest on.

## What was built

- **`.feature` reader** (the `gherkin` crate): a `Feature` is a component, a `Scenario` a rule, a
  `Rule` a parent. It builds the same model as a `.probata` file.
- **`probata.toml`, `<component>.toml` and `adr/<id>.md`** for what Gherkin has no place for:
  methods and runners; dependencies, exemptions, terms, boundaries and machines; ADRs.
- **Two components converted**: `examples/shop` and Probata's own `specs/ledger.probata` (now
  `specs/ledger.feature`). The originals are kept in [`corpus/gherkin-pilot/`](../corpus/gherkin-pilot/)
  as the proof. Everything else stays `.probata`, and `probata check specs` reads both formats
  in one run.
- **The measure**: the converted files give the same model, the same `view` without positions and
  the same fingerprint for every rule, decision and event as the originals, so every pass the ledger
  holds stays valid. A test records passes for the `.probata` shop, swaps in the Gherkin files, and
  `validate` leaves the same items to judge and runs nothing again (`src/gherkin_tests.rs`).

The format is documented in [the reference](reference.md#gherkin-toml-and-markdown-files).

## The correspondence

| Gherkin | Probata |
|---|---|
| `Feature: Checkout` | `component checkout` (slug of the title) |
| `Rule: Shipping price` | a parent rule that groups its scenarios |
| `Scenario:` / `Example:` | a rule; its id is the slug of the title, under its `Rule`'s id |
| `Background:` (in a `Rule`) | the `given` of the parent |
| `Given` / `And` / `But` | `given`, in order; a data table follows the step it belongs to |
| `When`, `Then` | `when`, `then`: a text for one step, a list for several |
| `Scenario Outline` + `Examples:` | `examples`, and the `<name>` placeholders |
| `@unit @flow` | `verify: [unit, flow]` for the tags that name a declared method |
| `Rests on: …`, `Criteria: …`, `Crosses: …`, `Assets: …`, `Evidence: …` in the description | the property of that name, one list item per line |
| `# language: es` | `Característica`, `Regla`, `Escenario`, `Dado`, `Cuando`, `Entonces` |
| `// spec: checkout/shipping-price [unit]` in a test | unchanged |
| `probata.toml` | `method … uses`, `method … judged`, `runner` |
| `<component>.toml` | `depends on`, `exempt`, `term`, `boundary`, `machine` |
| `adr/<id>.md` with front matter | `adr <id> { title, body, supersedes }` |

## The gaps, one by one

**1. The id of the component.** Taken: the slug of the `Feature` title, as a rule's id is the slug
of its title. It fits. Alternatives were the file name or a `@component:` tag; neither was needed.

**2. More than two levels, and parents with a contract.** Gherkin has `Rule` and `Scenario` and no
third level, and a `Rule` has no steps. Taken: a `Rule` groups, with no third level, so a `.probata`
with deeper nesting cannot be converted. This was not hit: both components have two levels. What
was hit is the other half: `examples/shop`'s *Shipping price* is a parent with a `when`, a `then`
and a `verify` of its own, which the plan expected the pilot not to need. Taken: `When:` and `Then:`
lines in the `Rule`'s description are the parent's contract, and the `Rule`'s tags are its `verify`.
It works and is exact, but it is the one place where the description is not prose and not
Gherkin-native: a contract that lives in a `Rule` is written with colons, one that lives in a
`Scenario` is written with steps.

**3. Several `When` or `Then` steps.** Taken: a list, in order; one step is the text it is today.
This needed a change to the language, not only to the reader: `when` and `then` accept a list of
texts (§5), with the same checks per step. The fingerprint of a rule with one step is unchanged.

**4. Methods.** Taken: tags that name a declared method are `verify`, inherited from the `Feature`
and the `Rule` as Gherkin does; any other tag is ignored. Two consequences. A tag names a method
only if the method is declared, so reading takes three passes (`.probata` and `probata.toml`, then
features, then the files that hang from them). And a mistyped tag is silent unless it was the
rule's only one (then `P113`: no `verify`). A `Rule`'s tags are inherited by its scenarios, and give
the `Rule` a `verify` only when it has a contract of its own.

**5. Properties with no syntax in Gherkin** (`rests on`, `criteria`, `crosses`, `assets`,
`evidence`). Taken: `Key: value` lines in the description, one list item per line. They sit between
the title and the steps, are read with the line they are on, and keep working with `# language:`
because the keys are always English. Costs: a mistyped key is prose, silently; and these lines are
a second notation inside Gherkin that no Cucumber tool knows. The alternatives (tags with a value,
or one entry per rule in the component file) were not tried.

**6. What is not a rule.** Taken as planned: `probata.toml` for methods and runners,
`<component>.toml` for dependencies, exemptions, terms, boundaries and machines, and one Markdown
file per ADR. It fits, with four details found on the way:

- The text of an ADR body is part of its fingerprint, and a `.probata` body keeps the line breaks
  inside its `"""`. The Markdown body is read with one line break on each side, so both have the
  same fingerprint; a body written on one line in `.probata` would not match.
- A boundary tells a component (`pay`) from an outside consumer (`"any client"`) by the quotes, which
  TOML strings do not have. Taken: `{ outside = "any client" }`.
- Order is meaning in a `.probata` file (machines, terms, transitions), so the TOML is read in the
  order written (`toml`'s `preserve_order`).
- Gherkin puts a feature's own scenarios before its `Rule`s, so the order of the rules of a file
  is not kept: the shop's two top-level rules now come before *Shipping price*. Fingerprints
  hash each rule alone and do not change; `view` lists them in another order.

**7. State machines.** Taken: TOML, `states = ["placed*", "delivered!"]` and a list of
`{ event, from, to, guard }`. It fits and each event keeps its own line in diagnostics. It loses the
one-line `cancel: placed | paid -> cancelled [guard]` and the shape of a diagram. A Mermaid
`stateDiagram` in Markdown would read better, and is a parser of its own.

**8. Tools.** `check`, `view`, `graph`, `context`, `coverage`, `status` and `validate` read the
model, so they work on features. They report Gherkin errors with file and line and the new `G`
codes. Not covered, as planned: `probata fmt` (which skips them), the language server, and the VS
Code extension, which only know `.probata`. Two more were found: `rename --title` refuses a rule
that is in a feature (retitle it there, then `rename --to`), and `rename --to` does not rewrite
references in `.feature` or TOML files. Cucumber's own editor extensions cover highlighting and
formatting of the feature half.

**9. Running the scenarios.** Not done: tests still link to rules with `spec:` marks. A `cucumber`
extension where the scenario is the test is the next step the pilot makes possible.

## What else did not fit

- **The order of properties is part of the fingerprint.** A `.probata` rule keeps its properties in
  the order written, and the model hashes them in that order. A feature has one order: `given`,
  `when`, `then`, `verify`, `examples`, then the description keys in the order written. Both components
  were already in that order; a `.probata` rule that has `verify` before `then` would be reopened
  once when converted. Making the fingerprint independent of order would fix it for every format,
  but it reopens every rule of every project once.
- **A table is text.** The text of `examples` and of a `given` table is hashed as written, padding
  included. A `.feature` table is written `| a | b |` with one space; a `.probata` table with
  columns aligned (as in the reference) hashes differently.
- **Description keys go before the steps.** The description is the text between a title and its
  first step; `Rests on:` written after a step is not Gherkin (`G001`).
- **`Background` of a `Feature`** has no rule to belong to: `G004`. Only a `Rule` may have one.
- **One `Examples` table per rule** (`G007`); `.probata` has one too.
- **Weight.** The `gherkin` crate adds 46 packages to `Cargo.lock` (`peg`, `textwrap` and its Unicode
  tables, `typed-builder`) and a build script; `toml` a few more. A program that links Probata as a
  library with `default-features = false` still gets them. A feature flag would give the
  dependency back, at the price of two ways to build the library.
- **What the crate gives.** Lines for features, rules, scenarios and steps, but not for description
  lines (found by searching the file), not the position of a parse error as data (read from its
  message), and not comments, so it cannot rewrite a file. An unknown `# language:` is a fatal
  error with no message of its own.

## Options

| | What it is | Cost | Gives |
|---|---|---|---|
| **A. Stop here** | Keep both formats; use Gherkin where a team already has features. | None beyond what is built. | A project can adopt Gherkin per component. |
| **B. Generalise** | A `probata convert` for the rest of the specs, `fmt` for features (through a Cucumber formatter), the language server and VS Code on `.feature`, `rename` across formats. | A few weeks of tooling; the fingerprint-order and table-text questions above, decided once. | One format for new work, `.probata` for existing. |
| **C. Replace** | Drop `.probata` and its tools. | B, plus a migration of every project (their fingerprints move once) and giving up the one-line forms (machines, `rests on`, parents with a contract). | One notation, and Cucumber's tools. |
| **D. Run the scenarios** | A `cucumber` extension where the scenario is the test; marks only for what no scenario runs. | A runner and step definitions per language; this is Cucumber's work, not Probata's. | A spec that is also its test, the strongest argument for Gherkin. |

My reading: **A**, with the fingerprint-order decision taken now, because it is the only thing that
gets more expensive with every project that adopts either format. B and D are worth deciding
once a team wants them, and C is not supported by what the pilot found: the three things it
needed from Probata (a parent's contract, lists of steps, one-line properties) are all
extensions of Gherkin rather than uses of it.
