# `probata context` and `probata.context/0`

Status: **normative** for schema `probata.context/0`. The key words MUST, SHOULD and MAY are used as
in RFC 2119.

`probata context` answers one question before anyone works on some code: **which rules apply here,
how each is proven, where it stands, and what a change would reopen.** It is meant for integrators:
an agent's tool, an editor panel, a CI comment, a review bot. Probata installs no hooks and calls no
agent. Integration is the integrator's: run the command, read the JSON, show or use what it says.

## Command

```text
probata context [specs…] [--root dir] (<path>… | --component <id> | --changed [<base-rev>]) [--json]
```

Exactly one scope:

| Scope | What is in scope |
|---|---|
| `<path>…` | Files or folders, relative to `--root` (or to the working directory when they are not found under it). A folder stands for the versioned files under it. In scope: the component that **owns** each file (`owns`, minus `owns not`), the rules whose `scope` matches it, the rules a file **cites** (`spec:` and `implements:` marks), and every component declared in it when it is a spec file. |
| `--component <id>` | That component. |
| `--changed [<base-rev>]` | The files changed in the working tree and since the merge-base of `HEAD` with `<base-rev>` (default: the upstream, else `main`), treated as `<path>…`. One `git diff --merge-base` call; two when there is no upstream. Untracked files are not listed: `git add -N` them to include them. |

Specs are the `.probata` files given as arguments, and the folders given with `--specs <dir>`
(repeatable); by default every spec under `--root` (default `.`). The unit of context is the
**component**: a rule speaks of a component's behaviour, never of one file.

