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
- **Tags with a value** (`@spec:<component>.<name>`, `@id:<id>`, `@decision:<id>`) for projects that
  write many features per component, with stable ids and decisions as tags. Added after comparing
  against a real Gherkin spec corpus (below).
- **Editor support for `.feature` files** in `probata lsp` and the VS Code extension: diagnostics,
  completion of methods, decisions, description keys and crossings, hover and go to definition.
- **Typo warnings** (`W115`, `W116`) for a tag or a description key one typo from a real one.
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
codes. `probata lsp` and the VS Code extension now work on `.feature` files too (diagnostics,
completion, hover, definition; see below). Still `.probata`-only: `probata fmt` (a `.feature` is
formatted by a Cucumber tool; Probata does not touch it), and `rename`: `--title` refuses a rule
that is in a feature (retitle it there, then `rename --to`), and `--to` does not rewrite references
in `.feature` or TOML files.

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

## What a typed language gave, and where it went

`.probata` is a closed grammar: every declaration, property and value has a place, and anything
else is an error at its line. That is what "typed" meant. Splitting the checks Probata makes by what
they need:

| | Codes | In a `.feature` |
|---|---|---|
| The text of the file is well formed: strings, braces, `;`, the first statement, the properties a rule may have, no property twice | 16 of the 49 `P` codes | **Replaced** by Gherkin's own parser (`G001`) and the `G` codes. |
| The model is consistent: names are kebab-case, methods exist, `depends on` is declared before another component is cited, `rests on` names an ADR that stands, `[[term]]` resolves, machine states exist and are reachable, `examples` columns match their placeholders, tables are rectangular, a judged rule has `criteria`, boundaries and `crosses` resolve | the other 33 `P`, the 10 `W` and the 6 `C` codes | **Kept, unchanged.** They run on the model, and a feature builds the same model. A test shows it on the shop; the real corpus below fires `P096`, `P093`, `P113` and `P122` on features. |
| Fingerprints, the ledger, staleness, the graph, `context`, `coverage` | | **Kept.** They never saw the syntax. |

So what Probata's typing bought lives in the model, not in the notation, and survives. What the
notation bought on top of it is lost or reduced:

- **The closed world.** In `.probata` a misspelt property is `P112`. In Gherkin a misspelt key is a
  line of prose and a misspelt tag is another tag. `W115` and `W116` catch the typo that is one or
  two edits from a real name; they cannot catch a wrong word that is not close to anything. This is
  the real loss: a heuristic where there was a guarantee.
- **The slot a name is in.** The language server knew from the grammar whether the cursor was in a
  `verify` list, after `rests on` or inside a text. For features it reads the lines above the cursor
  instead (a tag line, a description before the first step, a value after a key), which covers tags,
  description keys and their values. It does not complete inside steps (no `[[ref]]`, no state names),
  and it only knows English keywords.
- **`fmt`.** One canonical layout does not exist for features.
- **A text that is only text.** In `.probata` a text is Probata's: `[[term]]` is a reference and
  `<name>` a placeholder. In a feature the steps are the author's prose, and the same syntax
  collides with it (see the corpus below).
- **Rename across files.** `[[references]]` and `rests on` in `.probata` are rewritten by `rename`; the
  same lines in features and TOML are not.

Can the editor give back the autocompletion? Yes, for what has a slot, and it does now: the answer to
"can we make the LSP" is built and tested (`src/lsp.rs`), and works from VS Code on any project with
features. The cost is that it is a second, heuristic reader of the file, next to Gherkin's parser.

## Against a real Gherkin spec corpus

Alondra wrote its own specs as Gherkin before this pilot. Its repository, at a commit of 2026-12-10,
has 191 `.feature` files in 32 components, 1,274 scenarios, a `boundary.toml` per component
and a decision per Markdown file (68). Counting its constructs against the pilot's first mapping showed
the pilot had picked the wrong unit, and it changed what the pilot supports.

