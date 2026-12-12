# The extension protocol, `probata.extension/1`

This document is normative. The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119.
Two implementations of either side that follow it can be swapped for each other.

An **extension** offers rule types (reference §5a): what a rule of that type may and must say, where
its evidence lives, whether that evidence covers what the rule claims, and how to run it. A rule's
type is what proves it; the extension is the part of Probata that knows how.

## 1. Declaring an extension

A spec declares an extension by name and by the path of its executable, relative to the root, with
optional settings (reference §4):

```probata
extension e2e "specs/extensions/e2e" {
  command: ["mav"]
  param udid: ["scripts/booted-simulator.sh"]
  timeout: "30min"
}
```

- Settings are sent to the extension as `config` (an object: each setting's name, its words joined
  by one space, mapped to its value as JSON) in every request, except three that Probata reads
  itself and never sends: `timeout`, `adequate` and every `param <name>`.
- `param <name>: ["program", "arg"…]`: before a `run`, Probata runs that command with the root as
  its working directory and sends its standard output, trimmed, as `params.<name>`. A command that
  fails fails the run.
- `timeout: "<n>s|<n>min|<n>h"`: the limit of a `run` (default one hour).
- `adequate: required`: every rule of the extension's types needs an adequate judgement of what
  `check` leaves undecided, even where the type's policy (§3.1) says `"optional"`. A team sets it to
  ask for more than a passing run; it can only add the requirement (any other value is `P117`).

## 2. Transport

- Probata starts the executable with no arguments, with the root as its working directory, in its
  own process group.
- It writes **one** JSON object, the request, to the extension's standard input and closes it.
- The extension MUST write **one** JSON object, the response, to its standard output and exit. What
  it writes to standard error is a log: Probata shows its last lines when the call fails.
- Every request and every response carries `"protocol": "probata.extension/1"`. A response without
  it, or with another value, is rejected.
- **Exit status.** On success the extension MUST exit 0. On failure it MUST exit non-zero and
  SHOULD write `{"protocol": "probata.extension/1", "error": "<what went wrong>"}`. A response with
  an `error` field is a failure whatever the status. Probata reports the error and believes nothing
  else in the response.
- **Limits.** `describe` and `check` MUST answer within 30 seconds; `run` within its `timeout`.
  On the limit Probata kills the process group: the call fails. A response larger than 4 MiB is
  rejected. Probata never sends the content of an evidence file larger than 1 MiB: it sends
  `"content": null`, and the extension MAY read the file at `path` itself.
- A response that is not JSON is rejected.
- Paths are relative to the root, with `/`, as git lists them.

## 3. Requests

Every request has:

| Field | Value |
|---|---|
| `protocol` | `"probata.extension/1"` |
| `request` | `"describe"`, `"check"` or `"run"` |
| `config` | The settings (§1), an object; `{}` when there are none. |

An extension that does not understand a request, or rejects a setting, MUST fail (§2). It SHOULD
reject settings it does not know: an unknown setting is a mistake that would otherwise go unnoticed.

`check` and `run` also carry the rule and its evidence:

```json
{
  "protocol": "probata.extension/1",
  "request": "check",
  "config": { "command": ["mav"] },
  "rule": {
    "id": "chatbot-deeplink/opens-on-top-of-the-current-screen",
    "title": "Opens on top of the current screen",
    "type": "e2e",
    "properties": {
      "session": "loggedIn",
      "from": "You",
      "open": "myapp://chatbot?source=help_center&message=Hello",
      "expect": ["Chat Support"],
      "back to": "Account"
    }
  },
  "evidence": [{ "path": "flows/chatbot_on_top.yaml", "content": "# spec: chatbot-deeplink/…" }]
}
```

- `rule.id` is `component/rule`. `rule.properties` maps each property to its value: text, number,
  `true`/`false`, an enum member as a string, or a list, as written.
- `evidence` lists the rule's evidence: every versioned file that matches the type's evidence globs
  (§3.1) and cites the rule with a `spec:` mark. Probata never sends
  `check` or `run` for a rule with no evidence: that rule is `untested`.

### 3.1 `describe`

What types the extension offers. Probata asks it whenever it checks specs (`probata check`, and
every command that reads them), and MAY keep the answer while the executable and the settings do
not change.

