<!-- spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/assemble-component-declarations -->

# Language contract

Use this contract with the [language rules](../../specs/language/language.feature) and
[discovery rules](../../specs/discovery/discovery.feature). The linked reference sections supply
the full tables and the diagnostic catalogue. A replacement implementation can run
`tools/language_contract_test.sh /absolute/path/to/probata` without repository fixtures.
The test builds temporary projects and a schema provider, then calls `check` and `view`.
The [discovery tests](../../tools/dogfood_test.sh) also cover slugs, duplicate
locations, error recovery and file ordering.

## From files to declarations

A Probata spec is a set of files in three standard formats: Gherkin (`.feature`), TOML (`.toml`)
and Markdown (`adr/*.md`). A replacement uses an existing reader for each format, as the reference
implementation does, and defines only what the files mean. The [reference](../reference.md#1-files-and-components)
lists the files.

Read UTF-8 files; a file that is not UTF-8 or cannot be read is P000. Keep the original file and
the one-based line of every item that has one: the line of a `Scenario`, `Rule` or `Feature`
keyword, of a TOML key or table, and line 1 of an ADR. Count Unicode scalar values. The semantic
model ignores comments, tags that are not Probata's, prose and layout. A Gherkin file that does not
parse is G001, reported at the line the parser stopped at, and its component is not read. A TOML
file that does not parse is G010. Preserve independent diagnostics: a failure in one file leaves the
others readable. Emit `file:line:column: error[Pnnn]: message` or `warning[Wnnn]` in the same
position, with column 1 for every file kind. The [diagnostic catalogue](../reference.md#15-diagnostics)
defines the meanings. `check` exits 1 for errors and 0 for warnings alone.

### Which files are specs

A file is a spec by its name. `<name>.feature` is a feature. `probata.toml` holds the project's runners,
judges and `global` files. Another `<name>.toml` is a component's companion only when `<name>.feature` sits
beside it; one given directly with no such feature is G014, and one found while walking a folder is
not a spec. `adr/<id>.md` is an ADR only in the folder of a feature. Hidden folders, `target`,
`node_modules` and what the ignore files name are not walked. These files hold no `spec:` or
`implements:` marks: they are the specs, not code a spec answers for.

### Reading order

Read `probata.toml` first: with the installed extensions, it says which tags of a feature name what runs its tests. Then the features in
path order. Then each `<name>.toml` and each `adr/<id>.md` in path order. Keep a component's rules
in the order written, and its tables in the order written.

## Components and resolution

Use the [component forms](../reference.md#1-files-and-components) and
[name grammar](../reference.md#3-names-and-references). A `Feature` declares a component: its id is
the slug of the title. A feature tagged `@spec:<component>.<name>` is instead one rule of that
component (a malformed tag is G015). Merge all files of a component, preserving file and
declaration order. Keep source locations with individual paths, links and facts. A word ID matches
`[a-z][a-z0-9]*(-[a-z0-9]+)*`. Machines use `[A-Z][A-Za-z0-9]*`.

The slug of a title: split on runs of characters outside ASCII letters and digits (an accented
Latin letter counts as its unaccented letter), discard empty parts, lowercase and join with a single
hyphen. Keep leading digits and zeroes. An empty result is G002 for a feature and G013 for a rule.
A rule tagged `@id:<id>` uses that id in place of the slug of its title; an id that is not
lowercase letters, digits, dots and hyphens is G016. A title change that changes the slug also
changes the test reference, unless the rule has an `@id:`.

Collect terms, rules, machines, boundaries **and decisions** in one component namespace. Report
P070 on the later duplicate with the first file and line. A term needs a `says` (P014 when blank).
Reject unknown keys in a component's TOML file (G011). Append exemptions to a list. An exemption
takes one project-relative path, directory or glob without a `.` or `..` segment (P010).

Resolve references after all files have contributed. Apply the
[namespace rules](../reference.md#8-namespaces-and-resolution). Bare names are local.
A qualified name chooses the named component. Dependencies authorize qualified references
without importing bare names. Reject self or repeated dependencies (P090), missing
dependencies (P091) and unknown dependency targets (P092). Check what runs each rule, decision links
and explanation links. Warn on unused dependencies and terms (W106, W107).

In the texts of terms and rules, scan non-overlapping `[[…]]` pairs, trim the interior and
resolve declarations, rules or machine events (P093). If the first
segment of a multi-part link names a component, consume that segment before looking up
the rest. An unclosed pair contributes no link. Titles and ADR bodies are opaque
and never searched for links. Preserve references as text for display. Resolution
yields qualified IDs.

## Rules

```toml
# probata.toml
[judge.agent]
instructions = "docs/review.md"
```

```gherkin
Feature: Shop

  @agent
  Scenario: Return to cart
    When payment is cancelled
    Then show the same items in the cart
```

A `Scenario`, `Example` or `Scenario Outline` is a rule. Read the steps `Given`, `When` and `Then`
in that order (G003 otherwise): the `Given` steps are `given`, in order, a data table following the
step it belongs to; one `When` or `Then` step is the text of `when` or `then`, several are a list,
one item per step. A doc string is G005, a table on a `When` or `Then` is G006, and so is a cell that
holds `|` or a line break. An `Examples` table is `examples` (stored as text, one `| a | b |` row per
line with one space around each cell); more than one is G007.

Read the tags of the `Feature`, the `Rule` and the scenario, in that order, each once. `agent`, `person`,
`capture`, `video` and `manual` are the rule's `verify`. The name of an installed extension or of a
`[runner.<name>]` says what runs its tests; it is not a property and no part of the rule's meaning. With one
name to choose from, a rule without such a tag and without `verify` uses it, and with several it is P119, as is a rule
with two such tags. With none the rule is valid and its tests unrun. A test and a judgment can prove one rule together.
Other tags are not Probata's, and one a typo away from a known name is W115. Require non-blank `when` and `then` texts
(P113, P114). P112 means unknown property, P113 missing, P114 incorrect value and P119 an invalid runner or judge.

Lines of a description written `Key: value` are list properties, one item per line: `Rests on`,
`Applies to`, `Criteria`, `Crosses`, `Assets` and `Evidence`. A `Rule` may also give `When:` and `Then:` lines:
its own contract. Keys are English whatever the language of the file. Any other line is prose; a
key with no value is G009 and a key a typo away from a real one is W116. `@decision:<id>` tags are
items of `Rests on`.

A `[runner.<name>]` table of `probata.toml` holds the settings of the installed extension of that name, or
declares an executable of the project with a relative `path`. A `[judge.<kind>]` table gives a judgment its
`instructions` (a file) or, for `capture` and `video`, who judges it (`by`, `agent` or `person`). `[method.<name>]`, which earlier versions read, is an
error that names `probata migrate`. Extract `inputs` as a list of
relative project paths or globs and `timeout` as positive integer seconds, minutes or hours with
suffix `s`, `min` or `h`, in a text. Pass remaining settings to the runner as JSON. Checking these
declarations requires no test execution.

A `Rule` groups the scenarios under it as child rules. A child's id is its parent's id, `/`, and the
slug of its own title (or its `@id:`), and it records its parent. A feature tagged `@spec` is a rule
whose scenarios are its children and whose `Rule`s are parents one level below it. Two rules with one
id are P070, across files; children with one title under different parents have different ids. A
parent's `Background` is its `given` (a `Background` elsewhere is G004, and one with `When` or
`Then` steps is G008). A parent with no contract of its own only groups its children; a composition
review covers it and its direct children. Code is tied to a rule only by an
`implements: <component>[/<rule>]` comment in the file. The comment binds the whole file, except in a
Markdown file under a heading, where it binds that section only (headings are the one structure read; no
programming language is).

Property values are texts, whole numbers, booleans and lists of them. Keep names distinct from
text through checking. Encode both as JSON strings only when projecting values.

## Decisions and machines

A rule may rest on distinct proposed or accepted decisions. Report missing or repeated
support (P096) and warn on superseded support (W110). Keep reverse rule links for decision views.

### Append-only architecture decision records

A new ADR records an accepted decision. A replacement declares its predecessor.
The record being replaced never needs a source edit.

`adr/use-browser.md`:

```markdown
---
title: Check the checkout flow in the browser
---
The browser exercises our original checkout.
```

`adr/use-device.md`:

```markdown
---
title: Run the checkout flow on a device
supersedes: use-browser
---
# Context

The payment handoff crosses an app boundary.

## Consequences

- Exercise the return from the payment app.
- Keep the browser suite for the web storefront.
```

And a scenario that rests on the newer decision:

```gherkin
Feature: Shop

  @flow
  Scenario: Resume payment
    Rests on: use-device
    When the payment app returns control
    Then show the order confirmation
```

An ADR is the file `adr/<id>.md`; the kebab-case id is its name and shares the component decision
namespace (P011 when it is not kebab-case). It belongs to the one feature in the folder above `adr/`,
or names its `component` in its header (G012 otherwise). The header is front matter between `---`
lines with `title`, optional `supersedes` and `component`, or TOML between `+++` lines with the
same keys (`id`, `status`, `date` and `superseded_by` are ignored). Any other key is G012.
Require a nonblank single-line title and a nonblank body (P094). The body is the Markdown after
the header, whitespace and newlines preserved. Neither title nor body participates in explanation
reference lookup. Treat both as opaque text. An explicit status is invalid. The current status
comes from the links.

Normalize a `supersedes` value from `id` or `component/id` to a qualified
decision reference. Resolve all edges after loading the project. Reject missing
predecessors, self-links, cycles and competing successors (P095).
Only the component declaring the new cross-component edge needs the dependency.
Mark each predecessor superseded, set its immediate `superseded_by` link, and leave
the last ADR accepted. Keep intermediates so clients can traverse the chain.
Standalone ADRs need no supporting rule.

Rules rest on ADRs with `Rests on:` lines or `@decision:` tags naming decision ids or
qualified references. Normalize before checking uniqueness, resolve across all loaded files, and
apply P091, P096 and W110. Preserve the title of a rule
in its rule view. Expose the qualified links and their reverse links in graph.
Graph and view show each ADR with `id`, `status`, `title`, `body`, `supersedes`
(qualified predecessor or null), `superseded_by` and `rested_on_by`.

A rule with one `Applies to:` line is a convention of the ADR it names, normalized and resolved as
`Rests on` is, with the same P091, P096 and W110; a second line is P096. Graph and view show it as
the rule's `applies_to`. Its subjects are the rules that rest on that ADR, computed from the specs
alone; with none, W117 names the ADR.

Use `probata check --against HEAD` or another Git revision to enforce history.
For each baseline ADR compare the same qualified identifier, title,
body and normalized predecessor. Report P125 if an ADR disappears or any of
those values changes. Ignore location, surrounding layout, comments and derived
successor or status changes. Plain `check` lints the current workspace alone.

### Machines

Apply the [machine tables](../reference.md#6-machines). A `[machine.<Name>]` table of a component's
TOML file holds `verify`, `states` and `transitions`. Store state ID, initial `*` and
final `!` flags independently. Require declared states and at least one initial state.
Allow several starts and a combined initial/final state. Expand each transition's
`from` sources in order, preserving event, destination, optional guard
label and location (the line of its `event`). Reject unknown endpoints, transitions out of final states and a second
edge with the same event, source and guard even if the destination changes (P066–P068).
Compute reachability from the union of starts by following edges until stable, ignoring
guards. Warn W104 on unreachable states and W105 on nonfinal states without outgoing edges.

## Fingerprints do not see layout

A rule's meaning is the model without source locations: moving a scenario, retitling a rule that has
an `@id:`, reformatting a file, changing the alignment of a table or editing a comment keeps it. A
table's cells are kept as text with one space around each, so only a change of cell changes the
fingerprint. ADR metadata is structural: the id is the file's name, the title is text, `supersedes`
is an optional resolved decision reference and status is derived. The body is opaque Markdown.
Domain-specific content never requires a schema.