Without `--json` it prints text for a person or an agent (see [Text](#text)); with `--json`, one JSON
object, described below. Exit `0` when the context was printed, `1` when a spec has an error or a
ledger file cannot be read, `2` for a usage error, `--changed` outside git, or a revision git does
not know.

Cost: it grows with the components in scope, not with the repository. The specs are read once;
states come from the same code as `probata status`, for the rules listed only. Three git calls, run
at once, list the versioned files with their blob ids (`git ls-files -s`) and the ones that differ
from the index (`git diff-files`). Which `spec:` marks a file holds depends only on its content, so
it is kept per blob id in a cache in the git directory (`<git-common-dir>/probata/marks-1`, shared
by every worktree, never committed, rebuilt when missing or unreadable): a file is read only when
the cache does not know its blob, when it differs from the index, or when it is a link. The first
run on a repository, or after a pull that brings many new blobs, asks one `git grep -l spec:`
which of them can hold a mark. Then only the fingerprints of the components in scope are computed,
so only the files they hash are read, each once. What a change reopens is computed without touching
any versioned file or running anything.

On a repository of 30,000 versioned files (6 components owning 900 files each), the context of one
file takes about 0.25 s; the first run, which fills the cache, about 1.9 s. `PROBATA_TIMING=1`
prints the time of each phase on stderr.

## What reopens

A pass or a judgement holds at a fingerprint (reference §14). A fingerprint hashes some files: a
method's pass hashes the tests that cite the rule for that method, the component's code, the files
in the rule's `scope`, the runner and its inputs; an adequate judgement hashes the tests that cite
the rule and the selection of runners; a composition judgement hashes the contracts of a parent
and its direct children. `context` computes each fingerprint once while noting the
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
  "scope": { "by": "paths", "component": null, "base": null, "files": ["src/checkout/shipping.rs"] },
  "files": [
    { "file": "src/checkout/shipping.rs", "owner": "checkout", "scoped_by": [], "cites": ["checkout/shipping-price"],
      "spec_of": [], "covered": true }
  ],
  "uncovered": [],
  "components": [
    {
      "id": "checkout",
      "in_scope_by": ["owns", "cites", "reopens"],
      "complete": true,
      "owns": ["src/checkout/"],
      "owns_not": ["src/checkout/generated/"],
      "source": { "file": "examples/shop/specs/checkout.probata", "line": 1 },
      "rules": [
        {
          "ref": "checkout/shipping-price/heavy-parcels",
          "id": "heavy-parcels",
          "title": "Heavy parcels",
          "type": "unit",
          "properties": { "when": "the parcel weighs more than 30 kg", "then": "shipping costs 12 €" },
          "examples": [],
          "rests_on": [],
          "proof": { "evidence": ["tests/shipping_test.rs"], "by": ["shipping_test.rs", "adequate"] },
          "state": "not-verified",
          "why": "shipping_test.rs has not passed yet",
          "source": { "file": "examples/shop/specs/checkout.probata", "line": 24 }
        }
      ],
      "decisions": [],
      "depends_on": [],
      "reopens": [
        { "kind": "run", "subject": "checkout/shipping-price/heavy-parcels[unit]", "rules": ["checkout/shipping-price/heavy-parcels"],
          "state": "not-verified", "because": ["src/checkout/shipping.rs"] }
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
| `git` | bool | Whether the root is in a git repository. When `false`, every `state`, `why`, `proof.evidence`, `proof.by` and `reopens` is `null`. |
| `scope.by` | `"paths"` \| `"component"` \| `"changed"` | The scope asked for. |
| `scope.component` | string \| null | With `component`. |
| `scope.base` | string \| null | With `changed`: the revision compared with (`@{upstream}`, `main` or the one given). |
| `scope.files` | [string] | The files asked about, folders expanded, sorted. Empty with `component`. |
| `files` | [File] | One per entry of `scope.files`, sorted by `file`. |
| `uncovered` | [string] | The files with no link to any spec (`covered: false`), sorted: *no spec covers this file*. |
| `components` | [Component] | The components in scope, sorted by `id`. |

### File

| Field | Type | Meaning |
|---|---|---|
| `file` | string | The path. |
| `owner` | string \| null | The component that owns it. |
| `scoped_by` | [string] | Rules (`component/rule`) whose `scope` matches it, in spec order. |
| `cites` | [string] | What its `spec:` and `implements:` marks cite, exactly, sorted. |
| `spec_of` | [string] | When it is a spec file: the components it declares. |
| `covered` | bool | Whether any of the above holds. |

### Component

| Field | Type | Meaning |
|---|---|---|
| `id` | string | |
| `in_scope_by` | [string] | Why it is here, in this order: `component`, `owns`, `spec`, `scope`, `cites`, `reopens`. |
| `complete` | bool | `true` when it is in scope by `component`, `owns` or `spec`: `rules` holds all its rules. Otherwise `rules` holds only the rules the files touch (scope, cite or reopen). |
| `owns`, `owns_not` | [string] | Its ownership paths, as written. |
| `source` | {file, line} \| null | Where it is declared. |
| `rules` | [Rule] | In spec order. |
| `decisions` | [{ref, status, title}] | The decisions the listed rules rest on, in first-cited order; `status` and `title` are `null` when the reference is unknown. |
| `depends_on` | [{component, rules: [{ref, title}]}] | The components it `depends on`, in declared order, with their rules' titles only: the contracts it may rely on. |
| `reopens` | [Reopen] \| null | With `paths` or `changed`: what a change to the given files reopens in this component. `null` with `component`. |

### Rule

| Field | Type | Meaning |
|---|---|---|
| `ref`, `id`, `title` | string | `title` is the rule's title. |
| `type` | string | How it is proven: the methods it requires joined with ` + ` (`unit + manual`), or `children` for a parent that lists none. |
| `properties` | object | Its properties as written, without `verify` and `examples`: `when` and `then`. |
| `examples` | [string] | Example texts, if any. |
| `rests_on` | [string] | As written. |
| `proof.evidence` | [string] \| null | The versioned files that cite the rule, sorted. |
| `proof.by` | [string] \| null | What `status` weighed: test file names, `adequate`, `composition`, child rules. |
| `state` | `"passed"` \| `"failed"` \| `"stale"` \| `"not-verified"` \| null | As `probata status` computes it. |
| `why` | string \| null | Why it is not passed. |
| `source` | {file, line} | |

### Reopen

| Field | Type | Meaning |
|---|---|---|
| `kind` | `"run"` \| `"adequate"` | A method check's pass; an adequate judgement. |
| `subject` | string | The check (`component/rule[method]`) for a `run`, or the rule reference for `adequate`. |
| `rules` | [string] | The rules it proves. |
| `state` | same values as `Rule.state` | Its state now, before the change. |
| `because` | [string] | Which given files its fingerprint hashes, sorted. |

Sorted by kind (`run`, `adequate`), then `subject`.

### Stability

Within `probata.context/0`, fields are only added, never removed, renamed or retyped, and the
meaning of a value never changes. A change that breaks any of that is `probata.context/1`.
Integrators SHOULD check `schema` and MUST ignore unknown fields.

## Text

```text
checkout — owns src/checkout/ (not src/checkout/generated/)
  Heavy parcels
    unit · shipping_test.rs · not verified — shipping_test.rs has not passed yet
    when: the parcel weighs more than 30 kg
    then: shipping costs 12 €
  if you change src/checkout/shipping.rs:
    "Heavy parcels" [unit] would run again (not verified today)
```

Per component: the rule titles first, each with `methods · evidence · state` on one line and its key
properties below; then `depends on <component>: <rule titles>`, `rests on <decision> (<status>):
<title>`, and one `if you change <files>:` block per set of causes. In it, one line per reopen:
`<rule> [<method>] would run again` or `<rule> would be judged adequate again`, each with where the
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
