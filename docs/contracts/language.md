# Language contract

Use this contract with the [language rules](../../specs/language.probata),
[additional rules](../../specs/language-detail.probata) and
[formatting rules](../../specs/formatting.probata). The linked reference sections supply
the full production tables and diagnostic catalogue. The distinctions below apply where
the reference predates method rules. A replacement implementation can run
`tools/language_contract_test.sh /absolute/path/to/probata` without repository fixtures.
The test builds temporary projects and a schema provider, then calls `check`, `view` and
`fmt`. The [discovery tests](../../tools/dogfood_test.sh) also cover slugs, duplicate
locations, error recovery and file ordering.

## From text to declarations

Read UTF-8 files in path order. Keep the original file, one-based line and column of every
token. Count Unicode scalar values, including tabs as one, and start a new line on LF.
Associate a comment with its position and whether a token preceded it on the line. The
semantic model ignores comments. Formatting needs them and the presence of blank lines.

Apply the [lexical rules](../reference.md#2-lexical-rules) from left to right. Outside
strings, skip whitespace and consume `#` through the end of the line as trimmed comment
text. Recognize `->` even inside an otherwise continuous word. Separate `; { } [ ] , : | =`
from words. Keep a colon inside a word only when the prefix consists entirely of ASCII
digits and another digit follows immediately. Thus `at:09:58` yields three tokens.
A double-quoted string decodes only `\"` and `\\`. A backslash followed by any other
character survives. An unclosed quote reports P001 at the opening quote. Resume at the
next line.

The following grammar uses braces in quotes as literal tokens, parentheses for grouping,
`*` for repetition, `+` for one or more occurrences and `?` for optional parts.
Choose the special forms by their prefixes before parsing ordinary facts and blocks.

```text
file           = component declaration*
component      = "component" id (";" | "{" componentItem* "}")
componentItem  = ("owns" "not"? path | "exempt" path "because" string
                 | "depends" "on" id) ";"?
declaration    = titledRule | executable | statement
titledRule     = "rule" string (":" word)? properties
executable     = ("extension" | "runner") id string properties? ";"?
properties     = "{" (word+ ":" value ";"?)* "}"
value          = string | signedInteger | boolean | name | list
list           = "[" (value ("," value)*)? "]"
statement      = head (";" | "{" statement* "}")
head           = (word | string | punctuationExceptBracesAndSemicolon)+
path           = word | string
```

Ignore standalone semicolons and semicolons after blocks. A component block begins another
entry on an unquoted `owns`, `exempt` or `depends`. Use a quoted path for a literal keyword.
Read a property name as all words through the colon, joined with one space. Consume one
scalar or one balanced list as its value. No trailing comma. A missing colon reports P110
and skips the remainder of the offending line while preserving the closing brace. Skip a
nested `example "…"` block as a unit and report P110. Braces and semicolons end a malformed
list so the enclosing block can still be checked.

Report unmatched closing braces at the brace (P002), missing fact terminators at the
closing brace or the start of the unfinished fact at EOF (P003), and unclosed blocks at
their opening brace (P004). Preserve independent diagnostics. Emit
`file:line:column: error[Pnnn]: message` or `warning[Wnnn]` in the same position.
The [diagnostic catalogue](../reference.md#15-diagnostics) defines the remaining meanings.
`check` exits 1 for errors and 0 for warnings alone.

## Components and resolution

Use the [component forms](../reference.md#4-top-level-declarations) and
[name grammar](../reference.md#3-names-and-references). Exactly one component leads each
file, including files used only to declare methods. Missing or misplaced headers are P020
and later headers P021. Merge all files of a component, preserving file and declaration
order. Keep source locations with individual paths, links, facts and examples. A word ID
matches `[a-z][a-z0-9]*(-[a-z0-9]+)*`. Kinds and machines use `[A-Z][A-Za-z0-9]*`.
Titled rules have their own ID algorithm. Split on runs of characters outside ASCII
letters and digits, discard empty parts, lowercase and join with a single hyphen. Keep
leading digits and zeroes. An empty result is P110. A title change that changes the slug
also changes the test reference.

Collect terms, kinds, rules, machines **and decisions** in one component namespace. Report
P070 on the later duplicate with the first file and line. Keep each kind's values in
source order, reject duplicates (P015) and reserve `true`, `false` and `none`. A term
needs a quoted `says`. Reject unknown declarations and the obsolete `shape` form.
Append ownership inclusions, exclusions and exemptions to separate lists. An exemption
requires a quoted reason. Ownership, exemptions and classic rule watches take one
project-relative path, directory or glob without a `.` or `..` segment. Deduplicate watches.

Resolve references after all files have contributed. Apply the
[namespace rules](../reference.md#8-namespaces-and-resolution). Bare names are local.
A qualified name chooses the named component. Dependencies authorize qualified references
without importing bare names. Reject self or repeated dependencies (P090), missing
dependencies (P091) and unknown dependency targets (P092). Check uses, references inside
example types, decision links, table kinds, judgement dimensions and explanation links.
Warn on unused dependencies, terms and kinds or unselected decision values (W106–W108).

In classic explanatory texts, scan non-overlapping `[[…]]` pairs, trim the interior and
resolve declarations, rule cases and examples, or machine events (P093). If the first
segment of a multi-part link names a component, consume that segment before looking up
the rest. An unclosed pair contributes no link. Explanations include term and classic
extension descriptions, decision text, triggers, actions, statements, reasons, prose
bindings, example actions and judgement criteria. Leave literal values and exact outcomes
untouched. Preserve references as text for display. Resolution yields qualified IDs.

## The three rule forms

### Titled method rules

```probata
component shop;
method unit;
method flow;

rule "Return to cart" {
  when: "Payment is cancelled"
  then: "Show the same items in the cart"
  verify: [unit, flow]
}
```

Register each method once across the entire project. With no type after the title, accept
`when`, `then` and `verify` exactly once, plus optional `rests on` (see below). Require nonblank text for the first two
and a nonempty list of distinct, declared, unquoted names for the last. Preserve list
order. Every listed method is required. P112 means unknown property, P113 missing,
P114 incorrect value type, P116 duplicate and P119 invalid method or runner declaration
or use. A project can describe verification before it has executables.

A `runner method "path"` declaration may supply a property block. Require a declared
automated method, one runner at most per method and a relative executable path.
`manual` is reserved for reminders when declared. Extract `inputs` as a list of relative
project paths or globs and `timeout` as positive integer seconds, minutes or hours with
suffix `s`, `min` or `h`, in a string. Pass remaining settings to the runner as JSON.
Checking these declarations requires no test execution.

### Titled rules with a type

Use [typed rules](../reference.md#5a-typed-rules) and the
[extension protocol](../extension-protocol.md). Register built-ins first. Load schemas
from project-wide `extension id "path"` declarations. Reject duplicate providers, unsafe
paths and collisions with existing types (P117), unusable descriptions or unsupported
property types (P118), and unknown rule types (P111). Check required and allowed
properties against the selected schema. An unquoted name matches
`[A-Za-z][A-Za-z0-9_-]*` after recognizing booleans and signed 64-bit integers.
Keep names distinct from quoted text through checking. Encode both as JSON strings only
when projecting values. Preserve booleans, integers and nested lists as JSON values.

The schema types are `Text`, `Bool`, `Int`, recursive `[T]`, and `enum{a, b}` with at
least one name. Check all elements, including nested lists. A quoted enum member is the
wrong type (P114). An unlisted name is P115. Empty lists are valid for list types.
The built-in `judge` requires `looks at: Text`, `evidence: [Text]` and `criteria: [Text]`.
Project it as an agent judgement. The built-in `person` requires `looks at: Text` and
allows `across` and `criteria` as text lists. Keep these descriptive variants as properties.
They do not define a classic kind matrix.

### Classic rules

Apply the [complete fact and cardinality table](../reference.md#5-rules). Preserve all
actions, conditions, cases and examples in source order. A rule needs at least one
`does` or a `says`. Having both warns W101. Each rule or case can have one trigger from
`when`, `while`, `if`. A case requires one. Cases and examples share IDs within their rule.
A named condition has no outcome. Reject `law` (P038).

With `decides Kind` require at least one case, one outcome per case and at least one
exact quoted output among the cases and fallback (P039 for an empty or textless table).
Check verbs against the kind. Preserve the exact string, including punctuation. The
first matching case wins. Only one `otherwise` is allowed and no case may follow it.
Warn W102 if absent. Without `decides`, outcomes and fallback are P080.

An [example](../reference.md#examples) accepts zero or more `given`, at most one quoted
`on` and at least one `expect`. Store prose separately from typed bindings. For a binding,
keep the name, resolved type and canonically rendered value. Use
[types and literals](../reference.md#7-types-and-literals) for examples and classic facts.
Resolve built-ins before kinds. Recurse through `[T]` and `T?`, allowing `none` for the
latter. An explicit type permits empty lists. Infer quoted text, booleans, signed 64-bit
integers before decimals, two-digit `HH:MM` clocks, unit-bearing values and homogeneous
nonempty lists. Reject ambiguous inference (P042), unknown types (P085) and mismatches
(P086). Clock hours range from 00 to 23 and minutes from 00 to 59. Decimal values exclude
exponential notation. Sizes, durations and percentages require an unsigned number, with
digits on both sides of any decimal point, glued to a case-sensitive unit. Size uses
`B KB MB GB TB KiB MiB GiB TiB`, duration uses `ms s min h d`, and percent uses `%`.

A [classic extension](../reference.md#extension) declares facts with typed fields,
optional defaults, evidence templates and optional Bazel or mav runner facts. Check
settings in declaration order against the [runner table](../reference.md#runners).
Require a `runs` glob when a runner is present. Reject repeated facts, reserved fact
names and template holes absent from all fields. Resolve `uses` in the component.
A rule fact needs exactly one provider among those used. Parse comma-separated
`field: value` pairs outside nested lists. Reject missing, repeated and unknown fields.
An optional type or a default permits omission. Type-check defaults and supplied values.

## Decisions, judgements and machines

Preserve the current [decision syntax](../reference.md#decision). Each classic decision
has a status, one quoted statement, one quoted reason and ordered `considered` texts.
Only a superseded decision must have a `superseded by` link. Reject self-links, missing
targets and targets that are rejected or superseded (P095). Expand local references to
`component/id`. A classic rule may have distinct `rests on` links to proposed or accepted
decisions. Report missing or repeated support (P096) and inactive support (P097).
Keep reverse rule links for decision views. Warn W109 on uncited standing decisions.

### Append-only architecture decision records

A new ADR records an accepted decision. A replacement declares its predecessor.
The record being replaced never needs a source edit.

```probata
component shop;
method flow;

adr use-browser {
  title: "Check the checkout flow in the browser"
  body: "The browser exercises our original checkout."
}

adr use-device {
  title: "Run the checkout flow on a device"
  supersedes: "use-browser"
  body: """
# Context

The payment handoff crosses an app boundary.

## Consequences

- Exercise the return from the payment app.
- Keep the browser suite for the web storefront.
"""
}

rule "Resume payment" {
  when: "The payment app returns control"
  then: "Show the order confirmation"
  verify: [flow]
  rests on: ["use-device"]
}
```

Add `adr id properties` to the declaration grammar. The kebab-case ID shares the
component decision namespace. Accept only `title`, `body` and optional `supersedes`.
Require a nonblank single-line quoted title and a nonblank body (P094). The body
accepts an ordinary quoted string or a literal delimited by three double quotes.
In the literal, consume every character up to the next sequence of three double
quotes, preserving whitespace, newlines, backslashes, hash marks, braces and embedded
double quotes. An unclosed literal reports P001 at its start. The formatter changes
only the surrounding layout. Neither title nor body participates in explanation
reference lookup. Treat both as opaque text. Duplicate properties report P116.
An explicit status is invalid. The current status comes from the links.

Normalize a quoted `supersedes` value from `id` or `component/id` to a qualified
decision reference. Resolve all edges after loading the project. Reject missing,
rejected or already explicitly superseded predecessors, self-links, cycles and
competing successors (P095). A new ADR may replace a standing classic decision.
Only the component declaring the new cross-component edge needs the dependency.
Mark each predecessor superseded, set its immediate `superseded_by` link, and leave
the last ADR accepted. Keep intermediates so clients can traverse the chain.
Standalone ADRs need no supporting rule. Existing classic decisions retain their
status declarations and W109 check.

Method rules may use `rests on` with a nonempty list of quoted decision references.
Normalize before checking uniqueness, resolve across all loaded files, and apply
P091, P096 and P097 as for classic rules. Preserve the title of a titled rule
in its rule view. Expose the qualified links and their reverse links in graph.
Both graph and view keep the classic decision shape. For ADRs add `id`, `adr: true`,
`title`, `body` and `supersedes` (qualified predecessor or null). Mirror title and
body into `says` and `because` for readers of classic decisions.

Use `probata check --against HEAD` or another Git revision to enforce history.
For each baseline ADR compare the same qualified identifier, record kind, title,
body and normalized predecessor. Report P125 if an ADR disappears or any of
those values changes. Ignore location, surrounding formatting, comments and derived
successor or status changes. Plain `check` lints the current workspace alone.

### Inspections and machines

For [classic judgements](../reference.md#judgement), collect all criteria, evidence paths
and dimensions. Require a criterion for every judge and evidence for capture, video and
agent. A person may inspect without files. Warn W103 for inspection facts without a judge.
Expand each `across Kind` to every kind value in order or use the explicit subset.
Reject unknown kinds, invalid values and repeated dimensions. If evidence exists, require
each dimension's local `{Kind}` placeholder in at least one pattern. The capture count
for a matrix is the product of dimension lengths. Checking the spec does not read captures.

Apply the [machine grammar](../reference.md#6-machines). Store state ID, initial `*` and
final `!` flags independently. Require declared states and at least one initial state.
Allow several starts and a combined initial/final state. Expand each transition's
`|`-separated sources in order, preserving event, destination, optional bracketed guard
label and location. Reject unknown endpoints, transitions out of final states and a second
edge with the same event, source and guard even if the destination changes (P066–P068).
Compute reachability from the union of starts by following edges until stable, ignoring
guards. Warn W104 on unreachable states and W105 on nonfinal states without outgoing edges.

## Canonical output

Apply the [formatter layout](../reference.md#9-formatter) to syntax, even before names
resolve. Leave a file with parser errors untouched. Print each fact with its semicolon,
each property and component entry without one, and each closing brace on its own line.
Omit empty settings blocks on executable declarations. Use two spaces per level.
Separate tokens with one space except before `;`, `,`, `:`, `]` and after `[`. Re-escape
backslashes and double quotes. Surround top-level blocks with a single blank line between
neighbors. Collapse authored vertical gaps to one blank line. Keep leading, inner and
end-of-file comments per the reference. Print an empty comment as `#`.

A trailing comment belongs to the **last completed item** on the line, skipping optional
semicolons. For example, `when: "Tap"; then: "Pay"; #now` prints the comment two spaces
after `then: "Pay"`. A comment after a closing brace stays on that brace. End each emitted
line with LF. A second formatting pass produces identical bytes. Compare semantic views
before and after without source locations, since formatting changes line numbers.

ADR metadata is structural. The ID is a kebab-case identifier, title is text,
supersedes is an optional resolved decision reference and status is derived.
The body is opaque Markdown. Domain-specific content never requires a schema.