```json
{
  "protocol": "probata.extension/1",
  "types": [
    {
      "name": "e2e",
      "says": "What a user sees in the running app when a link opens, checked by a mav flow.",
      "properties": [
        { "name": "session", "type": "enum{loggedIn, loggedOut}", "required": true, "says": "…" },
        { "name": "from", "type": "Text", "required": false, "says": "…" },
        { "name": "open", "type": "Text", "required": true, "says": "…" },
        { "name": "expect", "type": "[Text]", "required": true, "says": "…" },
        { "name": "back to", "type": "Text", "required": false, "says": "…" }
      ],
      "evidence": { "globs": ["**/*.yaml"] },
      "adequate": "optional"
    }
  ]
}
```

- `name`: kebab-case, unique among every type Probata knows. `judge` and `person` are built in.
- `properties`: each with a non-empty `name` (words separated by one space), a `type`, `required`
  (default `false`) and `says`. A name appears once.
- `type` is one of `Text`, `Bool`, `Int`, `[T]` or `enum{a, b, …}`. Probata has no domain types:
  a link, a date or an amount is `Text`, and an extension that needs it to be one checks it in
  `check`, as a finding (`e2e` does for `open`). Any other type (`Url`, `example{…}`) makes the
  whole answer invalid.
- `evidence.globs`: the files that can be this type's evidence, with the globs of `owns` (`*` within
  a folder, `**` across folders). Absent or empty: any file that cites the rule.
- `adequate`: the type's policy for what `check` leaves undecided (§3.2), `"required"` or
  `"optional"`. Absent means `"required"`, so an extension written before the field keeps its
  meaning.
  - `"required"`: a rule of the type passes only when a validator has judged its evidence adequate
    (`probata judge --kind adequate`) for the properties no finding names.
  - `"optional"`: a passing run is enough. `validate` lists no adequate item for its rules and
    `status` does not wait for one. A validator MAY still judge one; a judgement at the current
    fingerprint counts: `met` keeps the pass, `unmet` fails the rule.

  An extension declares `"optional"` when the passing run is the proof the type promises (a unit
  test that cites the rule passes), or when its `check` decides every property anyway. A project
  can require the judgement for every type of an extension with the setting `adequate: required`
  (§1). Mutation testing is the intended mechanical way for a future extension to decide adequacy
  itself (mutate the code the evidence covers and report a property as covered only if some mutant
  makes the evidence fail); no extension in this repository does it yet.

Probata type-checks every rule of the type against this answer (reference §5a: `P111`–`P116`). An
answer that breaks these rules makes the declaration `P118`.

### 3.2 `check`

Whether the evidence covers what the rule claims, property by property: the mechanical part of
adequacy. `check` reads; it MUST NOT run the evidence or change any file.

```json
{
  "protocol": "probata.extension/1",
  "rule": "chatbot-deeplink/opens-on-top-of-the-current-screen",
  "findings": [
    { "property": "open", "covered": true, "detail": "step 5 opens myapp://chatbot?… (flows/chatbot_on_top.yaml)" },
    { "property": "back to", "covered": false, "detail": "nothing closes what opened after the last expected text, so \"Account\" is never checked (flows/chatbot_on_top.yaml)" }
  ],
  "inputs": ["flows/chatbot_on_top.yaml"]
}
```

- `rule` MUST be the `rule.id` of the request.
- Each finding names a `property` of the rule and says
  whether the evidence covers it (`covered`, a boolean), with a `detail` for a person.
- A property no finding names is one the extension cannot decide. Probata leaves it to an adequate
  judgement (an agent or a person reads the evidence), required or optional as the type's policy
  says (§3.1). An extension MUST NOT report a property as covered when it cannot tell.
- `inputs`: the versioned files the answer rests on. A typed rule's pass and its adequate judgement
  rest on them: change one and they are open again.

### 3.3 `run`

Runs the rule's evidence and says whether it passed. The request also carries `params` (§1).

```json
{
  "protocol": "probata.extension/1",
  "rule": "chatbot-deeplink/a-logged-out-user-logs-in-before-the-chatbot-opens",
  "passed": true,
  "detail": "flows/chatbot_logged_out.yaml passed",
  "inputs": ["flows/chatbot_logged_out.yaml"]
}
```

