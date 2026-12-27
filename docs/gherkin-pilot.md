<!-- spec: language/a-feature-file-is-a-component-and-its-scenarios-are-rules -->
# Moving Probata's specs to Gherkin

Probata used to have a language of its own, `.probata`. Specs are now Gherkin: `.feature` files, with
`probata.toml`, `<name>.toml` and `adr/<id>.md` for what Gherkin has no place for. The language, its
parser, its formatter, its editor grammar and `probata fmt` are gone; the model, the ledger, the
fingerprints and every command that reads them are the ones they were. This page records how the
change was measured, what each open question was settled as, and what it cost. The reference is
[reference.md](reference.md); the decision is the ADR
[`specs/language/adr/specs-are-gherkin.md`](../specs/language/adr/specs-are-gherkin.md).

## How it was measured

Before the old reader was removed, the project's own specs (16 components, 180 rules, a state
machine, boundaries and decisions) were converted by a program and read back through the new readers.
The two models were compared after normalising the order of rules (Gherkin puts a feature's own
scenarios before its rules): every component, rule, property, decision, boundary and machine was
identical. `examples/shop` and the ledger component had been converted earlier and checked further: the same model, the same
`view` without positions, the same fingerprint for every rule, decision and event, and a ledger
with passes recorded for the old files stayed valid after the swap with nothing run again. The
originals are in the history of `main`.

There is no converter in the tool. A project still on `.probata` converts with the last release that
reads it, or by hand following the mapping below.

## The mapping

| Gherkin | Probata |
|---|---|
| `Feature: Checkout` | component `checkout` (slug of the title) |
| `@spec:<component>.<name>` on a `Feature` | the feature is the rule `<name>` of the component instead; several features may name one component |
| `Rule:` | a parent rule; in an `@spec` feature, one level below the feature |
| `Scenario:`, `Example:`, `Scenario Outline:` | a rule; its id is the slug of the title, or `@id:<id>` |
| `Background:` (in a `Rule` or an `@spec` feature) | the `given` of the parent |
| `Given`, `When`, `Then`, `And`, `But` | `given`, `when`, `then`; several `When` or `Then` steps are a list |
| `Examples:` | `examples` |
| `@agent`, `@person`, `@capture`, `@video`, `@manual` | `verify` |
| a tag that names an installed extension or a runner (`@bazel`) | what runs the tests of the rule |
| `@decision:<id>`, or `Rests on:` | `rests on` |
| `Criteria:`, `Crosses:`, `Assets:`, `Evidence:` lines of a description | the property of that name |
| `When:` and `Then:` lines in a `Rule`'s or an `@spec` feature's description | the parent rule's own contract |
| `# language: es` | `Característica`, `Regla`, `Escenario`, `Dado`, `Cuando`, `Entonces` |
| `probata.toml` | `global`, runners (`[runner.<name>]`) and judges (`[judge.<kind>]`) |
| `<name>.toml` beside `<name>.feature` | `depends`, `exempt`, terms, boundaries, state machines |
| `adr/<id>.md` with `---` or `+++` front matter | a decision |

## What was open, and how it was settled

1. **What a `Feature` is.** Both readings exist and a tag chooses: without `@spec` a feature is a
   component and its scenarios its rules (the shop, small components); with `@spec:<component>.<name>`
   it is one rule of a component (the usual shape of a project with many features per component: a
   real Gherkin spec corpus of 191 features in 32 components is all `@spec`). Three levels cover every
   rule the project has: feature, `Rule`, scenario. Probata's own specs use a folder per component, an anchor
   feature for the rules of one or two levels, and an `@spec` feature for each rule of three.
2. **Parents with a contract of their own.** A `Rule`'s or an `@spec` feature's description carries
   `When:` and `Then:`; its tags are its `verify`.
3. **Several `When` or `Then` steps.** A list, in order; one step is the text.
4. **Property order and the fingerprint.** The order of a rule's properties is fixed by the format
   (given, when, then, verify, examples, then the description keys as written) and is part of what it
   means. With one format there is nothing to convert between.
5. **Decisions as TOML-headed Markdown.** Both `---` and `+++` headers are read, so a corpus that
   writes decisions with a TOML header (`id`, `title`, `status`, `date`, `supersedes`) reads unchanged;
   `id`, `status`, `date` and `superseded_by` are not read: the id is the file's name and the status
   follows from what supersedes what.
6. **A scenario that acts twice** (`Given`, `Then`, `When`, `Then`): not representable, by design.
   A rule is one context, one action and one outcome; two actions are two rules (`G003`). A real corpus
   has 22 such scenarios in 1,274.
7. **Doc strings** are not steps (`G005`); a step is a text, with a data table for `Given`.
8. **Formatting.** None. A Cucumber tool formats Gherkin; Probata does not touch a `.feature`.

## What the closed grammar gave, and where each check went

Of the 49 `P` codes, 16 were about the text of a `.probata` file (strings, braces, properties); the
other 33, the warnings and the coverage codes are about the model, and a feature builds the same
model: they are kept unchanged. What the notation gave on top and is lost or reduced:

- **A closed world.** A misspelt property was an error; a misspelt key is prose and a misspelt tag
  another tag. `W115` and `W116` catch a tag or a key a typo from a real one. A wrong word that is
  not close to anything stays silent.
- **Grammar-aware completion.** The language server reads the lines above the cursor instead: it
  completes tags, decision ids, the keys of a description, ADRs after `Rests on:`, crossings after
  `Crosses:` and the names inside double brackets, and gives hover and definition on tags and
  `Rests on:` values. No completion inside steps, and only for the English keys and keywords.
- **A canonical layout.** No formatter.
- **A text that is only text.** `[[term]]` in a step is a reference; there is no escape for a literal.
- **Cross-file rename.** `rename --title` edits the title line; `@id:` keeps the reference; every
  `[[reference]]` in a feature, TOML or Markdown file and every mark in code is rewritten.

## Known limits

- The `gherkin` crate truncates a data-table row longer than its header without a diagnostic, reports a
  parse error a line after the offending one, and does not keep comments.
- The crate adds about 46 packages to `Cargo.lock`, and a build script.
- `[boundary.x]` diagnostics point at the property's line; a boundary's consumers that are not
  components are written `{ outside = "..." }`.
- A `<name>.toml` beside a `<name>.feature` is read as that component's file, whatever else it is
  called: a folder that already keeps unrelated TOML files next to features of the same name needs
  them renamed.
- Tying tests to scenarios stays by marks in the tests (`spec:`); running the
  scenarios themselves (a Cucumber runner) is not part of this change.
