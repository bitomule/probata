# Language contract

Use this contract with the [language rules](../../specs/language.probata),
[additional rules](../../specs/language-detail.probata) and
[formatting rules](../../specs/formatting.probata). The linked reference sections supply
the full production tables and diagnostic catalogue. A replacement implementation can run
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
componentItem  = ("owns" "not"? path | "exempt" path | "scope" path
                 | "depends" "on" id) ";"?
declaration    = rule | runner | statement
rule           = "rule" string "{" scope* property* rule* "}"
runner         = "runner" id string properties? ";"?
properties     = "{" (word+ ":" value ";"?)* "}"
property       = word+ ":" value ";"?
value          = string | signedInteger | boolean | name | list
list           = "[" (value ("," value)*)? "]"
statement      = head (";" | "{" statement* "}")
head           = (word | string | punctuationExceptBracesAndSemicolon)+
path           = word | string
```

Ignore standalone semicolons and semicolons after blocks. A component block begins another
entry on an unquoted `owns`, `exempt`, `scope` or `depends`. Use a quoted path for a literal keyword.
Read a property name as all words through the colon, joined with one space. Consume one
scalar or one balanced list as its value. No trailing comma. A missing colon reports P110
and skips the remainder of the offending line while preserving the closing brace. Skip a
nested block that is neither a rule nor a `scope` as a unit and report P110. Braces and semicolons end a malformed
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
order. Keep source locations with individual paths, links and facts. A word ID
matches `[a-z][a-z0-9]*(-[a-z0-9]+)*`. Kinds and machines use `[A-Z][A-Za-z0-9]*`.
Titled rules have their own ID algorithm. Split on runs of characters outside ASCII
letters and digits, discard empty parts, lowercase and join with a single hyphen. Keep
leading digits and zeroes. An empty result is P110. A title change that changes the slug
also changes the test reference.

Collect terms, rules, machines **and decisions** in one component namespace. Report
P070 on the later duplicate with the first file and line. A term
needs a quoted `says`. Reject unknown declarations.
Append ownership inclusions, exclusions and exemptions to separate lists. Ownership,
exemptions and scopes take one project-relative path, directory or glob without a `.`
or `..` segment. Deduplicate scopes.

Resolve references after all files have contributed. Apply the
[namespace rules](../reference.md#8-namespaces-and-resolution). Bare names are local.
A qualified name chooses the named component. Dependencies authorize qualified references
without importing bare names. Reject self or repeated dependencies (P090), missing
dependencies (P091) and unknown dependency targets (P092). Check method bindings, decision links and explanation links.
Warn on unused dependencies and terms (W106, W107).

In the texts of terms and rules, scan non-overlapping `[[…]]` pairs, trim the interior and
resolve declarations, rules or machine events (P093). If the first
segment of a multi-part link names a component, consume that segment before looking up
the rest. An unclosed pair contributes no link. Titles and ADR bodies are opaque
and never searched for links. Preserve references as text for display. Resolution
yields qualified IDs.

## Rules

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

Register each method once across the entire project. A method may bind itself to an
installed package with `method unit uses bazel/test;`. Accept
`when`, `then` and `verify` exactly once, plus optional `rests on` (see below) and
optional `scope` entries before the properties. Require nonblank text for the first two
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

A rule may contain child rules, written as nested `rule "Title" { … }` blocks after its
own properties. A child's id is its parent's id, `/`, and the slug of its own title, and it
records its parent. Two rules with one id are P070, across files; children with one title
under different parents have different ids. A parent with no properties only groups its children; a composition review covers it and its direct children.
A `scope "path"` entry names a tracked file, folder or glob the rule depends on without
owning it. It must come before the properties and child rules. A child inherits the
scopes of its parents and of its component. A scope that matches no tracked file is an
operational error when the rule is evaluated.

An unquoted name matches `[A-Za-z][A-Za-z0-9_-]*` after recognizing booleans and signed
64-bit integers. Keep names distinct from quoted text through checking. Encode both as
JSON strings only when projecting values. Preserve booleans, integers and nested lists as
JSON values.

## Decisions and machines

A rule may rest on distinct proposed or accepted decisions. Report missing or repeated
support (P096) and warn on superseded support (W110). Keep reverse rule links for decision views.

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
decision reference. Resolve all edges after loading the project. Reject missing
predecessors, self-links, cycles and competing successors (P095).
Only the component declaring the new cross-component edge needs the dependency.
Mark each predecessor superseded, set its immediate `superseded_by` link, and leave
the last ADR accepted. Keep intermediates so clients can traverse the chain.
Standalone ADRs need no supporting rule.

Rules may use `rests on` with a nonempty list of quoted decision references.
Normalize before checking uniqueness, resolve across all loaded files, and apply
P091, P096 and W110. Preserve the title of a rule
in its rule view. Expose the qualified links and their reverse links in graph.
Graph and view show each ADR with `id`, `status`, `title`, `body`, `supersedes`
(qualified predecessor or null), `superseded_by` and `rested_on_by`.

Use `probata check --against HEAD` or another Git revision to enforce history.
For each baseline ADR compare the same qualified identifier, record kind, title,
body and normalized predecessor. Report P125 if an ADR disappears or any of
those values changes. Ignore location, surrounding formatting, comments and derived
successor or status changes. Plain `check` lints the current workspace alone.

### Machines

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
