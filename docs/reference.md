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
   - 5a. [Typed rules](#5a-typed-rules)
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

- A spec file has the extension `.probata`.
- Its first statement is `component <id>;`, or the block form `component <id> { … }` (§4), which
  also holds the component's ownership. Everything in the file belongs to that component.
  Another `component` statement later in the file is an error (`P021`); a file whose first
  statement is something else is an error (`P020`), and so is a file with no statements at all.
- Several files may declare the same component. They are merged into one component, in the order
  the files are read (paths sorted). All of them share one namespace (§8).
- When the tool is given a folder, it reads every `.probata` file under it, recursively, skipping
  folders whose name starts with `.`, and folders named `target` or `node_modules`.

When no spec paths are given, CLI commands use the project's `specs/` directory
if it exists. Otherwise they search the project root. Explicit paths take precedence.
The test index still covers the full Git project under the chosen root.

### Project verification methods (pilot)

```probata
component formatting {
  owns "src/fmt.rs"
}

method unit;
method cli;

rule "Formatting is stable" {
  when: "A developer formats a valid spec twice"
  then: "The second run leaves the file byte for byte as it was after the first run."
  verify: [unit, cli]
}
```

A method can be declared once anywhere in the loaded specs. No executable is needed.
A titled rule without a type requires non-empty `when` and `then` texts and a non-empty
`verify` list. All listed methods are required. The title supplies the same slug as in §5a.

A test comment such as `// spec: formatting/formatting-is-stable [unit]` supplies
one link. The bracketed method must match exactly. A bare reference supplies no method.
Only Git-tracked files count. Use `git add -N` to include a new test without staging its contents.

`probata validate` reports each rule and method pair once, with each matching location.
In JSON, `method` names the method, `kind: untested` means the link is missing and
`kind: unrun` means it exists but execution evidence is missing. Both are pending
(exit 1). With a configured runner, `test` names a pending execution and
`adequate` names the joint review after all automated methods pass. The reserved
method `manual` must be declared and gives a nonblocking reminder. A project can
bind a runner with `runner cli "path/to/executable" { command: ["make", "test"] }`.
See the [method protocol](method-protocol.md) and [runtime contract](contracts/runtime.md)
for execution, staleness and review. For method rules, those sections extend the
classic and typed command descriptions below.

### Where a rule is seen

A behaviour is proved only where it can be seen. Places are ordered: `test` (a test of the
code), `snapshot` (the screen drawn inside a test, as an image or as text) and `app` (the running
app). A method sees one place, and every place below it:

```probata
component cart {
  owns "App/Cart/"
  seen in snapshot
  screens [cart, checkout]
}

method unit uses bazel/test;
method shots uses bazel/test sees snapshot;
method flow sees app;

rule "The total includes shipping" {
  when: "A basket holds items that ship"
  then: "The cart screen shows the total with shipping"
  verify: [unit, shots]
}

rule "Paying opens the receipt" {
  when: "A buyer pays"
  then: "The receipt screen opens on top of the cart"
  verify: [flow]
  seen in: app
}
```

- `method <name> [uses <package>/<capability>] [sees <place>];`: a method without `sees` sees
  `test`. `manual` takes no place: a reminder proves nothing.
- `seen in: <place>` in a method rule says where it is seen; `seen in <place>` in a component
  gives the place of every rule that says none. Otherwise a rule is seen in `test`.
- `screens [id, …]` in a component lists the screens it draws, each a kebab-case id. A component
  with screens needs a place for every method rule, its own or the component's (`P130`).
- A place that is not `test`, `snapshot` or `app`, a component place given twice, a screen id that
  is not kebab-case or is listed twice, or `seen in` on a rule that only groups others is `P131`.
- A rule whose methods (`manual` aside) all see below its place is `P132`, before anything runs:
  its tests could pass while what it describes is wrong where it is seen.
- The place is not part of the rule's meaning: it enters no fingerprint (§14), so adding or
  changing a place reopens nothing. `check` decides it again on every reading.
- `validate --json`, `graph` and `view` carry `places`: the place each method sees, the place
  and screens of each component that declares them, and each method rule's place with where it
  comes from (`rule`, `component` or `default`), judged rules included.

A judged rule takes its component's place. A judgement by `capture` or `video` counts at any
place; one by an agent (`judge`) or a `person` reads the test, so such a rule in a component seen
in `snapshot` or `app` is `P132`: judge it by capture or video, or move it to a component seen in
`test`.

### Decision records and CI

See [architecture decision records](contracts/language.md#append-only-architecture-decision-records).
The optional `probata check --against REV` reports P125 when an existing ADR
is removed or edited. Use a new record with `supersedes` to revise a decision.
See [CI exchange](method-protocol.md) for `verify --report NEW_FILE` and
`verify --import TRUSTED_FILE`. The latter imports method results without test
execution. For runner discovery see [Bazel](../extensions/bazel/README.md).

## 2. Lexical rules

### Whitespace and statements

Whitespace and line breaks carry no meaning. A file is a sequence of statements of two forms:

- a **fact**: `head… ;`
- a **block**: `head… { statements }`

Every fact ends with `;`, including the last one in a block. A `;` right after a closing `}` is
accepted and dropped (`kind V { a; b; };` is valid; `fmt` removes the `;`). A `;` on its own is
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

### Exact text and explanation

Quoted text has one of two roles, decided by where it appears:

- **Explanation**: the text of `says`, `because`, `when`, `while`, `if`, `does` and `criteria`.
  Rewording it does not change the spec's meaning.
- **Exact text**: any other quoted text, such as the text of an outcome (`refuse "…"`,
  `otherwise charge "4.99 €"`), a `Text` value, and the prose of an example. It is part of the
  contract: changing it changes the spec's meaning.

The model keeps exact outcome text separately from the verb (`exact` in the views). A rule's
fingerprint (§14) covers every text of the rule, explanation and exact alike.

### References inside texts

`[[reference]]` inside a text names another part of the spec: `because "after [[Order/deliver]]
the payment is on its way";`. The reference is everything between `[[` and the next `]]`, trimmed.
`check` resolves each one from the text's component (§3) and reports one that names nothing
(`P093`); a reference to another component needs `depends on` (`P091`).

`[[…]]` is read in the texts of `says` (rules, terms and extensions), `because`, `when`, `while`,
`if`, `does`, the triggers of cases, `criteria`, and an example's prose (`given "…"`,
`on "…"`, `expect "…"`). Exact text is never interpreted: in the text of an outcome or a `Text`
value, `[[` and `]]` are ordinary characters.

A term is there to be cited: a term that no `[[…]]` names is warning `W107`.

## 3. Names and references

| Name | Rule | Used for |
|---|---|---|
| kebab-case ID | Starts with `a`–`z`; only `a`–`z`, `0`–`9` and `-`; no trailing `-`; no `--`. | components, terms, rules, decisions, cases, examples, states, events, extensions, extension facts, kind values |
| type name | Starts with `A`–`Z`; only ASCII letters and digits. | kinds, machines |

A name that breaks its rule is `P011`. A kind value also may not be `none`, `true` or `false`,
which are literals (`P011`). Not checked: the names of extension fact fields, and the names in
typed `given`/`expect` bindings. They are single words, but any word is accepted.

References:

| Reference | Names |
|---|---|
| `component/id` | A rule, term, kind, machine, extension or decision of a component (`checkout/shipping-price`, `task-life/Phase`). |
| `component/rule/part` | A case or an example of a rule (`checkout/shipping-price/heavy`). |
| `component/Machine/event` | The transitions of a machine that share an event (`checkout/Order/pay`). |
| `component/Kind` | A kind of another component, wherever a type or kind is expected (`across app/Lang;`). |

Inside its own component, a reference may leave out the component: `shipping-price/heavy`,
`Order/pay`. That short form is accepted in `[[…]]` (§2), in `rests on` and `superseded by`, and wherever a kind is named; a
`spec:` mark (§11), `view --ref` and `judge` always take the full form.

`spec:` marks accept `component/rule`, `component/rule/part` and `component/Machine/event`.
`view --ref` (§10) accepts any of the references above.

## 4. Top-level declarations

After `component`, a file holds any number of the declarations below, in any order: `depends on`,
`uses`, `extension` (in either form), `owns`, `exempt`, `term`, `kind`, `rule` (in either form),
`machine` and `decision`. Any other
keyword is `P016`. `shape` is not part of the language (`P018`): nothing would check a shape's
fields, so it would only restate the code. Name the values a rule decides with a `kind`, and the
exact ones in its examples.

### `component`

```probata
component checkout;
```

Exactly two tokens: the keyword and a kebab-case ID. Or the block form, written without `;`,
which holds what the component owns, leaves out and depends on:

```probata
component chatbot-deeplink {
  owns "App/Deeplink/"
  owns not "App/Deeplink/Generated/"
  exempt "App/Deeplink/README.md" because "prose"
  depends on app
}
```

Each entry starts with `owns`, `exempt`, `depends`, `scope`, `seen` or `screens` and means what the
statement of the same name means (below; `seen in` and `screens` in §1); anything else in the block
is `P110`.

### `extension <name> "<path>"`

```probata
extension e2e "specs/extensions/e2e" {
  command: ["tools/mav"]
  param udid: ["scripts/booted-simulator.sh"]
  timeout: "30min"
}
```

Declares an extension: an executable that speaks `probata.extension/1`
([the protocol](extension-protocol.md)) and offers rule types (§5a). Written without `;`; the
settings block is optional.

- The name is kebab-case. Declarations share one namespace across every file: declaring a name
  twice is `P117`.
- The path is relative to the root (`--root`; for `check`, the one folder given, else the working
  directory), without `.` or `..` (`P117`). The extension runs with the root as its working
  directory.
- Settings are `name: value` properties (§5a), sent to the extension as `config` in every
  request, except three that Probata reads: `timeout: "<duration>"` (`s`, `min` or `h`) limits
  `run` (an hour by default); `param <name>: ["program", "arg"…]` runs that command from the root
  before a `run` and sends its trimmed output as `params.<name>`; and `adequate: required` asks for
  an adequate judgement of every rule of the extension's types, even where a type's policy makes it
  optional (§5a). `adequate` takes no other value (`P117`).
- `check` asks every declared extension to `describe` its types. One that cannot is `P118`; a type
  that another extension, or Probata itself (`judge`, `person`), already offers is `P117`.

This form is distinct from the older `extension <id> { … }` block below, which declares typed facts
and runners inside the language and stays supported for rules written in the older form.

### `depends on`

```probata
depends on app;
```

Exactly `depends on <component>;`. A component may cite the kinds, rules, extensions and
other parts of another component only if it declares `depends on` that component. Citing one
without it is `P091`; the message names the line to add. Citations are: a `component/Kind` type
(extension fact fields, typed bindings, `decides`, `across`), `uses component/extension`,
`rests on component/decision`, `superseded by component/decision`, and a `[[component/…]]`
reference in a text.

- Any other form, a component that depends on itself, or the same `depends on` twice is `P090`.
- A component that does not exist is `P092`; the message lists the known ones.
- A `depends on` that nothing in the component cites is warning `W106`.

Dependencies need not be acyclic. This declaration grants permission to
reference another component in a specification. It establishes no permission
or prohibition on imports in the implementation. See [boundaries](boundaries.md).

### `extension`

```probata
extension snapshot-testing {
  says "A snapshot test: the reference images it recorded are the rule's evidence.";
  fact snapshot {
    test: Text;
    name: Text?;
  }
  evidence "**/__Snapshots__/{test}/{name}.*.png";
}
```

A block with a kebab-case ID that declares typed facts rules can state, and where their evidence
lives. It holds:

- `says "…";`: what it is, optional.
- `fact <name> { <fields> }`: any number. The name is kebab-case and cannot be a core rule fact
  (`when`, `while`, `if`, `does`, `says`, `because`, `decides`, `case`, `otherwise`,
  `example`, `judged`, `evidence`, `across`, `criteria`). Fields are written `name: Type;` or
  `name: Type = default;`. A field is optional when its type is `T?` or it has a
  default. A fact declared twice in the extension is reported and the second is ignored.
- `evidence "<pattern>";`: any number. One quoted path pattern, with the globs of `owns`, in which
  `{field}` stands for the value of that field in each use (§12). Every `{field}` must be a field
  of one of the extension's facts.

- `runner bazel;` or `runner mav;`: optional, at most once. The extension runs tests (below).

Anything else in the block, or any of these in another form, is `P100`. Field types and defaults
are checked as in §7.

#### Runners

```probata
extension bazel-tests {
  says "Tests that Bazel runs: a test file's target is found with bazel query and run with bazel test.";
  runner bazel;
  runs "tests/**/*.rs";
  command "bazelisk";
  timeout 10min;
}
```

There is no list of tests in a spec. A test is a file that cites a rule or a machine event with a
`spec:` mark (§11) and that a **runner** runs: an extension with `runner`, used by the component
whose rule or event the file cites. `probata verify` (§10) runs such files, and the ledger (§14) keeps one pass per test file.
A runner's facts:

| Fact | Meaning |
|---|---|
| `runner bazel;` / `runner mav;` | Required first, once. `bazel` runs a file through the Bazel test targets that hold it; `mav` runs it as a mav flow. |
| `runs "glob";` | Required, repeatable. One quoted path or glob, with the globs of `owns`, of the files that are this runner's tests. A file that cites a rule or an event is a test only when a `runs` of a runner its component uses matches it: production code and evidence that cite a rule are not tests. |
| `command "program" "arg"…;` | Optional. The program and its leading arguments, each quoted. Default `"bazelisk"` for `bazel`, `"mav"` for `mav`. A later `command` replaces an earlier one. |
| `param <name> "program" "arg"…;` | `mav` only, repeatable. A flow parameter whose value is the trimmed standard output of the command, run from the root before the flow. |
| `timeout <duration>;` | Optional. A whole number with `s`, `min` or `h` (`90s`, `10min`, `2h`), more than zero. Default `1h`. |

How each runner runs a test file, from the root, without a shell, with standard input closed:

- **bazel**: `<command> query <file>` gives the file's label; `<command> query
  'tests(rdeps(<package>/..., <label>))'` gives the test targets of its package that depend on it;
  then `<command> test <target>` runs each target once, even when several pending files share it.
  A result Bazel has cached answers at once. The file passes when every one of its targets passes.
  A file Bazel does not know, or that no test target holds, fails.
- **mav**: `<command> run <file> --param=<name>=<value>…`, one `--param` per `param`. A `param`
  whose command fails makes the flow fail without running it.

When several runners match a file, the first one runs it: the components whose rules it cites by
ID, and each one's `uses` in order. A runner fact before `runner`, a second `runner`, a runner other than `bazel` or `mav`,
`command` or `param` without quoted strings, `param` in a `bazel` runner, a `runs` that is not one
quoted string, a malformed `timeout`, or a runner without `runs` is `P104`.

### `uses`

```probata
uses snapshot-testing;  # declared in this component
uses testing/snapshot-testing;  # declared in the component `testing`
```

Exactly `uses <extension>;` for an extension of the same component, or `uses
<component>/<extension>;` for another component's, which also needs `depends on` that component
(`P091`). A rule of the component may state the facts of the extensions it uses (§5). Any other
form, the same `uses` twice, or an extension that does not exist is `P103`.

### `owns` and `owns not`

```probata
owns src/checkout/;
owns not src/checkout/generated/;
```

`owns <path>;` declares code the component answers for; `owns not <path>;` excludes paths from the
component's own `owns`. The path is a word or a quoted string, and is one of:

- an exact file: `src/checkout/shipping.rs`
- a folder, ending in `/`: everything under it, at any depth
- a glob: `*` matches within one path segment, `?` matches one character, and a segment `**`
  matches any number of segments (including none): `crates/*/src/disk_*.rs`, `src/**/*.rs`

Paths use `/`, are relative to the coverage root (§12), and may not start with `/` or contain a `.`
or `..` segment (`P010`). Any other form is `P010`.

### `exempt`

```probata
exempt src/checkout/generated/ because "generated from the API schema";
```

Exactly `exempt <path> because "<reason>";`. The path follows the rules of `owns`. Without the
reason, or in any other form, it is `P017`. Exempt files are left out of the deletion test and
listed with their reason (§12). `exempt` is declared in a component, but it applies to files
regardless of who owns them.

### `term`

```probata
term peak {
  says "The most disk a node took in one run, kept per project.";
}
```

A block with a kebab-case ID holding exactly one `says "…";`. Any other fact is `P013`; a missing
`says` is `P014`. A term earns its place where a text cites it as `[[peak]]` (§2); a term nothing
cites is warning `W107`.

### `kind`

```probata
kind Verdict {
  refuse;
  allow;
}
```

A block with a type name, holding one value per fact. Each value is a single kebab-case word that
is not `none`, `true` or `false` (`P011`). A fact that is not a single word is `P013`; a value
listed twice is `P015`, and the repeated value is ignored.

A kind earns its place by being used: a rule `decides` it, or an example binding, an extension
fact field or an `across` takes it as a type. A kind used by nothing is warning `W108`. A kind used
only by `decides` must have every value decided by some case or `otherwise`; a value no rule
decides is also `W108`. A kind used as a type or by `across` is a domain, and all its values are in
play.

### `decision`

```probata
decision hold-payments {
  status accepted;
  says "The shop holds the buyer's payment until the buyer confirms the item arrived as described.";
  because "a buyer pays a stranger only when someone else holds the money";
  considered "pay the seller at once and refund through a dispute";
}
```

A decision is the reason behind several rules, written once, with its status. Rules cite the
decisions they rest on with `rests on` (§5). Each fact earns its place:

| Fact | Count | Why it is there |
|---|---|---|
| `status proposed;` `accepted` `rejected` `superseded` | exactly one | What the decision is worth now: a rule may rest on a proposed or accepted one, never on a rejected or superseded one (`P097`). |
| `says "…";` | exactly one | What was decided: what a judge reads when it judges a rule that rests on it. |
| `because "…";` | exactly one | Why: the part of a decision that a rule's own `because` would otherwise repeat. |
| `considered "…";` | any | An alternative weighed and turned down, so the next reader does not propose it again unknowing. |
| `superseded by <decision>;` | one, only when `superseded` | The decision that replaces it: the rules resting on this one are told where to go. Local, or `component/decision` with `depends on`. |

- A decision without a status, `says` or `because`, with a status other than the four, with a
  fact repeated or with any other fact is `P094`.
- A `superseded` decision without `superseded by`, `superseded by` on a decision that is not
  superseded, or a replacement that names no decision, the decision itself, or a decision that is
  rejected or superseded itself, is `P095`.
- A decision that is proposed or accepted and that no rule rests on (and no text cites as
  `[[decision]]`) is warning `W109`. Rejected and superseded decisions stay as history.
- Decisions share the component's namespace with terms, kinds, rules and machines (`P070`), and
  `[[decision]]` in a text names one.
- The meaning of every decision a rule rests on is part of that rule's adequate judgement (§14).

### `rule` and `machine`

See §5 and §6.

### The `<id> { … }` form

`term`, `kind`, `rule`, `machine`, `decision`, `extension`, `fact`, `case` and `example` all take exactly one name and a
block. Missing the name, adding extra words, or ending with `;` instead of a block is `P012`.

## 5. Rules

```text
rule <id> {
  <facts>
}
```

Facts may appear in any order, except that no `case` may follow `otherwise`.

| Fact | Form | Count | Notes |
|---|---|---|---|
| trigger | `when "…";` `while "…";` `if "…";` | at most one (`P030`) | Event, state or condition. |
| `does` | `does "…";` | any | What the system does. |
| `says` | `says "…";` | at most one (`P032`) | A statement, for rules that are not an action. |
| `because` | `because "…";` | at most one (`P032`) | The reason. |
| `decides` | `decides <Kind>;` | at most one (`P032`) | The kind whose values are the outcomes of the cases and `otherwise`. Any other form is `P081`. |
| `case` | `case <id> { … }` | any | See below. |
| `otherwise` | `otherwise <verb>;` or `otherwise <verb> "…";` | at most one (`P032`) | The outcome when no case matches. With no verb it is `P031`. |
| `example` | `example <id> { … }` | any | See below. |
| `judged by` | `judged by capture;` `judged by video;` `judged by agent;` `judged by person;` | one | Any other form is `P050`. |
| `evidence` | `evidence <path or glob>;` | any | One word or quoted string. Otherwise `P051`. A path with `{Kind}` places must be quoted (see Judgement). |
| `across` | `across <Kind>;` or `across <Kind>: a \| b;` | one per kind (`P084`) | Otherwise `P052`. |
| `criteria` | `criteria { "…"; "…"; }` | — | Each item is one quoted text (`P053`). |
| `rests on` | `rests on <decision>;` or `rests on <component>/<decision>;` | any | A decision (§4) this rule follows. It must name a decision (`P096`) that is proposed or accepted (`P097`); another component's needs `depends on` (`P091`). A repeat or any other form is `P096`. |
| `watches` | `watches <path or glob>;` | any | A versioned file the rule depends on without its component owning it. See Watched files below. One word or quoted string, relative to the coverage root, without `.` or `..` (`P010`); a repeat is ignored. |
| extension fact | `<fact> field: value, field: value;` | any | A fact of an extension the component uses. See below. |

Each text fact (`when`, `while`, `if`, `does`, `says`, `because`, `on`, and `says` in a term
or an extension) takes exactly one quoted string: `kw "…";`. Anything else is `P010`.

A fact with any other keyword is read as an extension fact; one that cannot be (it has a block, or
its words are not `field: value` pairs) is `P013`. `law` is not part of the language (`P038`): no
test could cite it. Write the property as its own rule, `rule <name> { says "…"; because "…"; }`,
and cite that.

Checks on the whole rule:

- It needs at least one `does` or a `says` (`P037`).
- Both `does` and `says` is warning `W101`.
- An outcome in a case, or `otherwise`, without `decides` is `P080` (§5, Cases).
- `decides` with no case, or a decision table whose outcomes carry no exact text, is `P039`.
- Cases under `decides` without `otherwise` is warning `W102`.
- `evidence`, `criteria` or `across` without `judged by` is warning `W103`.

### Cases

A case is one of two things, depending on whether the rule `decides`.

**A named condition**, in a rule without `decides`: the case holds exactly one trigger (`when`,
`while` or `if`) and nothing else. It names one condition of the rule so a test can cite it as
`component/rule/case`.

```probata
rule only-local-writable-volumes {
  does "watch a volume only while it can be read, is local and can be written";
  does "ignore it in each case below";
  case read-only {
    when "the volume is read-only";
  }
  case on-the-network {
    when "the volume is on the network";
  }
}
```

An outcome in such a case, or an `otherwise`, is `P080`: without `decides` there is no vocabulary
of outcomes.

**A row of a decision table**, in a rule with `decides <Kind>;`: the case holds exactly one trigger
and exactly one outcome.

```probata
case heavy {
  when "the parcel weighs over 30 kg";
  charge "12 €";
}
```

- An **outcome** is `verb;` or `verb "exact text";`, where the verb is a value of the rule's
  `decides` kind (`P083` otherwise). Any other form is `P031`.
- A second trigger is `P030`; a second outcome is `P035`; a missing trigger is `P036`, and so is a
  missing outcome under `decides`.
- Cases are evaluated in order and the first that matches wins. A case after `otherwise` is `P033`.
- `otherwise <verb>;` is the last row: the outcome when no case matches. Without it, warning
  `W102`.

The outcomes are contract, so a decision table must carry exact text in at least one outcome (a
case's or `otherwise`'s): verbs alone only restate the rule's `does`, and a test would check
nothing more. A table with no exact text is `P039`:

- when every case has the same verb, the cases are conditions, not a decision: drop `decides`,
  `otherwise` and the outcomes, and keep each case as a named condition;
- otherwise, write one rule per outcome, or give the outcomes their exact text (`refuse "…";`).

`decides` with no case is also `P039`.

Probata does not execute verbs. They are the vocabulary the rule, the code and the tests share.

### Examples

```probata
example timeout {
  given hold: Duration = 15min;
  given "the buyer has two items reserved";
  on "the buyer leaves the screen open for 20 minutes";
  expect "the items go back on sale";
}
```

An example holds:

- `given` — any number. Prose `given "…";`, typed `given name: Type = value;`, or inferred
  `given name = value;`.
- `on "…";` — optional, the action. At most one (`P032`).
- `expect` — at least one (`P041`), prose, typed or inferred like `given`.

An inferred binding takes its type from its literal (§7): a quoted string is `Text`, `true` or
`false` `Bool`, `3` `Int`, `2.5` `Decimal`, `1GB` `Size`, `15s` `Duration`, `10%` `Percent`,
`09:58` `Time`, and a list whose items all have one type `T` is `[T]`. A bare word is a kind value
and says nothing of its kind: write `name: Kind = value;`. A value whose type cannot be inferred
(a bare word, a list of mixed or no items, a number and a unit with a space between) is `P042`.

```probata
example late-link {
  given link = "https://shop.example/r/42";
  given size = 1GB;
  given wait = 15s;
  given discount = 10%;
  given at = 09:58;
  given tracked = true;
  given tags = ["gift", "fragile"];
  expect state: Shipping = free;
}
```

A typed binding without `= value` is `P040`, and so is a `given`/`expect` that is neither prose nor
typed. Any other fact is `P013`. Types and values are checked as in §7.

Cases and examples share one namespace inside their rule: an ID used twice is `P034`.

An example with at least one typed binding (`name: Type = value` or `name = value`) is checked by a
test: like a case, a test must cite it as `component/rule/example` before the rule is verified
(§10, `validate`). An example with only prose bindings illustrates the rule; nothing checks it, so
no test has to cite it.

### Extension facts

```probata
snapshot test: "SummaryViewTests", name: "testTotalIncludesShipping";
```

A rule states a fact of an extension its component uses (§4) as the fact's name followed by
`field: value` pairs separated by commas. A fact with no fields is the name alone.

- The fact must belong to exactly one extension the component uses: an unknown name, or one that
  several used extensions declare, is `P101`.
- Each field must be a field of the fact and appear once, and every required field must be given
  (`P102`).
- Each value is checked against the field's type as in §7 (`P086`); kinds in field types are looked
  up in the extension's component.

`coverage` turns each use into evidence (§12).

### Watched files

```probata
rule shipping-price {
  does "charge shipping by the parcel's weight and the basket's total";
  watches src/legacy/coupons.rs;
}
```

`watches <path>;` names versioned files the rule depends on without its component owning them: a
registry, a shared table, code of another team. The path is a file, a folder ending in `/` or a
glob, as in `owns`. Every test file that cites the rule (or one of its parts) rests on the files it
watches too: editing one re-opens those tests (§14). A watch never counts as ownership, so the
deletion test (§12) is unchanged, and a file may be watched by any number of rules. A watch that
matches no versioned file is `C010`.

### Judgement

`judged by capture`, `judged by video`, `judged by agent` or `judged by person` marks a rule that
is proven by inspection rather than by an automated assertion. These four judges are native. A
judgement is recorded with `probata judge` and rests on the versioned files its `evidence` matches
and the files its extension facts find (§10, §12, §14).

- `criteria { … }` is required (`P054`).
- At least one `evidence` is required for `capture`, `video` and `agent` (`P055`); it is optional
  for `person`.
- `across <Kind>;` takes every value of the kind; `across <Kind>: a | b;` a subset, where each value
  must belong to the kind (`P083`). The kind must exist (`P082`). One `across` per kind (`P084`).
  The kind can be local or `component/Kind`.
- Each `across` dimension needs a capture per value, so an `evidence` path must say where each one
  goes with a `{Kind}` place (the kind's own name, without its component), and the path must be
  quoted. A judged rule with `evidence` and an `across` whose `{Kind}` no evidence path holds is
  `P087`.

```probata
rule summary-shows-total {
  says "The checkout summary shows the total with shipping before paying.";
  judged by capture;
  evidence "tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.{Lang}-{Theme}.png";
  across app/Lang;
  across app/Theme: light;
  criteria {
    "The total includes shipping and matches the sum of its lines.";
  }
}
```

The rule view (§13) shows the resulting matrix and the number of expected captures: the product of
the number of values of each dimension. `check` does not look at the file system; `probata judge
--kind judged` refuses until every combination of values has a matching versioned file (§10). A
`{Kind}` place matches any text inside one path segment when the files are read.

Evidence that an extension fact of the rule finds (§12) counts as the rule's evidence too, so an
`evidence` line that names the same files is redundant: `coverage` reports it as `C009`.

## 5a. Typed rules

```probata
rule "A logged-out user logs in before the chatbot opens": e2e {
  session: loggedOut
  open: "myapp://chatbot?source=help_center&message=Hello"
  expect: ["Login or sign up", "Chat Support"]
}
```

A rule's type is what proves it. `rule "<Title>": <type> { <property>: <value> … }`, written
without `;`; braces delimit the body and whitespace carries no meaning.

- **The title is the rule.** Its id is the title's slug: lowercase ASCII letters and digits, every
  other run of characters one `-` (`"Opens the chatbot with source, sourceInfo and message"` →
  `opens-the-chatbot-with-source-sourceinfo-and-message`). `spec:` marks cite that id
  (`spec: chatbot-deeplink/a-logged-out-user-logs-in-before-the-chatbot-opens`), and it shares the
  component's namespace with every other declaration (`P070`). A title with no letter or digit is
  `P110`.
- **The type** is a built-in one (`judge`, `person`, below) or one a declared extension offers
  (§4). Any other is `P111`.
- **Properties** say what is claimed and under which conditions, never how: there are no steps.
  A property is `<name>: <value>`; the name is every word up to the colon, so it may have several
  (`back to: "Account"`). Each property appears once (`P116`).
- **Values**: `"text"`, whole numbers (`2`), `true` / `false`, a bare name (an enum member, like
  `loggedOut`), and lists `[a, b]` of any of these. Anything else is `P110`, and so is a block
  (`example "…" { … }`) inside a rule: a rule holds `name: value` entries only.
- **Domain values are text.** The core has no link, date or money type: a link is `"text"`, and
  the extension whose type needs it to be a link checks it in `check` (the `e2e` extension does
  for `open`). Examples are text for readers too, with exact values in backticks when they
  matter; nothing checks them (decision 35).

```probata
rule "Opens the chatbot with source, sourceInfo and message": unit {
  when: "the app opens a chatbot link with source, sourceInfo and message"
  then: "the chatbot opens with those three values, unchanged"
  examples: ["`myapp://chatbot?source=help_center&sourceInfo=360001&message=Hello%20World` opens with source `help_center`, sourceInfo `360001` and message `Hello World`"]
}
```

### Type checking

A type lists its properties, each with a value type and whether it is required. `check`
type-checks every typed rule against it:

| Value type | Accepts |
|---|---|
| `Text` | `"text"` |
| `Bool` | `true`, `false` |
| `Int` | a whole number |
| `[T]` | a list whose items are each a `T` |
| `enum{a, b}` | one of the bare names listed |

There is no other value type. A `describe` that offers one (`Url`, `example{…}`, …) is refused
whole (`P118`, "… is not a property type").

A property the type does not have is `P112` (the message lists the ones it has), a missing required
one `P113`, a value of the wrong type `P114`, a name that is not a member of the enum `P115`.

### Built-in types

Two types need no extension. Each asks for a judgement (`probata judge … --kind judged`), like a
rule with `judged by` (§5).

| Type | Property | Value | Required | |
|---|---|---|---|---|
| `judge` | `looks at` | `Text` | yes | What the agent judging it looks at. |
| | `evidence` | `[Text]` | yes | Versioned files or globs it reads. |
| | `criteria` | `[Text]` | yes | What must hold for the rule to be met. |
| `person` | `looks at` | `Text` | yes | What the person looks at. |
| | `across` | `[Text]` | no | Each variant they look at it in. |
| | `criteria` | `[Text]` | no | What must hold. |

### Verifying a typed rule

For a rule whose type an extension offers ([the protocol](extension-protocol.md)):

- Its **evidence** is every versioned file that matches the type's evidence globs and cites the rule
  with a `spec:` mark. None is `untested`.
- **`check`**: the extension says, property by property, whether that evidence covers what the
  rule claims. A property it reports as not covered is a `check` item of `validate`: a gap the
  author closes, no agent needed.
- **`run`**: `verify` asks the extension to run the evidence; a pass goes to the ledger at the
  fingerprint of the rule's meaning (its properties), the files `check` said its answer rests on
  (`inputs`), the component's code and its watched files (§14).
- **`adequate`**: only for what `check` cannot decide, the properties no finding
  names, and only once `check` reports no gap. Whether it is needed is the type's policy, declared
  by its extension (`"adequate": "required"` or `"optional"`; required when absent):
  - `required`: the rule passes only with a `met` judgement at the current fingerprint.
  - `optional`: a passing run is enough; `validate` lists no `adequate` item and `status` waits for
    none. A judgement may still be recorded (`probata judge --kind adequate`) and counts: `met` keeps
    the pass, `unmet` fails the rule.

  `unit` is optional: its proof is the cited test passing. Its extension checks nothing about
  `when`, `then` or `examples` (a test's assertions vary too much, in names, matcher libraries and
  languages, to check), so they stay undecided; that a test cites the rule is what makes it
  tested. `e2e` is optional too: its `check`
  decides every property, so nothing is left to judge. A project requires the judgement for every
  type of an extension with `adequate: required` in its declaration (§4). Mutation testing is the
  intended mechanical way for an extension to decide adequacy in the future; none does yet.

## 6. Machines

```probata
machine Phase {
  states unstarted*, in-progress*, delivered, finishing, completed!, cancelled!;
  start: unstarted -> in-progress;
  deliver: in-progress -> delivered;
  close: unstarted | in-progress | delivered -> finishing;
  drained: finishing -> completed [the close was to complete];
  drained: finishing -> cancelled [the close was to cancel];
}
```

A `machine` has a type name and holds:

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

## 7. Types and literals

### Types

A type is written as one of:

| Type | Meaning |
|---|---|
| `Text`, `Int`, `Decimal`, `Bool`, `Size`, `Duration`, `Percent`, `Time` | Built-in types. |
| `Name` or `component/Name` | A kind (§8). |
| `[T]` | A list of `T`. |
| `T?` | `T` or `none`. |

These nest: `[[Size]]`, `[Size?]`, `Plan?`. A type that is not of this form, or that names nothing
known, is `P085`. Types appear in extension fact fields and in typed `given`/`expect` bindings.

### Literals

| Type | Accepted values |
|---|---|
| `Text` | A quoted string. Any unquoted value is an error. |
| `Int` | An integer, optionally signed: `3`, `-3`. |
| `Decimal` | A number with no letters: `80`, `4.99`, `-4.5`. |
| `Bool` | `true` or `false`. |
| `Size` | A non-negative number glued to one of `B`, `KB`, `MB`, `GB`, `TB`, `KiB`, `MiB`, `GiB`, `TiB`: `1GB`, `1.5GB`, `0.5GiB`. |
| `Duration` | A non-negative number glued to one of `ms`, `s`, `min`, `h`, `d`: `15s`, `20min`, `3d`. |
| `Percent` | A non-negative number glued to `%`: `10%`, `12.5%`. |
| `Time` | `HH:MM`, two digits each, hours `00`–`23`, minutes `00`–`59`: `09:58`. |
| a kind | One of the kind's values. |
| `[T]` | `[a, b, …]` with every item a `T`; `[]` is the empty list. |
| `T?` | `none`, or a `T`. |

The number in a unit literal is digits with at most one `.`, neither first nor last: `1.GB` and
`.5GB` are invalid. Units are case-sensitive, and `GB` and `GiB` are different units. A space
between a number and a known unit (`1 GB`, `15 s`, `10 %`) is an error that says to glue them; two
words that are not a number and a unit (`1 2`) get the generic message.

There is no expression language: values are literals only. Any wrong value is `P086`.

## 8. Namespaces and resolution

- **Components** are global: the same ID in two files is the same component. A component sees
  another one's names only through `depends on` (§4).
- **Inside a component**, terms, kinds, rules and machines share one namespace across all
  the component's files. A second declaration with an ID already used is `P070`, reported at the
  later declaration (by file order, then line) and pointing at the earlier one.
- **Inside a rule**, cases and examples share one namespace (`P034`).
- **Inside a machine**, state names are unique (`P060`). Events may repeat with different sources or
  guards.
- **Inside a kind**, values are unique (`P015`).
- **Inside an extension**, fact names are unique (`P100`).
- **Type and kind lookup** (`decides`, `across`, field and binding types): an unqualified name looks
  only in the current component; `component/Name` looks in that component. An unknown kind in
  `decides` or `across` is `P082`; the message lists the kinds that are known. The built-in type
  names are checked first, so a kind named like a built-in is never used as such.
- **Extension lookup** (`uses`): a bare name looks in the current component; `component/name` in
  that component.

## 9. Formatter

`probata fmt` has one layout and no options. It works on the syntax tree, so it formats files that
have model errors, but not files with syntax errors (`P001`–`P004`). Formatting never changes the
model, and formatting twice gives the same result.

- Two-space indentation; one statement per line; every fact ends with `;`.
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
probata check [paths…]
probata fmt [--check] [paths…]
probata view [paths…] [--ref reference] [--against git-rev] [--root dir]
probata graph [specs…] [--root dir] [--against git-rev]
probata context [specs…] [--root dir] (<path>… | --component <id> | --changed [<base-rev>]) [--json]
probata coverage [specs…] [--root dir] [--json]
probata validate [specs…] [--root dir] [--json]
probata verify [specs…] [--root dir] [--all]
probata judge <component/unit> <met|unmet> --kind adequate|judged --reasoning TEXT [--nearest-wrong TEXT] [--root dir] [specs…]
probata status [specs…] [--root dir] [--json] [--strict]
probata merge-ledger <base> <ours> <theirs> [path]
probata register-merge-driver [program] [--root dir]
probata lsp
```

Spec paths default to `specs/` if present, otherwise the project root. Folders are searched for `.probata` files as described in §1. Under
`bazel run`, the tool changes to the directory where the command was typed
(`BUILD_WORKING_DIRECTORY`), so relative paths are the user's:

```sh
bazelisk run //:probata -- check examples/shop
```

Any other first argument, or none, prints the usage to stderr and exits `2`.

### `check`

```text
probata check [paths…] [--root dir]
```

Reads every file, builds the model, and runs all checks: syntax, structure, names, machines,
namespaces, kinds, types and literals. It asks each declared extension (§4) to `describe` its types
and type-checks every typed rule against them (§5a); extension paths start at `--root`, by default
the one folder given, else the working directory. Prints every diagnostic as

```text
<file>:<line>:<col>: error[<code>]: <message>
<file>:<line>:<col>: warning[<code>]: <message>
```

sorted by file and position, then a summary line with the number of files, components, rules,
cases, examples, machines, terms, types (kinds), errors and warnings.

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

- `--ref checkout` keeps everything of the component, including its glossary and vocabulary.
- `--ref checkout/shipping-price` keeps the rule view and the decision table of that rule.
- `--ref checkout/shipping-price/heavy` (a case) keeps the same two; a reference to an example
  keeps only the rule view.
- `--ref checkout/Shipping` (a kind) keeps the component's vocabulary; a term keeps its
  glossary.
- `--ref checkout/Order` or `--ref checkout/Order/pay` (a machine or one of its events) keeps the
  state-machine view.
- `--ref checkout/hold-payments` (a decision) keeps its decision view.

With `--against <git-rev>`, every component, rule, case, example, event edge and decision is marked
against the specs at that revision (§17), removed items come back with their old content, and the
object carries an `against` summary. `--root` (default `.`) is where git tracks the files, to say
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

Prints the spec graph as JSON (§16): every component, every rule with the decisions it rests on,
its parts, the files it
watches, the tests that cite it and its state; every decision with its status; every machine
event; and every test with its runner and state. Reads the specs (default `specs/` if present, otherwise the root). States and
tests come from the same code as `status`, over the files git tracks under `--root` (default `.`);
when the root is not inside a git repository they are `null` and no test is listed. With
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
components that own the given paths (and the rules of other components that watch or cite them),
a named component, or what changed since the merge-base with `<base-rev>` (default: the upstream,
else `main`). For each: its rules with their key properties, how each is proven (its type and the
evidence that cites it) and its state (from the same code as `status`; `null` outside git), the
decisions they rest on, the rule titles of the components it depends on, and, for paths, what a
change to those files reopens (test passes, typed runs, checks and judgements whose fingerprints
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

Reads the specs (default `specs/` if present, otherwise the root), then measures the files git tracks under `--root` (default
`.`). Prints the report described in §12, or, with `--json`, the report as JSON.

| Exit | When |
|---|---|
| 0 | No coverage error (warnings such as `C008` allowed). |
| 1 | A spec has an error (nothing is measured), or the report has at least one error (`C…`). |
| 2 | `git` cannot be run, or the root is not inside a git repository. |

Spec paths are relative to the current directory; `owns`, `owns not` and `exempt` paths are
relative to `--root`.

### `validate`

```text
probata validate [specs…] [--root dir] [--json]
```

Lists every item that is not valid at the current fingerprints (§14), as one round of work. It
never runs a test. With `--json` it prints `{ "status", "items", "places" }`; `places` is the one
`view` prints (§13). Reads the specs (default `specs/` if present, otherwise the root) and measures the files git tracks under
`--root` (default `.`), like `coverage`.

What a test proves on its own is a **unit**: a rule (`component/rule`), or a machine event
(`component/Machine/event`). Inside a rule that is not judged, each case and each typed example
(§5) is a **part** that a test must cite by name: a rule is not verified while one of its
conditions goes untested. A prose example needs no citation. There are four kinds of item:

| Kind | Subject | Valid when | What to read |
|---|---|---|---|
| `untested` | A unit no test a runner runs cites, and that is not judged; or a part (`component/rule/part`) of a rule that is not judged and that no such test cites by name. | A test a runner runs cites it. Its author writes that test: no validator can. | The rule or machine (`file:line`). |
| `test` | A test file: it cites a unit and a runner (§4) runs it. | The ledger holds a pass at its current fingerprint, for every component whose units it cites. | `runner bazel` or `runner mav`. |
| `adequate` | A unit that some test file cites, with no untested part. | Its latest judgement at the current fingerprint is `met`. | The rule or machine (`file:line`) and every test file that cites the unit. |
| `judged` | A rule with `judged by`. | Its latest judgement at the current fingerprint is `met`. | The rule (`file:line`) and its evidence: every versioned file its `evidence` paths match (each `{Kind}` place open) and every file its extension facts find. |

A rule whose type an extension offers (§5a) has its own items, all with the rule as subject, and
validate asks its extension to `check` it (it reads the evidence; it runs no test):

| Kind | Valid when | What to read |
|---|---|---|
| `untested` | A file among the type's evidence globs cites it. | The rule (`file:line`) and the globs. |
| `check` | Every finding the extension's `check` returns is covered. | The rule (`file:line`), then `property: detail` for each gap. |
| `test` | The ledger holds a pass of its `run` at its current fingerprint. | `extension <name>` and its evidence. |
| `adequate` | Only when `check` reports no gap and leaves a property undecided, and the type's policy (or the declaration's `adequate: required`) requires a judgement: its latest judgement at the current fingerprint is `met`. Under an optional policy, listed only when that judgement is `unmet`. | The rule, `judge: <the undecided properties>`, and the files `check` said its answer rests on. |

When there is a `check` item, the count line also says how many evidence gaps there are. On
`examples/deeplink`, before anything ran (one flow step missing; both `unit` rules and the `e2e`
rules make the adequate judgement optional, so none is pending):

```text
test     missing chatbot-deeplink/opens-the-chatbot-with-source-sourceinfo-and-message
                 extension unit
                 App/Deeplink/Tests/ChatbotDeeplinkTests.swift
test     missing chatbot-deeplink/ignores-unknown-keys
                 extension unit
                 App/Deeplink/Tests/ChatbotDeeplinkTests.swift
test     missing chatbot-deeplink/a-logged-out-user-logs-in-before-the-chatbot-opens
                 extension e2e
                 flows/chatbot_logged_out.yaml
check    missing chatbot-deeplink/opens-on-top-of-the-current-screen
                 examples/deeplink/specs/chatbot-deeplink.probata:34
                 back to: nothing closes what opened after the last expected text, so "Account" is never checked (flows/chatbot_on_top.yaml)
test     missing chatbot-deeplink/opens-on-top-of-the-current-screen
                 extension e2e
                 flows/chatbot_on_top.yaml

pending: 0 untested (its author writes the test), 1 evidence gaps (its author completes the evidence), 4 tests to run (probata verify), 0 adequate and 0 judged to judge (probata judge)
```

A rule with an untested part is not offered as `adequate` yet: the author writes the missing test
first. Each item is in one state: `missing` (nothing recorded yet), `stale` (recorded, but not at
the current fingerprint) or `unmet` (judged `unmet` at the current fingerprint). The output lists
one item per line, kind, state and subject, with what to read below it, then a count. On the shop,
before anything ran:

```text
test     missing tests/order_test.rs
                 runner bazel
test     missing tests/shipping_test.rs
                 runner bazel
untested missing checkout/shipping-price/free-over-50
                 examples/shop/specs/checkout.probata:18
untested missing checkout/buyer-completes-purchase
                 examples/shop/specs/checkout.probata:42
untested missing checkout/refund-window
                 examples/shop/specs/checkout.probata:48
judged   missing checkout/summary-shows-total
                 examples/shop/specs/checkout.probata:55
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.es-light.png
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.it-light.png
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.pt-light.png
adequate missing checkout/Order/pay
                 examples/shop/specs/checkout.probata:34
                 tests/order_test.rs
untested missing checkout/Order/ship
                 examples/shop/specs/checkout.probata:34
untested missing checkout/Order/deliver
                 examples/shop/specs/checkout.probata:34
untested missing checkout/Order/cancel
                 examples/shop/specs/checkout.probata:34

pending: 6 untested (its author writes the test), 2 tests to run (probata verify), 1 adequate and 1 judged to judge (probata judge)
```

When nothing is pending:

```text
clean: every test passed and every judgement holds at the current fingerprints
```

With `--json`, prints `{ "status": "clean" | "pending", "items": [{ "kind", "subject", "state",
"read": [..] }] }` on one line.

| Exit | When |
|---|---|
| 0 | Clean: no item is pending. |
| 1 | At least one item is pending. |
| 2 | A spec has an error (the errors go to stderr), a ledger file cannot be read, `git` cannot be run, or the root is not inside a git repository. |

### `verify`

```text
probata verify [specs…] [--root dir] [--all]
```

Runs every test file (§4, runners) that has no pass at its current fingerprint (§14) through its
runner, and writes a pass for each one that passes. Reads the specs (default `specs/` if present, otherwise the root) and
measures the files git tracks under `--root` (default `.`), like `coverage`.

| Option | Meaning |
|---|---|
| `--all` | Run every test file, even one that already passed at its current fingerprint. |
| `--root <dir>` | The repository root to measure, run from and write under (default `.`). |

Bazel test files are run first: the targets of every pending file are gathered, and each target
runs once. Then each mav flow runs. Before each run it prints `▶ <command>`; at the end, one line
per test file:

```text
▶ bazelisk test //examples/shop:shipping_test
✓ tests/shipping_test.rs  //examples/shop:shipping_test passed
✗ tests/shipping_test.rs  //examples/shop:shipping_test failed (exit status: 3) after 1s; log examples/shop/.probata/runs/examples_shop_shipping_test.log
```

A failed line is followed by the last 12 lines of the log. A test file fails, and writes nothing,
when Bazel does not know it or no test target holds it; when a command cannot start, exits with a
status other than 0, or runs out of time (`killed at its <n>s limit`: its whole process group is
sent `TERM`, then `KILL` two seconds later); when a mav `param` command fails; or when its
fingerprint changed while it ran (`its files changed while it ran; verify again`). A Bazel file
passes when every target that holds it passes.

Commands run with the root as their working directory, without a shell, with standard input
closed, and with their standard output and error written to a log under `<root>/.probata/runs/`
(the target or the flow path, with `/` and `:` as `_`), replaced on every run. `verify` creates
`<root>/.probata/.gitignore` with `runs/` when it does not exist, so logs are never committed.

Then every typed rule whose type an extension offers (§5a), with evidence and no pass at its
current fingerprint, is run through its extension: Probata resolves its `param` settings, prints
`▶ <extension> run <component/rule>` and sends `run` ([the protocol](extension-protocol.md)). A pass
is written only when the answer says `passed`, names only `inputs` that its `check` named
(otherwise the run is rejected), and the fingerprint did not change while it ran:

```text
▶ e2e run chatbot-deeplink/a-logged-out-user-logs-in-before-the-chatbot-opens
✓ chatbot-deeplink/a-logged-out-user-logs-in-before-the-chatbot-opens  flows/chatbot_logged_out.yaml passed
```

When nothing is pending it prints `nothing to run: every test that cites a rule passed at its current
fingerprint (or no extension runs them)`.

| Exit | When |
|---|---|
| 0 | Every test that ran passed (also when nothing ran). |
| 1 | A spec has an error (nothing runs), a test did not pass, or a ledger file cannot be read or written. |
| 2 | `git` cannot be run, or the root is not inside a git repository. |

### `judge`

```text
probata judge <component/unit> <met|unmet> --kind adequate|judged --reasoning TEXT [--nearest-wrong TEXT] [--root dir] [specs…]
```

Records a validator's judgement of a unit: a rule, `component/rule`, or a machine event,
`component/Machine/event`, always in full form. The verdict is `met` or `unmet`. Positional
arguments after the verdict are spec paths (default `specs/` if present, otherwise the root).

- `--kind adequate` judges that the test files citing the unit really check it. It rests on the
  unit's meaning, the decisions it rests on and those files. It needs `--nearest-wrong`: the closest broken behaviour the tests would still accept.
  Rules and events alike are judged adequate.
- `--kind judged` judges a rule with `judged by` (§5) against its criteria. It rests on the rule's
  meaning and its evidence now: the files git tracks under the root that its `evidence` paths match
  (each `{Kind}` place open), and the files its extension facts find. It stores the hash of each.
- `--reasoning` says what was read and why it holds or not. It is required.

The fingerprint and verdict go to the ledger (§14). The reasoning, the nearest wrong behaviour, the
files read and the time go, as one JSON line, to `<root>/.probata/runs/judgements.jsonl`, which is
never committed. Probata does not check who judged: the validation skill
(`skills/probata-validation/SKILL.md`) asks for someone who did not write the work.

A judgement is refused when:

- the reference is neither a rule nor an event, the verdict is neither `met` nor `unmet`, the kind
  is neither `adequate` nor `judged`, or `--reasoning` is missing or empty;
- `adequate`: no test file that a runner runs cites the unit; a case or typed example of the rule
  is cited by no such test (`no test cites <part> yet: an adequate judgement covers the whole
  rule`); or `--nearest-wrong` is missing or empty. For a typed rule whose type an extension
  offers (§5a): no evidence cites it; its `check` reports a gap (`the evidence of r does not cover
  p yet`); or its `check` decides every property (`extension e decides every property of r:
  there is nothing to judge adequate`). A type whose policy makes the judgement optional still
  accepts one;
- `judged`: the unit is not a rule with `judged by` (or of type `judge` or `person`); the rule has `across` and some combination of
  values has no evidence file (`evidence_required: … no evidence file covers Lang=es Theme=light,
  …`): each `{Kind}` place is filled with each value in turn; the rule is judged by `capture`,
  `video` or `agent` and its evidence holds no versioned file (`evidence_required`); or a `capture`
  has no image among its evidence (`png`, `jpg`, `jpeg`, `webp`), or a `video` no video (`mov`,
  `mp4`, `webm`) (`evidence_required`).

A rule judged by `person` may be judged with no evidence. A new judgement at the same fingerprint
replaces the previous one.

```text
judged checkout/Order/pay adequate met: examples/shop/.probata/ledger/checkout/adequate/Order/pay.json
```

| Exit | When |
|---|---|
| 0 | The judgement was written; the ledger path is printed. |
| 1 | A spec has an error, the judgement was refused (`not judged: <reason>` on stderr), or a file cannot be read or written. |
| 2 | Missing arguments (usage on stderr), or `git` cannot be run. |

### `status`

Computes the state of every unit, rules and machine events, from the ledger against the present
(§14) and prints one line per unit, worst first, then a count per state:

```text
· checkout/Order/cancel              not verified — no test cites this event
· checkout/Order/deliver             not verified — no test cites this event
· checkout/Order/ship                not verified — no test cites this event
· checkout/buyer-completes-purchase  not verified (no runner) — tests/maestro/buyer_completes_purchase.yaml cites it, but no extension this component uses runs it
· checkout/refund-window             not verified — no test cites it and it is not judged
· checkout/shipping-price            not verified (shipping_test.rs, parts, adequate) — no test cites free-over-50
✓ checkout/Order/pay                 passed (order_test.rs, adequate)
✓ checkout/summary-shows-total       passed (judged by capture)

8 rules and events: 2 passed, 0 failed, 0 stale, 6 not verified
```

In brackets, what verifies the unit: the names of its test files, `parts` when some case or typed
example of the rule is cited by no test, `adequate`, `judged by <judge>`, or `no runner`. After the
dash, the reason it has not passed.

With `--json`, prints the rows as `[{ "ref", "state", "by": [what verifies it], "why": text or null }]`,
in model order, where `state` is `failed`, `stale`, `not-verified` or `passed`.

| Exit | When |
|---|---|
| 0 | No unit failed (with `--strict`: every unit passed). |
| 1 | A spec has an error, a unit failed, a ledger file cannot be read, or, with `--strict`, a unit did not pass. |
| 2 | `git` cannot be run, or the root is not inside a git repository. |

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
| 1 | Fewer than three arguments, a file cannot be read or written, or one side is not a ledger file Probata can read (`invalid_ledger`). `<ours>` is left untouched, and git reports a conflict. |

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
not there; commit that file. The git configuration is not versioned: run the command once in every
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
- **Completion**: the keywords of the enclosing block; components after `depends on`; extensions
  after `uses`; the facts of the extensions the component uses at the start of a rule fact, then
  their fields, and a field's values when its type is a kind or `Bool`; the kinds after `decides`
  and `across`; a kind's values after `otherwise`, inside a case and after `across Kind:`; the
  judges after `judged by`; types after `:` in typed bindings; state names in
  transitions; and, after `[[` in a text, everything a reference can name.
- **Hover and go to definition** for terms, kinds, rules, machines, states, cases and
  examples (`rule/part`, `component/rule/part`) and transitions (`Machine/event`,
  `component/Machine/event`).

Workspaces: by default the editor's workspace folder is one workspace. The client may pass
`initializationOptions.roots`, a list of folders relative to the workspace folder; each is then
analysed on its own, and a file belongs to the deepest root that contains it (a file under no root
is analysed with the others of its folder). The VS Code extension sends its `probata.roots` setting
here.

## 11. `spec:` marks

A file links itself to a rule, a part of a rule or a machine event with a mark in a comment:

```text
// spec: checkout/shipping-price
# spec: checkout/shipping-price/heavy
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

A reference must be `component/rule`, `component/rule/part`, where `part` is a case or an example
of the rule, or `component/Machine/event`, where `event` is an event of the machine whose
transitions all have the same guard. Anything else is a broken mark (`C003`). A mark on a rule does
not cite its parts: a test proves a case or a typed example only by naming it (§10, `validate`).

Marks are read from every file git tracks under the coverage root, except `.probata` files, files
larger than 4 MiB, and files containing a NUL byte.

## 12. Coverage

`probata coverage` answers two questions: which artifacts cite which rules, and how much code no
spec answers for (the **deletion test**: if this code were deleted, which spec would notice?).

It is deterministic: only files that `git ls-files` lists under the root count, and their paths are
taken relative to the root.

### Ownership

- A file is owned by a component when one of the component's `owns` matches it and none of its
  `owns not` does.
- A file can have one owner. A file owned by two components is `C002`.
- Every `owns` and `owns not` path must match at least one versioned file (`C001`, reported at the
  line that declares it).
- Every `exempt` path must match at least one versioned file (`C004`).
- A file both owned and exempt is `C005`: use `owns not` or drop the exemption.
- A rule's `watches` (§5) is not ownership: a watched file keeps its owner, or none. Every
  `watches` path must match at least one versioned file (`C010`, reported at its line).

### Evidence found by extensions

For every use of an extension fact in a rule (§5), each `evidence` pattern of the extension is
filled with the use's values: `{field}` becomes the field's value (a `Text` without its quotes),
and a field the use leaves out becomes `*`. Every versioned file the filled pattern matches is an
artifact of the rule, as if it held a mark on its line 0. A pattern that matches no file is `C007`,
reported at the line of the use: the evidence a rule claims must exist.

With `snapshot test: "RefundTests";` and the pattern `**/__Snapshots__/{test}/{name}.*.png`, every
versioned `tests/__Snapshots__/RefundTests/<name>.<n>.png` would cite `checkout/refund-window`; the
shop has none, so its use is `C007`.

Evidence an extension finds counts as the rule's evidence when the rule is judged (§5, §10), so a
judged rule needs no `evidence` line for it. A judged rule's own `evidence` path that matches a file
its extension facts already find is `C009`: drop the `evidence` line.

### The report

For every rule of every component:

- the artifacts (marks and extension evidence) that cite the rule or one of its parts;
- for each case and example, how many marks cite it directly (a mark on the rule does not count for
  its parts);
- the judgement, if any. A rule nobody cites is shown as `judged by <who>` when it is judged, and
  as `— no artifact cites it` otherwise.

For every machine, its events in order of first appearance, each with the number of marks that cite
it (`✓` when at least one does, `·` otherwise), under "Machines (transitions cited by event)".

For every readable text file that is not a spec (see §11 for what is skipped): its line count, its
owner, the valid references it cites, and its exemption reason. Non-exempt files fall into three
groups:

| Group | Meaning |
|---|---|
| cites a rule | The file holds at least one valid mark, or an extension found it as evidence, owned or not. |
| owned, no rule cited | A component owns it, but it cites no rule. |
| no spec at all | No owner and no mark. |

The text report prints, per group, the number of files and lines (and the file names for the last
two groups), and the share of lines in the last group, rounded to the nearest percent. Exempt files
are listed apart with their reason. Problems are printed last as
`<file>[:<line>]: error[<code>]: <message>` (or `warning[…]`). Binary files found as evidence count
for their rule, but not in the deletion test.

### JSON (`--json`)

```text
{
  "root": "examples/shop",
  "versioned_files": 8,                  // every file git tracks under the root
  "rules": [
    {
      "ref": "checkout/shipping-price",
      "cited_by": [ { "file": "src/checkout/shipping.rs", "line": 3, "ref": "checkout/shipping-price/heavy" } ],
      "parts": [ ["heavy", 2], ["free-over-50", 1] ],
      "judged_by": null                  // or "capture", "video", "agent", "person"
    }
  ],
  "machines": [
    { "ref": "checkout/Order", "events": [ ["pay", 1], ["ship", 0], ["deliver", 0], ["cancel", 0] ] }
  ],
  "files": [
    { "file": "src/checkout/shipping.rs", "lines": 12, "component": "checkout",
      "cites": ["checkout/shipping-price", "checkout/shipping-price/heavy", "checkout/shipping-price/free-over-50"],
      "exempt": null }
  ],
  "problems": [
    { "file": "tests/shipping_test.rs", "line": 9, "code": "C003", "message": "…", "severity": "error" }
  ]
}
```

A mark found by an extension has `"line": 0`. `cites` lists each reference once, in order of first
appearance. A problem's `severity` is `error` or `warning`; `line` is `0` in a problem that has no
line (`C002`, `C005`). `C001`, `C004`, `C007` and `C010` point at the spec file and line of the
declaration or use, with the spec path as given on the command line.

## 13. Views JSON (`probata.views/0`)

`probata view` prints one JSON object:

```text
{
  "schema": "probata.views/0",
  "components": [
    {
      "id": "checkout", "files": ["…/checkout.probata"],
      "owns": ["src/checkout/"], "owns_not": ["src/checkout/generated/"],
      "exempt": [ { "path": "src/checkout/generated/", "because": "generated from the API schema", "source": { … } } ],
      "depends": ["app", "testing"], "uses": ["testing/snapshot-testing"],
      "rules": 4, "machines": 1, "decisions": 1
    }
  ],
  "views": [ … ],
  "places": {
    "methods": { "unit": "test", "shots": "snapshot" },
    "components": { "cart": { "seen_in": "snapshot", "screens": ["cart", "checkout"] } },
    "rules": { "cart/the-total-includes-shipping": { "seen_in": "snapshot", "from": "component" } }
  }
}
```

`components` lists every component (sorted by ID), with its files, its `owns` and `owns not` paths,
its exemptions, the components it depends on, the extensions it uses (as written), and the number
of rules, machines and decisions. It is not filtered by `--ref`.

`views` holds, for each component in ID order: its glossary (if it has terms), its vocabulary (if it
has kinds), one state-machine view per machine, one decision view per decision, and for each rule
its rule view followed by its decision table (if it has cases). With `--against`, every component,
rule view, decision table row, example, state-machine edge and decision view carries a change mark,
and removed rules and decisions follow (§17). Every item that comes from a spec carries `source`:
`{ "file": "…", "line": N }`, so a client can go back to the text. Fields that are absent in the
spec are `null` (single values) or `[]` (lists).

### `glossary`

| Field | Value |
|---|---|
| `view` | `"glossary"` |
| `ref`, `component` | The component ID. |
| `terms` | `[{ "ref": "comp/term", "id", "says", "source" }]` |

### `vocabulary`

| Field | Value |
|---|---|
| `view` | `"vocabulary"` |
| `ref`, `component` | The component ID. |
| `kinds` | `[{ "ref": "comp/Kind", "id", "values": [..], "source" }]` |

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
| `trigger` | `{ "kind": "when" \| "while" \| "if", "text" }` or `null` |
| `does` | list of texts |
| `says`, `because` | text or `null` |
| `decides` | the kind as written (`"Verdict"`, `"app/Lang"`), or `null` |
| `cases` | list of case references, `comp/rule/case`, in order |
| `examples` | `[{ "ref": "comp/rule/example", "id", "given": [..], "on": text or null, "expect": [..], "source" }]`. Each binding is `{ "text" }` (prose) or `{ "name", "type", "value" }` (typed, value as written). |
| `judged` | `null`, or `{ "by", "evidence": [..], "criteria": [..], "matrix": [{ "kind", "values": [..] }], "expected_captures" }` |
| `type`, `properties` | A typed rule's type and its properties, name → value as written; `null` for a rule in the older form. |
| `source` | |

In `matrix`, `across Kind;` lists every value of the kind and `across Kind: a | b;` only the chosen
ones. `expected_captures` is the product of the number of values per dimension, or `null` when the
rule has no `across`.

### `decision`

| Field | Value |
|---|---|
| `view` | `"decision"` |
| `ref` | `comp/decision` |
| `id`, `component` | |
| `status` | `proposed`, `accepted`, `rejected` or `superseded` |
| `says`, `because` | texts |
| `considered` | list of texts |
| `superseded_by` | `comp/decision` or `null` |
| `rested_on_by` | the rules that rest on it, `comp/rule` |
| `source` | |

### `decision-table`

Emitted after the rule view of a rule that has cases. In a rule without `decides`, `decides`,
each row's `outcome` and `otherwise` are `null`: the cases are named conditions.

| Field | Value |
|---|---|
| `view` | `"decision-table"` |
| `ref` | `comp/rule` (the same as its rule view) |
| `rule`, `component` | |
| `decides` | the kind, as written |
| `order` | `"first-match"` |
| `columns` | `["case", "when", "verb", "exact"]` |
| `rows` | `[{ "ref": "comp/rule/case", "case", "when": { "kind", "text" }, "outcome": { "verb", "exact": text or null } or null, "source" }]` |
| `otherwise` | `{ "verb", "exact" }` or `null` |
| `source` | the rule's |

## 14. Ledger

`probata verify` and `probata judge` (§10) write what verified each test file and each judgement in
the repository, one small JSON file each, under `<root>/.probata/ledger/`. Commit the folder;
there is no database. `<root>/.probata/runs/` holds run logs and the reasoning of judgements
(`judgements.jsonl`), and is ignored by git.

```text
.probata/ledger/<component>/tests/<test file path, with / as __>.json
.probata/ledger/<component>/passes/<rule>.json        (a typed rule's runs, §5a)
.probata/ledger/<component>/adequate/<rule>.json
.probata/ledger/<component>/adequate/<Machine>/<event>.json
.probata/ledger/<component>/judged/<rule>.json
```

A test file that cites units of several components has a file under each of them.

```json
{ "format": 1, "passes": ["e081d66ac7a3a3bd03653cb6fdf03dee"] }
```

```json
{
  "format": 1,
  "entries": [
    {
      "fingerprint": "de93cafe5a25b0162fb2c8cf17a158b9",
      "verdict": "met",
      "evidence": ["blake3:9fafd6fe91f750989258917441e63e7c"]
    }
  ]
}
```

- `format` is `1`. A file with any other field, or that is not JSON, is not a ledger file: the
  commands that read it fail.
- `passes` holds the fingerprints at which the test file passed; `entries` the judgements, each
  with its fingerprint, `met` or `unmet`, and, for a judged rule, the hash of every evidence file it
  rested on (empty for an adequate judgement).
- Only fingerprints: no dates, no names, no free text. Who ran what, and when, is in the commit.
- Each file keeps the last 8 fingerprints, newest first. A new pass or judgement at a fingerprint
  already listed moves it to the front (a judgement replaces the earlier one).

### Fingerprints

Fingerprints are the first 32 hex digits of a BLAKE3 hash. A rule's meaning is hashed over its
model without source locations, so moving a rule, reformatting the file or editing a `#` comment
keeps it, and changing any of its texts, cases, examples, judgement, extension facts, `watches`
or `rests on` changes it. A rule with neither hashes as it did before those facts existed.
An event's meaning is hashed over its transitions (sources, target and guard). A file is hashed
over its bytes. Only files git tracks count.

- A **test file's fingerprint**, for one component, covers the test file; every versioned file the
  component owns (`owns` minus `owns not`); the meaning of every rule and event of that component
  the file cites; and every versioned file those rules `watch` (§5).
- An **adequate judgement's fingerprint** covers the unit's meaning, the meaning of every decision it
  rests on (its status, texts and replacement), and every test
  file that cites it.
- A **judged judgement's fingerprint** covers the rule's meaning and every file of its evidence
  (§10, `judge`).
- A **typed rule's pass** (§5a) covers the rule's meaning (its title, type and properties), every
  file its extension's `check` named in `inputs`, every versioned file its component owns, and every
  file it watches. Its **adequate judgement** covers its meaning, the decisions it rests on and
  those `inputs`.

Validation is therefore incremental: a change re-opens only the items whose fingerprint covers it.
A change to one component's code, tests or rules re-opens that component's items; every other item
stays valid. A change to the code re-opens the tests, not the adequate judgement; a change to a
test re-opens it and the adequate judgements of the units it cites; a change to a watched file
re-opens the tests that cite a rule watching it; a change to a decision re-opens the adequate
judgements of the rules that rest on it, not their tests.

### States

`probata status` gives every unit (rule or machine event) one state from its parts:

- Every test file that cites the unit and that a runner runs: **passed** when its current
  fingerprint is in `passes`; **not verified** when `passes` is empty (`f has not passed yet`);
  **stale** otherwise (`f passed before it, the code, the rule or a file it watches changed`).
- For a rule that is not judged, its cases and typed examples that no such file cites by name:
  **not verified**, `parts` (`no test cites <part>, …`).
- When such a file exists, the adequate judgement: the entry at its current fingerprint gives
  **passed** for `met` and **failed** for `unmet`; with no entry at that fingerprint it is **not
  verified** when the file is empty (`waiting for a validator to judge that its tests really check
  it`), **stale** otherwise (`its tests, its meaning or a decision it rests on changed since a
  validator judged them adequate`).
- A unit that is not judged, when files cite it but no runner runs any of them: **not verified**,
  `no runner` (`f cites it, but no extension this component uses runs it`).
- A judged rule: the same as the adequate judgement, with the judged judgement (`waiting for a
  validator to judge it (<judge>)`, `judged before the rule or its evidence changed`).
- A typed rule whose type an extension offers: **not verified** when no evidence cites it or when
  `check` reports a gap (`check`: `its evidence does not cover <properties>`); its pass as for a
  test file, named after the extension; and, when `check` leaves a property undecided, its adequate
  judgement as above.

| State | Mark | JSON |
|---|---|---|
| failed | `✗` | `failed` |
| stale | `⟳` | `stale` |
| not verified | `·` | `not-verified` |
| passed | `✓` | `passed` |

A unit takes the worst state of its parts, in the order of the table. A rule with no part (nothing
cites it and it is not judged) is not verified: `no test cites it and it is not judged`; an event
nothing cites, `no test cites this event`. So a rule proven by tests passes when a test cites each
of its cases and typed examples, every test file citing it passed at its current fingerprint and
its tests were judged adequate (`met`) at the current fingerprint; an event, the same without
parts; a judged rule passes when it is
judged `met` at its current fingerprint. `probata validate` lists the same parts as items (§10).

### Joining two versions

`probata merge-ledger`, registered with `probata register-merge-driver` (§10), joins two versions
of a ledger file when git merges branches:

- The result takes the newest fingerprint of each side in turn, ours first, then the next of each,
  and so on; each fingerprint once; at most 8.
- For judgements, when the same fingerprint was judged on both sides, `unmet` wins, and the
  evidence of both is kept.
- Joining a file with itself changes nothing, and the base version is not used.
- When either side is not a ledger file Probata can read, nothing is joined and git reports a
  conflict.

A merge done on GitHub does not run git merge drivers. Update pull request branches locally, or
re-run the join, so the ledger is joined rather than conflicted.

## 15. Diagnostics

Codes are stable, and each appears once below. `P` codes are errors from `check` (and block `view`,
`coverage`, `validate`, `verify`, `judge` and `status`), `W` codes are warnings, and `C` codes are problems found by
`coverage`.

### Errors (`P`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `P000` | cannot read: … | A spec file could not be read. |
| `P001` | unterminated string | A string has no closing `"` on its line. |
| `P002` | `}` without a matching `{` | A stray closing brace. |
| `P003` | fact without its closing `;` | A fact is not ended by `;` before the end of the file or before `}`. |
| `P004` | block `{` is never closed with `}` | A block runs to the end of the file. |
| `P010` | `kw` takes one quoted text / `owns` takes one path / `watches` takes one path / paths are relative… | A text fact without exactly one quoted string; an `owns`, `owns not` or `watches` without exactly one path; an `owns`, `owns not`, `exempt` or `watches` path that is absolute or has a `.` or `..` segment. |
| `P011` | `x` is not a valid … name / `v` is not a valid value of kind `K` / `v` cannot be a value of kind `K` | A component, term, rule, case, example, state, event, extension or extension fact that is not kebab-case; a kind or machine that is not a type name; a kind value that is not kebab-case or is `none`, `true` or `false`. |
| `P012` | expected `kw <id> { … }` | A `term`, `kind`, `rule`, `machine`, `extension`, `fact`, `case` or `example` without exactly one name and a block. |
| `P013` | a `term` only holds… / a `kind` lists one value per fact / a case holds a trigger and, in a rule that `decides`, one outcome / an example holds `given`, `on` and `expect` / `x` is not a rule fact / a rule fact starts with a keyword | A fact that does not belong in its block. In a rule, a fact with an unknown keyword that is not written like an extension fact. |
| `P014` | term `x` needs `says "…";` | A term without `says`. |
| `P015` | `v` is listed twice in kind `K` | A duplicate kind value (the repeat is ignored). |
| `P016` | unknown declaration `x` / a declaration starts with a keyword | A top-level statement that is not `depends on`, `uses`, `extension`, `owns`, `exempt`, `term`, `kind`, `rule` or `machine`. |
| `P017` | expected `exempt <path> because "…";` | An exemption without a reason or in another form. |
| `P018` | `shape` is not part of Probata | A `shape` declaration. Nothing checks a shape's fields; name the values a rule decides with a `kind`, and the exact ones in its examples. |
| `P020` | a file starts with `component <id>;` / empty file | The first statement is not `component <id>;`, or the file has no statements. |
| `P021` | one `component` per file, on its first line | A second `component` statement. |
| `P030` | only one trigger per rule or case | Two of `when`, `while`, `if` in one rule or case. |
| `P031` | an outcome is `verb;` or `verb "exact text";` / `otherwise` names an outcome | A malformed outcome in a case or in `otherwise`. |
| `P032` | one `says` / `because` / `decides` / `otherwise` per rule / one `on` per example | One of these facts repeated in a rule, or `on` repeated in an example. |
| `P033` | a `case` after `otherwise` never applies | A case written after `otherwise`. |
| `P034` | `x` is used twice in rule `r` | Two cases or examples with the same ID in one rule. |
| `P035` | case `x` has more than one outcome | A case with two outcomes. |
| `P036` | case `x` needs `when "…";` / case `x` needs an outcome, a K | A case without a trigger, or a case without an outcome in a rule that `decides`. |
| `P037` | rule `r` needs `does "…";` or `says "…";` | A rule with neither. |
| `P038` | `law` is not part of Probata | A `law` fact. No test could cite it: write it as its own rule (`says`, `because`) and cite that. |
| `P039` | rule `r` decides a K but has no case / every case of rule `r` decides `v` and no outcome carries exact text: these are conditions, not a decision / no outcome of rule `r` carries exact text … write one rule per outcome | `decides` with no case, or a decision table with no exact text in any outcome (§5, Cases). |
| `P040` | a typed `given`/`expect` needs a value / `given` takes `"prose"` or `name: Type = value` | A typed binding without `= value`, or a binding of another form. |
| `P041` | example `x` needs at least one `expect` | An example without `expect`. |
| `P042` | `x = w`: a bare word is a kind value, and its kind cannot be inferred / write `1GB` without a space / the type of `x` cannot be inferred from its value | An inferred binding `name = value` whose literal does not say its type (§5). |
| `P050` | expected `judged by capture;`, `video`, `agent` or `person` | A malformed or unknown judgement. |
| `P051` | `evidence` takes one path or glob | `evidence` without exactly one path. |
| `P052` | expected `across Kind;` or `across Kind: a \| b;` | A malformed `across`. |
| `P053` | expected `criteria { "…"; }` / each criterion is one quoted text | `criteria` not written as a block, or an item that is not one string. |
| `P054` | rule `r` is judged but has no `criteria` | A judged rule without criteria. |
| `P055` | rule `r` is judged by … but names no `evidence` | A rule judged by capture, video or agent without evidence. |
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
| `P080` | case `c` has an outcome, but rule `r` has no `decides <Kind>;` / rule `r` has `otherwise` but no `decides <Kind>;` | An outcome in a case, or `otherwise`, in a rule without `decides`. Without it a case is a named condition. |
| `P081` | `decides` names a kind | `decides` not followed by exactly one name. |
| `P082` | unknown kind `K` (known: …) | `decides` or `across` names a kind that does not exist. |
| `P083` | `v` is not a K (values) | An outcome verb (case or `otherwise`) that is not a value of the `decides` kind, or an `across` value that is not a value of its kind. |
| `P084` | `across K` is listed twice | Two `across` for the same kind in one rule. |
| `P085` | `T` is not a type / unknown type `T` | A malformed type, or one that names no built-in or kind. |
| `P086` | `name: T`: … / write `1GB` without a space / has a value that is not a literal or a list | A default, binding or extension field value that does not fit its type, or is not a literal. |
| `P087` | `across K` needs a capture per value, so an `evidence` path must say where each goes: `{K}` | A judged rule with `evidence` and an `across` whose `{K}` place no evidence path holds (§5, Judgement). |
| `P090` | expected `depends on <component>;` / a component does not depend on itself / `depends on c` is already declared | A malformed, self or repeated dependency. |
| `P091` | `c/Name` belongs to `c`: add `depends on c;` to `comp` | A citation of another component without `depends on` it. |
| `P092` | there is no component `c` (known: …) | `depends on` names no component. |
| `P093` | `[[r]]` names nothing declared in `comp` | A `[[reference]]` in a text that resolves to nothing. |
| `P094` | decision `d` needs `status …` / needs `says` and `because` / expected one `status proposed;`… / one `says` per decision / a decision holds `status`, `says`, `because`, `considered` and `superseded by` | A malformed decision (§4). |
| `P095` | decision `d` is superseded: name the decision that replaces it / decision `d` is accepted, not superseded / `superseded by x` names no decision / cannot be superseded by itself / `x` replaces `d` but is rejected itself / expected one `superseded by <decision>;` | A supersession that does not hold: a superseded decision must name a replacement that stands, and only a superseded one names one. |
| `P096` | expected `rests on <decision>;` / `rests on c/d` names no decision / `rests on d` is already declared | A malformed, unknown or repeated `rests on`. |
| `P097` | rule `r` rests on `c/d`, which is superseded: rest on `c/e` instead / … which is rejected | A rule resting on a decision that no longer stands. |
| `P100` | an extension holds `says`, `fact <name> { … }`, `evidence "…";` and a `runner` with its settings / a fact field is `name: Type;` / `x` is a core fact of rules / fact `x` is declared twice / evidence `p` uses `{f}`, which no fact has / `evidence` in an extension is one quoted pattern | A malformed extension. |
| `P101` | `x` is not a rule fact here: … / `x` is declared by several extensions used here | A rule states a fact no used extension declares, or one several declare. |
| `P102` | `x` has no field `f` / `f` is given twice / `x` needs `f: T` | An extension fact with an unknown, repeated or missing field. |
| `P103` | expected `uses <extension>;` or `uses <component>/<extension>;` / `uses e` is already declared / there is no extension `e` (known: …) | A malformed, repeated or unknown `uses`. |
| `P110` | a typed rule is `rule "Title": type { name: value … }` / a property is `name: value` / `p:` needs a value / `p` has a value that is not "text", a number, true or false, a name, or a list / a component block holds `owns`, `owns not`, `exempt` and `depends on` / a rule holds `name: value` entries, not blocks / needs a title with letters or digits | A malformed typed rule, property, value or component block, or a block written in a rule (§5a). |
| `P111` | unknown rule type `t` (known: …) | A typed rule whose type is neither built in nor offered by a declared extension. |
| `P112` | a `t` rule has no property `p` (it has …) | A property its type does not have. |
| `P113` | a `t` rule needs `p: T`: … | A required property is missing. |
| `P114` | `p` is T, and a text was written | A value of the wrong type. |
| `P115` | `v` is not a value of `p` (a, b) | A name that is not a member of the property's `enum{…}`. |
| `P116` | `p` is given twice in rule `r` | A property given twice. |
| `P117` | an extension is declared as `extension <name> "<path>"` / not a valid extension name / an extension's path is relative to the root / extension `e` is already declared / `adequate` of extension `e` can only be `required` / extension `e` offers type `t`, which … already offers | A malformed or repeated extension declaration, an `adequate` setting other than `required`, or two that offer the same type (§4). |
| `P118` | extension `e` (path) cannot describe its types: … / … `T` is not a property type … | Its `describe` failed: it did not start, timed out, exited non-zero, or answered with something that is not a valid `probata.extension/1` response, such as a property type the core does not have (`Url`, `example{…}`). |
| `P119` | invalid method declaration or verification list | Methods need unique kebab-case names, then optionally `uses <package>/<capability>` and `sees <place>` (`manual` takes neither). Each verify list names one or more distinct declared methods. |
| `P125` | ADR changed or removed since the baseline | Preserve the earlier record and append a successor with supersedes. |
| `P130` | rule `r` needs a place because component `c` has screens | A method rule of a component with `screens` and no place of its own or of its component (§1). |
| `P131` | `x` is not a place / … already says where it is seen / `x` is not a screen id / screen `s` is listed twice / expected `screens [id, …]` / rule `r` has no methods, so nothing proves it anywhere | A malformed place or screen list, or a place on a rule that only groups others (§1). |
| `P132` | rule `r` is seen in `p`, but its methods look lower (…) / a judgement by `j` looks at `test` | Every method of the rule sees below its place, or an agent or person judges a rule seen above `test`: add a method that sees it, or judge it by capture or video (§1). |
| `P104` | expected `runner bazel;` or `runner mav;`, once per extension / `k` configures a runner: declare `runner …;` first / `command` is the program and its leading arguments, each quoted / `runs` is one quoted glob / `param <name> "program" "arg"…;` gives a mav flow parameter the output of a command / `timeout` is a duration / extension `e` has a runner but no `runs "…";` | A malformed runner (§4). |

### Warnings (`W`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `W101` | rule `r` has both `does` and `says` | `says` is for rules that are a statement, not an action. |
| `W102` | rule `r` has cases but no `otherwise` | A rule that `decides` has cases but no `otherwise`: what happens when no case matches is unspecified. |
| `W103` | rule `r` has evidence or criteria but no `judged by` | Nothing will judge them (also raised by `across` alone). |
| `W104` | state `s` of `M` cannot be reached from an initial state | Unreachable state. |
| `W105` | state `s` of `M` has no way out and is not final | A dead end not marked `!`. |
| `W106` | `depends on c` is never used | A dependency nothing in the component cites. |
| `W107` | term `t` is cited by no `[[t]]` | A term no text cites: say where it applies, or drop it. |
| `W108` | kind `K` is used by nothing / kind `K`: no rule decides `v` | A kind no rule decides and no example, extension fact or `across` takes; or, for a kind used only by `decides`, a value no case or `otherwise` decides. |
| `W109` | decision `d` is proposed but no rule rests on it | A decision that stands and that no rule rests on and no text cites. |

### Coverage problems (`C`)

| Code | Message (abridged) | Meaning |
|---|---|---|
| `C001` | `owns p` / `owns not p` of `comp` matches no versioned file | An `owns` or `owns not` path matches nothing git tracks under the root. Error. |
| `C002` | owned by both `a` and `b` | A file matched by two components. Error. |
| `C003` | `ref` is not a reference / there is no component / has no rule / has no case or example / has no machine / has no event / event `e` has n transitions with different guards | A broken `spec:` mark. Error. |
| `C004` | `exempt p` matches no versioned file | An exemption that matches nothing. Error. |
| `C005` | owned by `comp` and exempt at once | A file both owned and exempt. Error. |
| `C007` | `fact` in `comp/rule` expects evidence at `pattern`, and no versioned file matches | An extension fact whose evidence is missing. Error. |
| `C008` | `spec: x` has `c`, which no reference has | A mark with characters no reference has; it is not read. Warning. |
| `C009` | `evidence p` in `comp/rule` names f, which its extension fact already finds | A judged rule's own `evidence` repeats a file its extension facts find; that evidence already counts. Error. |
| `C010` | `watches p` in `comp/rule` matches no versioned file | A rule watches a path that matches nothing git tracks under the root, so the tests citing it would rest on nothing. Error. |
| `C011` | Invalid implementation link | A production annotation must name a declared component or rule. |

Positions: syntax and structure errors carry the exact line and column. `P070`, the dependency and
reference checks (`P090`–`P093`), the decision checks of `P095` that need the whole model,
`P096` and `P097` (at the line of the `rests on`), `W109` (at the decision's first line), the extension use checks (`P101`–`P103`), the type checks
(`P082`–`P087`), the unused checks `W107` and `W108`, and the machine checks `P066`–`P068`, `W104` and `W105` point at column 1 of the
line involved (for `W104` and `W105`, the machine's first line).

## 16. Graph JSON (`probata.graph/0`)

`probata graph` (§10) prints one JSON object. It is the specs as one graph, for clients that draw
them at several zoom levels (an overview per component, a short explanation per rule, full detail on
demand) instead of as text: components, rules and their parts, the decisions rules rest on, machine
events, the tests that cite them and the runners that run those tests, with every state.

```text
{
  "schema": "probata.graph/0",
  "components": [
    { "id": "checkout", "depends": ["app", "testing"], "uses": ["testing/snapshot-testing", "testing/bazel-tests"],
      "owns": ["src/checkout/"], "owns_not": ["src/checkout/generated/"],
      "exempt": [ { "path": "BUILD.bazel", "because": "build configuration" } ],
      "source": { "file": "examples/shop/specs/checkout.probata", "line": 1 } }
  ],
  "rules": [
    {
      "ref": "checkout/refund-window",
      "component": "checkout",
      "title": "let the buyer ask for a refund within 48 hours of delivery",
      "trigger": null,                               // or { "kind": "when" | "while" | "if", "text" }
      "does": ["let the buyer ask for a refund within 48 hours of delivery"],
      "says": null,
      "because": "after that the payment has reached the seller",
      "decides": null, "otherwise": null, "judged": null, "facts": [ { "name": "snapshot", "args": [ … ] } ],
      "rests_on": [],
      "watches": [],
      "parts": [],
      "source": { "file": "examples/shop/specs/checkout.probata", "line": 48 },
      "tests": [],
      "state": "not-verified",                       // passed, failed, stale, not-verified, or null
      "why": "no test cites it and it is not judged"
    }
  ],
  "decisions": [
    { "ref": "checkout/hold-payments", "component": "checkout", "status": "accepted",
      "says": "…", "because": "…", "considered": ["…"], "superseded_by": null,
      "rested_on_by": ["checkout/buyer-completes-purchase", "checkout/refund-window"], "source": { … } }
  ],
  "machines": [
    { "ref": "checkout/Order", "component": "checkout", "id": "Order",
      "states": [ { "id": "placed", "initial": true, "final": false }, … ], "source": { … } }
  ],
  "events": [
    { "ref": "checkout/Order/pay", "component": "checkout", "machine": "Order", "event": "pay",
      "transitions": [ { "from": ["placed"], "to": "paid", "guard": null } ],
      "tests": ["tests/order_test.rs"], "state": "not-verified", "why": "…" }
  ],
  "tests": [
    { "file": "tests/order_test.rs", "runner": "bazel", "state": "missing", "cites": ["checkout/Order/pay"] }
  ],
  "places": { … }
}
```

| Field | Value |
|---|---|
| `components` | Every component, sorted by ID: the components it depends on, the extensions it uses, its `owns`, `owns not` and `exempt` paths, and where it is first declared (`source`, or `null`). |
| `rules[].type`, `properties` | A typed rule's type and its properties (name → value as written; `null` for a rule in the older form). |
| `rules[].decides`, `otherwise`, `judged`, `facts` | As in the model: the kind as written; `{ "verb", "exact" }`; `{ "by", "evidence", "across": [{ "kind", "values" }], "criteria" }`; `[{ "name", "args": [{ "name", "value" }] }]`. `null` or `[]` when absent. |
| `rules[].rests_on` | The decisions the rule rests on, `component/decision`; their status is in `decisions`. |
| `machines` | Every machine with its states (`initial`, `final`), for drawing it; its events are in `events`. |
| `decisions` | Every decision: its status, texts, alternatives considered, replacement, and the rules that rest on it. |
| `rules[].title` | What a reader sees first: the rule's `says`, else its first `does`, else its trigger's text, else its ID. |
| `rules[].watches` | The rule's `watches` paths, as written. |
| `rules[].parts` | Its cases (`kind: "case"`, titled by their trigger, with their `trigger` and `outcome`) and examples (`kind: "example"`, titled by their `on`, else their first prose `expect`, else their ID, with their `given`, `on` and `expect`), in order. |
| `rules[].tests`, `events[].tests` | The test files that cite the unit or one of its parts. A test is a file a runner runs, or a file with a mark that no component owns and no extension found as evidence; production code that carries a mark is not listed. |
| `state`, `why` | As `probata status --json` gives them (§10, §14). |
| `tests[]` | Every test file: its `runner` (`bazel`, `mav`, or `null` when no extension runs it), its `state` as `validate` sees it (`valid`, `missing`, `stale`, or `null` without a runner), and the units it `cites` (`component/rule`, `component/Machine/event`). |

When the root is not inside a git repository, every `state` and `why` is `null` and `tests` lists
nothing. Every rule and event appears once, in model order; absent single values are `null`, absent
lists `[]`.

## 17. Change marks (`--against`)

A change to the specs is read over a baseline: `probata view --against <git-rev>` and `probata graph
--against <git-rev>` read the `.probata` files under the same spec paths at that revision (with
`git ls-tree` and `git show <rev>:<path>` from the current directory; nothing is checked out) and
mark every item of their output against them. A client then draws each spec and decision as a sheet
with its mark, folds what did not change, and shows what each changed item held before.

| Mark | Meaning |
|---|---|
| `"change": "new"` | The baseline has no item with this reference. |
| `"change": "changed"` | Its meaning differs. `"was"` holds the previous value of exactly the fields that changed, as the model holds them (`null` for a field the item lacked). |
| `"change": "removed"` | The baseline had it and the working tree does not. It is kept, with its old content. |
| `"change": "unchanged"` | Same meaning. |

Items are compared by meaning (§14), never by layout: moving a rule, reformatting it or editing a
comment leaves it `unchanged`.

| Item | Compared over | Marked in |
|---|---|---|
| component | `depends`, `uses`, `owns`, `owns_not`, `exempt` | `components[]` of both outputs |
| rule | its meaning: `trigger`, `does`, `says`, `because`, `decides`, `cases`, `otherwise`, `examples`, `judged`, `facts`, `watches`, `rests_on`; a typed rule's `title`, `type` and `props` | `rules[]` (graph); the `rule` view and its `decision-table` (views) |
| case, example | a case's `trigger` and `outcome`; an example's `given`, `on` and `expect` | `rules[].parts[]` (graph); `decision-table` rows and `rule` view examples (views) |
| event | its `transitions` | `events[]` (graph); each edge of the `state-machine` view |
| decision | `status`, `says`, `because`, `considered`, `superseded_by` | `decisions[]` (graph); the `decision` view (views) |

A removed rule or decision keeps its old content (in the graph, with `tests` empty and `state` and
`why` `null`); a removed part follows the current parts of its rule; a removed event comes back as
its old edges. Both outputs gain a top-level `against`:

```text
"against": {
  "rev": "HEAD~1",
  "counts": {
    "components": { "new": 0, "changed": 0, "removed": 0, "unchanged": 3 },
    "rules":      { "new": 0, "changed": 1, "removed": 0, "unchanged": 4 },
    "parts":      { … }, "events": { … }, "decisions": { … }
  },
  "reopens": {
    "tests": ["tests/shipping_test.rs"],
    "judgements": [ { "ref": "checkout/shipping-price", "kind": "adequate" } ]
  }
}
```

`reopens` says what the change opens again in validation, in the working tree (§14): for each rule
that is new or changed, the test files a runner runs that cite it, its adequate judgement (when it
has tests) and its judged judgement; for each event new or changed, its
tests and adequate judgement; for each decision new, changed or removed, the adequate judgement of
every rule that rests on it. Without a git repository at the root, it is empty.

The specs at the revision may have errors: they are compared as far as they can be read, with a
note on stderr. A revision git does not know exits `2`.
