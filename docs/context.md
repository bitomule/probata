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
| `<path>…` | Files or folders, relative to `--root` (or to the working directory when they are not found under it). A folder stands for the versioned files under it. In scope: the component that **owns** each file (`owns`, minus `owns not`), the rules of other components that **watch** it, the rules a file **cites** (`spec:` marks), the judged rules whose evidence it is, and every component declared in it when it is a spec file. |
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
so only the files they hash are read, each once, and an extension `check` is asked only of the
typed rules listed. What a change reopens is computed without touching any versioned file or
running anything.

On a repository of 30,000 versioned files (6 components owning 900 files each), the context of one
file takes about 0.25 s, 0.06 s of it the extensions' types; the first run, which fills the cache,
about 1.9 s. On `examples/deeplink`, about 0.3 s, almost all of it the four extension checks.
`PROBATA_TIMING=1` prints the time of each phase on stderr.

## What reopens

A pass or a judgement holds at a fingerprint (reference §15). A fingerprint hashes some files: a
test pass hashes the test file, the component's code and the files its rules watch; a typed rule's
run hashes the files its extension's check named, the component's code and the watched files; an
adequate judgement hashes the tests that cite the rule (or, for a typed rule, the check's inputs);
a judged judgement hashes its evidence. `context` computes each fingerprint once while noting the
files it hashes, and reports every item whose fingerprint hashes one of the given files: a change
to that file would make that item stale. Nothing is modified to find out.

## JSON

Field order inside objects is not significant. Arrays are ordered as stated. Every field listed is
always present (`null` where stated); integrators MUST ignore fields they do not know.

```json
{
  "schema": "probata.context/0",
  "root": "examples/deeplink",
  "git": true,
  "scope": { "by": "paths", "component": null, "base": null, "files": ["App/Deeplink/Sources/ChatbotDeeplink.swift"] },
  "files": [
    { "file": "App/Deeplink/Sources/ChatbotDeeplink.swift", "owner": "chatbot-deeplink", "watched_by": [], "cites": [],
      "spec_of": [], "evidence_for": [], "covered": true }
  ],
  "uncovered": [],
  "components": [
    {
      "id": "chatbot-deeplink",
      "in_scope_by": ["owns", "reopens"],
      "complete": true,
      "owns": ["App/Deeplink/"],
      "owns_not": [],
      "source": { "file": "examples/deeplink/specs/chatbot-deeplink.probata", "line": 1 },
      "rules": [
        {
          "ref": "chatbot-deeplink/ignores-unknown-keys",
          "id": "ignores-unknown-keys",
          "title": "Ignores unknown keys",
          "type": "unit",
          "properties": { "when": "a chatbot link carries query keys it does not declare", "then": "the chatbot opens all the same, without them" },
          "examples": ["`utm_source` and `campaign` in a link change nothing"],
          "watches": [],
          "rests_on": [],
          "proof": { "evidence": ["App/Deeplink/Tests/ChatbotDeeplinkTests.swift"], "by": ["unit"] },
          "state": "not-verified",
          "why": "its evidence has not passed yet: probata verify",
          "source": { "file": "examples/deeplink/specs/chatbot-deeplink.probata", "line": 22 }
        }
      ],
      "decisions": [],
      "depends_on": [],
      "reopens": [
        { "kind": "run", "subject": "chatbot-deeplink/ignores-unknown-keys", "rules": ["chatbot-deeplink/ignores-unknown-keys"],
          "state": "not-verified", "because": ["App/Deeplink/Sources/ChatbotDeeplink.swift"] }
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
| `watched_by` | [string] | Rules (`component/rule`) that watch it, in spec order. |
| `cites` | [string] | What its `spec:` marks cite, exactly (a part as `component/rule/case`), sorted. |
| `spec_of` | [string] | When it is a spec file: the components it declares. |
| `evidence_for` | [string] | Judged rules whose evidence it is. |
| `covered` | bool | Whether any of the above holds. |

### Component

| Field | Type | Meaning |
|---|---|---|
| `id` | string | |
| `in_scope_by` | [string] | Why it is here, in this order: `component`, `owns`, `spec`, `watches`, `cites`, `evidence`, `reopens`. |
| `complete` | bool | `true` when it is in scope by `component`, `owns` or `spec`: `rules` holds all its rules. Otherwise `rules` holds only the rules the files touch (watch, cite, are evidence for, or reopen). |
| `owns`, `owns_not` | [string] | Its ownership paths, as written. |
| `source` | {file, line} \| null | Where it is declared. |
| `rules` | [Rule] | In spec order. |
| `decisions` | [{ref, status, says}] | The decisions the listed rules rest on, in first-cited order; `status` and `says` are `null` when the reference is unknown. |
| `depends_on` | [{component, rules: [{ref, title}]}] | The components it `depends on`, in declared order, with their rules' titles only: the contracts it may rely on. |
| `reopens` | [Reopen] \| null | With `paths` or `changed`: what a change to the given files reopens in this component. `null` with `component`. |

### Rule

| Field | Type | Meaning |
|---|---|---|
| `ref`, `id`, `title` | string | `title` is the typed rule's title, else `says`, the first `does`, the trigger, or the id. |
| `type` | string | What proves it: the rule type (`unit`, `e2e`, an extension's), `judged by <judge>`, or `test` for an untyped rule proven by the tests that cite it. |
| `properties` | object | Key properties. A typed rule: its properties as written (`when`/`then` for `unit`; `session`, `open`, `expect`… for `e2e`; any other type's), without `examples`. An untyped rule: its trigger (`when`/`while`/`if`), `does`, `says`, `decides`, `otherwise`, `judged`, and `cases` as `[{ref, title}]`, each only when present. |
| `examples` | [string] | Example texts, if any. |
| `watches`, `rests_on` | [string] | As written. |
| `proof.evidence` | [string] \| null | The versioned files that cite the rule, plus what its type reads and its judged evidence, sorted. |
| `proof.by` | [string] \| null | What `status` weighed: test file names, the extension, `adequate`, `parts`, `judged by …`. |
| `state` | `"passed"` \| `"failed"` \| `"stale"` \| `"not-verified"` \| null | As `probata status` computes it. |
| `why` | string \| null | Why it is not passed. |
| `source` | {file, line} | |

### Reopen

| Field | Type | Meaning |
|---|---|---|
| `kind` | `"test"` \| `"run"` \| `"check"` \| `"adequate"` \| `"judged"` | A test file's pass; a typed rule's run; a typed rule's extension check (its findings are computed again); an adequate judgement; a judged judgement. Adequate judgements of typed rules are listed only when one was recorded. |
| `subject` | string | The test file (`test`) or the rule reference. |
| `rules` | [string] | The rules it proves for this component. |
| `state` | same values as `Rule.state` | Its state now, before the change. |
| `because` | [string] | Which given files its fingerprint hashes, sorted. |
| `findings` | [{property, covered, detail}] | Only on `check`: the current findings. |

Sorted by kind (`test`, `run`, `check`, `adequate`, `judged`), then `subject`.

### Stability

Within `probata.context/0`, fields are only added, never removed, renamed or retyped, and the
meaning of a value never changes. A change that breaks any of that is `probata.context/1`.
Integrators SHOULD check `schema` and MUST ignore unknown fields.

## Text

```text
chatbot-deeplink — owns App/Deeplink/
  Ignores unknown keys
    unit · ChatbotDeeplinkTests.swift · not verified — its evidence has not passed yet: probata verify
    when: a chatbot link carries query keys it does not declare
    then: the chatbot opens all the same, without them
    e.g. `utm_source` and `campaign` in a link change nothing
  if you change App/Deeplink/Sources/ChatbotDeeplink.swift:
    "Ignores unknown keys" would run again (not verified today)
```

Per component: the rule titles first, each with `type · evidence · state` on one line and its key
properties below; then `depends on <component>: <rule titles>`, `rests on <decision> (<status>):
<says>`, and one `if you change <files>:` block per set of causes. In it, one line per reopen:
`test <file> would run again for <rules>`, `<rule> would run again` (a typed rule's evidence),
`<rule> would be checked again`, `<rule> would be judged adequate again` or `<rule> would be judged
again`, each with where the item stands before the change: `passes today`, `fails today`,
`stale already` or `not verified today` (the reopen's `state`; the JSON is unchanged). Then one line
per uncovered file.
The text is for reading; its layout is not part of the protocol. Parse the JSON.

## Integrating

- **An agent's tool.** Before editing files, call `probata context --json <files>` and put the
  rules (titles, properties, state) in the agent's context; after editing, `probata context
  --changed --json` says what to rerun (`reopens`) and which files no spec covers. A tool wrapper
  is a few lines; Probata does not install one.
- **An editor panel.** On opening a file, show its component's rules and their states; on save,
  show `reopens` for that file.
- **A CI comment.** On a pull request, `probata context --changed origin/main --json` and comment
  the rules touched, their states and what must be rerun (`probata verify`) or judged again
  (`probata judge`).

The command never runs tests, writes the ledger or calls an extension beyond the `check` that
`status` asks for.
