<!-- spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/explain-what-a-file-belongs-to -->

# `probata context` and `probata.context/0`

Status: **normative** for schema `probata.context/0`. The key words MUST, SHOULD and MAY are used as
in RFC 2119.

`probata context` answers one question before anyone works on some code: **which rules apply here,
how each is proven, where it stands, which conventions they follow, and what a change would reopen.** It is meant for integrators:
an agent's tool, an editor panel, a CI comment, a review bot. Probata installs no hooks and calls no
agent. Integration is the integrator's: run the command, read the JSON, show or use what it says.

## Command

```text
probata context [specs…] [--root dir] (<path>… | --component <id> | --rule <component/rule> | --changed [<base-rev>]) [--json]
```

Exactly one scope:

| Scope | What is in scope |
|---|---|
| `<path>…` | Files or folders, relative to `--root` (or to the working directory when they are not found under it). A folder stands for the files that count under it. In scope: the component named by the file's `implements:` marks, the rules those marks and its `spec:` marks name, and every component declared in it when it is a spec file. |
| `--component <id>` | That component. |
| `--rule <component/rule>` | That rule alone, in its component: the rule, the decisions it rests on and the conventions that apply to it. An unknown rule is an error (exit `1`). |
| `--changed [<base-rev>]` | The files changed in the working tree and since the merge-base of `HEAD` with `<base-rev>` (default: the upstream, else `main`), treated as `<path>…`. One `git diff --merge-base` call; two when there is no upstream. Untracked files are not listed: `git add -N` them to include them. |

Specs are the spec files given as arguments (`.feature`, `probata.toml`, `<name>.toml`, `adr/*.md`), and the folders given with `--specs <dir>`
(repeatable); by default every spec under `--root` (default `.`). The unit of context is the
**component**: a rule speaks of a component's behaviour, never of one file.