- `rule` MUST be the `rule.id` of the request; `passed` a boolean.
- `inputs`: what the run rested on. Every one MUST be among the `inputs` of the rule's `check`.
- A failing test is `"passed": false` with exit 0. Exit non-zero (§2) only when the extension could
  not run at all.

## 4. What Probata refuses

An answer is believed only for what it was asked. Probata rejects the whole response, and believes
none of it, when:

- it names another rule than the one asked about (`answered for x when asked about y`);
- a finding names a property the rule does not claim;
- an `inputs` path is not a versioned file under the root;
- a `run` rests on an input its `check` did not name;
- a required field is missing or has the wrong JSON type, or the response breaks §2.

A rejected `describe` is `P118` at the declaration. A rejected `check` stops `validate`, `status`
and `judge` with the extension's error, and fails that rule's run in `verify`. A rejected `run`
fails that rule's run. Nothing is written to the ledger for a rejected answer.

## 5. How Probata uses the answers

For a rule whose type an extension offers (reference §5a, §10):

| Item of `probata validate` | From |
|---|---|
| `untested` | No evidence. |
| `check` | Each finding with `covered: false`: a gap its author closes. No agent is needed. |
| `test` | No pass of `run` at the current fingerprint: `probata verify` runs it. |
| `adequate` | Only when there is no gap and some property has no finding, and the type's policy (or the project's `adequate: required`) requires it: a validator judges those. Under an `"optional"` policy, only a judgement recorded `unmet` at the current fingerprint is listed. |

The pass of a `run` is written to `.probata/ledger/<component>/passes/<rule>.json` at the
fingerprint of the rule's meaning, the `inputs` of its `check`, its component's code and its watched
files (reference §14).

## 6. The extensions in this repository

- `extensions/e2e/probata-e2e`: type `e2e`, backed by mav. Evidence: mav flows (`**/*.yaml`).
  `check` reads the flow: the user is logged in iff the app's last `open` step before the link
  passes an `AuthToken` launch argument; `from` is a `tap` on that text before `openURL`; `open`
  (`Text`) is an absolute link with a scheme and no spaces (a gap with the reason if not) and
  equals the `openURL` url exactly; each `expect` text has a `wait` after the link, in order (a
  `textRegex` that matches it counts); `back to` is a `tap` after the last expected text followed
  by a `wait` for that text or id. `run` calls `<command> run <flow> --param=<name>=<value>…`.
  Setting: `command` (default `["mav"]`).
- `extensions/unit/probata-unit`: type `unit`, backed by `bazel test`. Properties: `when` and
  `then` (`Text`, required) and optional `examples` (`[Text]`): plain text for readers, exact
  values in backticks when they matter. Its proof is the cited test passing. Evidence: the files
  the `tests` globs match that cite the rule (`// spec: <component>/<rule>`; a mark for rule
  `r-two` does not cite rule `r`). `check` gives no findings: it checks nothing about the text,
  and does not read the test's assertions, whose names, matcher libraries and languages vary too
  much to check. Every property stays undecided, and the type declares `"adequate": "optional"`. `run` finds each file's test targets with `bazel query` and runs them
  with `bazel test`. Settings: `tests` (required), `command` (default `["bazelisk"]`), `test`
  (extra arguments for `bazel test`).

The `e2e` type also declares `"adequate": "optional"`: its `check` decides every property, so
there is nothing left to judge.

```probata
rule "Ignores unknown keys": unit {
  when: "a chatbot link carries query keys it does not declare"
  then: "the chatbot opens all the same, without them"
  examples: ["`utm_source` and `campaign` in a link change nothing"]
}
```

```swift
// spec: chatbot-deeplink/ignores-unknown-keys
it("opens all the same when the link carries keys it does not declare") {
    let url = URL(string: "myapp://chatbot?utm_source=mail&source=help_center&campaign=spring&message=Hello")!
    let deeplink = ChatbotDeeplink(url: url)
    let opens = deeplink != nil
    expect(opens).to(beTrue())
    expect(deeplink?.source).to(equal("help_center"))
}
```

Both are Python 3 with the standard library only, and have their own tests
(`extensions/*/test_*.py`, run by `bazel test //:extensions_test`).