| In the corpus | Count | What it says about the pilot |
|---|---|---|
| A `Feature` is one behaviour of a component | 191 features, 32 components | The pilot made a `Feature` a component. In real use a component has about six features, tagged `@spec:<component>.<name>`. Now supported: the feature is one rule, its scenarios its children. |
| Every scenario has a stable id, `@id:<id>`, "titles can change, identifiers never do" | 1,274 of 1,274 | Probata's id is the slug of the title, so a retitle moves the rule. Now supported: `@id:` replaces the slug. |
| Decisions are cited with a tag, `@decision:<id>` | 176 uses | The pilot used a description line (`Rests on:`). Both work now; the tag is inherited like any tag. |
| `Rule:` | 0 | Never used. The pilot's two levels, a feature and its scenarios, are what real specs use. |
| A `Background` in the feature | 11 | Each would have been `G004` in the first mapping. As the `given` of the feature-rule it is exact. |
| `And`/`But` | 1,278 | Several `Then` steps are the norm: lists of steps were needed, not an edge case. |
| Scenario outlines | 159 (12%) | `examples` is used, as built. |
| Steps out of the order Given, When, Then | 22 scenarios (1.7%) | `Given`, `Then`, `When`, `Then` in one scenario: a rule has one context, one action and one outcome. **Not representable**: `G003`. |
| Doc strings | 4 | `G005`. |
| `[[adequate]]` in a step | 20 | Collides with Probata's `[[reference]]` (`P093`). |
| `<name>` in a step outside an outline | 6 | Collides with Probata's placeholders (`P122`). |
| Tests tied by a suite command in `boundary.toml`, not by marks or tags | every component | No `@unit` tags: `P113` on every scenario. Tying tests to scenarios differently is a different model of verification, and the pilot does not read it. |
| `@judged`, `@evidence`, `@mockup`, `@diagram`, `@boundary` | 19, 8, 6, 1, 52 | Counterparts exist (judged methods, `evidence`, `assets`, `crosses`) but are not mapped. |
| Decisions as Markdown with a `+++` TOML header (`id`, `title`, `status`, `date`, `supersedes`) and four sections | 68 files | The pilot reads `---` front matter and one body. Accepting `+++` is a small addition. |

With `@spec`, `@id` and `@decision`, the pilot reads the whole corpus as 32 components and 1,463 rules.
What it reports besides that is exactly the table: `P113` (no method tags) and `P096` (the decisions
are not read) on everything, and `G003`, `G005`, `P093`, `P122` on the few that do not fit. One more
is a hazard of the pilot's own: the 32 `boundary.toml` files sit beside a `boundary.feature`, so the
rule "`<name>.toml` beside `<name>.feature` is that component's file" reads them as Probata's and
reports `G011` for their `owns`, `inputs` and `suite` keys. A file name is a weak way to say what a
file is.

What this says about the choice. The corpus is evidence that Gherkin carries a spec system of this
size, with the metadata in tags and the rest in TOML: it is the design the plan listed as an
alternative for gap 5, and it is what the team already chose once. It also says the pilot's mapping
of `Feature` was the odd one: the convention that exists, a feature per behaviour with `@spec:`, is
now the better-supported one, and the pilot's own files (the shop, the ledger spec) are the less
usual shape.

## Options

| | What it is | Cost | Gives |
|---|---|---|---|
| **A. Stop here** | Keep both formats; use Gherkin where a team already has features. | None beyond what is built. | A project can adopt Gherkin per component. |
| **B. Generalise** | A `probata convert` for the rest of the specs, `fmt` for features (through a Cucumber formatter), the language server and VS Code on `.feature`, `rename` across formats. | A few weeks of tooling; the fingerprint-order and table-text questions above, decided once. | One format for new work, `.probata` for existing. |
| **C. Replace** | Drop `.probata` and its tools. | B, plus a migration of every project (their fingerprints move once) and giving up the one-line forms (machines, `rests on`, parents with a contract). | One notation, and Cucumber's tools. |
| **D. Run the scenarios** | A `cucumber` extension where the scenario is the test; marks only for what no scenario runs. | A runner and step definitions per language; this is Cucumber's work, not Probata's. | A spec that is also its test, the strongest argument for Gherkin. |

My reading, after the comparison. **A**, with two decisions taken now because they get more expensive
with every project that adopts either format: the order of properties in the fingerprint, and which
convention is the default for a `Feature` (a component, or one rule of the component named by
`@spec:`). The corpus argues for the second, and for ids in tags. Between B and C the pilot argues for
B: what Probata's typing bought is in the model and carries over to features, the editor can be given
back for the parts that have a slot, and what is lost (a closed world, `fmt`) is lost in every tool
that reads Gherkin. C is not supported by what the pilot found: a parent's contract, lists of steps and
one-line properties are all extensions of Gherkin rather than uses of it. The corpus does without
`.probata`, but it ties tests to scenarios with suites, so it does not show that Probata's own
verification model can go. D is the best reason to adopt Gherkin at all, and the one the pilot does not test.