Without `--json` it prints text for a person or an agent (see [Text](#text)); with `--json`, one JSON
object, described below. Exit `0` when the context was printed, `1` when a spec has an error or a
ledger file cannot be read, `2` for a usage error, a file under the root that cannot be read, `--changed` outside git, or a
revision git does not know.

Cost: it grows with the components in scope, not with the repository. The specs are read once;
states come from the same code as `probata status`, for the rules listed only. The root is walked once and each file that counts is read once to find its `spec:` marks. Then only the fingerprints of the components in scope are computed, so only the files they hash are read, each once. What a change reopens is computed without touching any file or running anything. `PROBATA_TIMING=1`
prints the time of each phase on stderr.

## What reopens

A pass or a judgement holds at a fingerprint (reference §14). A fingerprint hashes some files: the
passes of a component share one, which hashes its test files, the files that `implements:` it or one of its rules, its runners and their inputs, and the boundary and contract of the components it `depends on`; a composition judgement hashes the contracts of a parent
and its direct children, and the components its own depends on, which `context` does not report. `context` computes each fingerprint once while noting the
files it hashes, and reports every item whose fingerprint hashes one of the given files: a change
to that file would make that item stale. Nothing is modified to find out.

## JSON

Field order inside objects is not significant. Arrays are ordered as stated. Every field listed is
always present (`null` where stated); integrators MUST ignore fields they do not know.

```json
{
  "schema": "probata.context/0",
  "root": "examples/shop",
  "git": true,
  "scope": { "by": "paths", "component": null, "rule": null, "base": null, "files": ["src/checkout/shipping.rs"] },
  "files": [
    { "file": "src/checkout/shipping.rs", "owner": "checkout", "implemented_by": ["checkout"], "cites": ["checkout/shipping-price"],
      "spec_of": [], "covered": true }
  ],
  "uncovered": [],
  "components": [
    {
      "id": "checkout",
      "in_scope_by": ["implements", "cites", "reopens"],
      "complete": true,
      "source": { "file": "examples/shop/specs/checkout.feature", "line": 1 },
      "rules": [
        {
          "ref": "checkout/shipping-price/heavy-parcels",
          "id": "heavy-parcels",
          "title": "Heavy parcels",
          "type": "unit",
          "properties": { "when": "the parcel weighs more than 30 kg", "then": "shipping costs 12 €" },
          "examples": [],
          "rests_on": [],
          "proof": { "evidence": ["tests/shipping_test.rs"], "by": ["shipping_test.rs"] },
          "state": "not-verified",
          "why": "shipping_test.rs has not passed yet",
          "source": { "file": "examples/shop/specs/checkout.feature", "line": 20 },
          "conventions": []
        }
      ],
      "decisions": [],
      "depends_on": [],
      "reopens": [
        { "kind": "run", "subject": "checkout/shipping-price/heavy-parcels[bazel]", "rules": ["checkout/shipping-price/heavy-parcels"],
          "state": "not-verified", "because": ["src/checkout/shipping.rs"] }
      ],
      "conventions": [
        { "ref": "checkout/tests-of-a-held-payment-give-the-time", "title": "Tests of a held payment give the time",
          "applies_to": "checkout/hold-payments",
          "properties": { "when": "a test proves a rule that rests on holding the buyer's payment",
                          "then": "it gives the time as a value and never reads the system clock", "applies to": ["hold-payments"] },
          "methods": ["lint"], "source": { "file": "examples/shop/specs/checkout.feature", "line": 29 }, "state": "passed",
          "subjects": [ { "ref": "checkout/buyer-completes-purchase", "title": "Buyer completes purchase", "state": "passed" },
                        { "ref": "checkout/refund-window", "title": "Refund window", "state": "passed" } ] }
      ]
    }
  ]
}
```

### Top level

| Field | Type | Meaning |
|---|---|---|
| `schema` | string | `"probata.context/0"`. |
| `root` | string | `--root` as given. Every path below is relative to it. |
| `scope.by` | `"paths"` \| `"component"` \| `"rule"` \| `"changed"` | The scope asked for. |
| `scope.component` | string \| null | With `component`, and with `rule` the rule's component. |
| `scope.rule` | string \| null | With `rule`: the rule asked for. |
| `scope.base` | string \| null | With `changed`: the revision compared with (`@{upstream}`, `main` or the one given). |
| `scope.files` | [string] | The files asked about, folders expanded, sorted. Empty with `component`. |
| `files` | [File] | One per entry of `scope.files`, sorted by `file`. |
| `uncovered` | [string] | The files with no link to any spec (`covered: false`), sorted: *no spec covers this file*. |
| `components` | [Component] | The components in scope, sorted by `id`. |

### File

| Field | Type | Meaning |
|---|---|---|
| `file` | string | The path. |
| `owner` | string \| null | The component named by its `implements:` marks. |
| `implemented_by` | [string] | What its `implements:` marks name (`component` or `component/rule`), sorted. |
| `cites` | [string] | What its `spec:` and `implements:` marks cite, exactly, sorted. |
| `spec_of` | [string] | When it is a spec file: the components it declares. |
| `covered` | bool | Whether any of the above holds. |

### Component

| Field | Type | Meaning |
|---|---|---|
| `id` | string | |
| `in_scope_by` | [string] | Why it is here, in this order: `component`, `rule`, `implements`, `spec`, `implements-rule`, `cites`, `reopens`. |
| `complete` | bool | `true` when it is in scope by `component`, `implements` or `spec`: `rules` holds all its rules. Otherwise `rules` holds only the rules the files touch (implements-rule, cite or reopen). |
| `source` | {file, line} \| null | Where it is declared. |
| `rules` | [Rule] | In spec order. |
| `decisions` | [{ref, status, title}] | The decisions the listed rules rest on, in first-cited order; `status` and `title` are `null` when the reference is unknown. |
| `depends_on` | [{component, rules: [{ref, title}]}] | The components it `depends on`, in declared order, with their rules' titles only: the contracts it may rely on. |
| `reopens` | [Reopen] \| null | With `paths` or `changed`: what a change to the given files reopens in this component. `null` with `component` and `rule`. |
| `conventions` | [Convention] | The conventions this component owns among its listed rules, in spec order, each with `subjects`: the rules it is checked on. |

### Rule

| Field | Type | Meaning |
|---|---|---|
| `ref`, `id`, `title` | string | `title` is the rule's title. |
| `type` | string | How it is proven: what runs its tests and its judgments, joined with ` + ` (`bazel + manual`), or `children` for a parent that lists none. |
| `properties` | object | Its properties as written, without `verify` and `examples`: `when` and `then`. |
| `examples` | [string] | Example texts, if any. |
| `rests_on` | [string] | As written. |
| `proof.evidence` | [string] | The files that count and cite the rule, sorted. |
| `documents` | [string] | The Markdown documents, or their sections (`docs/design.md#States > Closing`), whose `spec:` marks name the rule, sorted. They prove nothing; the judgments of the rule rest on them. |
| `proof.by` | [string] \| null | What `status` weighed: test file names, `composition`, child rules. |
| `state` | `"passed"` \| `"failed"` \| `"stale"` \| `"not-verified"` \| null | As `probata status` computes it. |
| `why` | string \| null | Why it is not passed. |
| `source` | {file, line} | |
| `conventions` | [Convention] | The conventions that apply to the rule (it rests on the ADR each applies to), in model order, each with `state`: the worst state of its checks on this rule. Empty for a rule that follows none. |

### Convention

A rule that says `Applies to: <adr>` (reference §5, *Conventions*): a rule written once for every
rule that rests on that ADR. An agent reads them as the general norms a rule must follow, reached
from the rule it is about to implement, never from a file.

| Field | Type | Meaning |
|---|---|---|
| `ref`, `title` | string | The convention. |
| `applies_to` | string | The ADR it applies to, `component/adr`. |
| `properties` | object | Its properties as written, without `verify` and `examples`: its `when` and `then`, the text of the norm. |
| `methods` | [string] | What checks it: the runner and the judgments. |
| `state` | same values as `Rule.state` | In a `Rule`: the worst state of its checks on that rule. In a `Component`: the convention's state, as `status` gives it. |
| `source` | {file, line} | |
| `subjects` | [{ref, title, state}] | In a `Component` only: every rule it is checked on, in model order, with the worst state of its checks on that rule. Empty when no rule rests on its ADR: it cannot pass. |

### Reopen

| Field | Type | Meaning |
|---|---|---|
| `kind` | `"run"` | A test's pass. Earlier versions also gave `"adequate"`, for an adequate judgement, which is now made on demand and never recorded; integrators MUST ignore a kind they do not know. |
| `subject` | string | The check (`component/rule[runner]`, or `component/rule[runner]@component/rule` for a convention's check on a rule). |
| `rules` | [string] | The rules it proves: for a convention's check, the convention and the rule it is on. A change to that rule's tests or code reopens the check in the convention's component. |
| `state` | same values as `Rule.state` | Its state now, before the change. |
| `because` | [string] | Which given files its fingerprint hashes, sorted. |

Sorted by `subject`.

### Stability

Within `probata.context/0`, fields are only added, never removed, renamed or retyped, and the
meaning of a value never changes. A change that breaks any of that is `probata.context/1`.
Integrators SHOULD check `schema` and MUST ignore unknown fields.

## Text

```text
checkout
  Heavy parcels
    bazel · shipping_test.rs · not verified — shipping_test.rs has not passed yet
    when: the parcel weighs more than 30 kg
    then: shipping costs 12 €
  if you change src/checkout/shipping.rs:
    "Heavy parcels" [bazel] would run again (not verified today)
```

Per component: the rule titles first, each with `type · evidence · state` on one line and its key
properties below, a `cited in <documents>` line when some document cites it, and one `follows "<convention>" (<ref>, <methods>): <then> · <state>` line per
convention that applies to it; then one `convention "<title>" applies to <adr>: <subject> (<state>), …`
line per convention it owns; then `depends on <component>: <rule titles>`, `rests on <decision> (<status>):
<title>`, and one `if you change <files>:` block per set of causes. In it, one line per reopen:
`<rule> [<runner>] would run again`, each with where the
item stands before the change: `passes today`, `fails today`, `stale already` or `not verified today`
(the reopen's `state`; the JSON is unchanged). Then one line per uncovered file.
The text is for reading; its layout is not part of the protocol. Parse the JSON.

## Integrating

- **An agent's tool.** Before editing files, call `probata context --json <files>` and put the
  rules (titles, properties, state) in the agent's context; after editing, `probata context
  --changed --json` says what to rerun (`reopens`) and which files no spec covers. A tool wrapper
  is a few lines; Probata does not install one.
- **An editor panel.** On opening a file, show its component's rules and their states; on save,
  show `reopens` for that file.
- **A CI comment.** On a pull request, `probata context --changed origin/main --json` and comment
  the rules touched, their states and what must be rerun (`probata validate`) or judged again
  (`probata judge`).

The command never runs tests or writes the ledger.
