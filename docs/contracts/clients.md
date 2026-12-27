<!-- spec: clients/reviewers-can-inspect-changes-and-their-evidence-offline/review-a-change-offline -->

# Probata clients

The products here are a stdio language server, a VS Code extension, two local HTML pages and an independent reviewer skill. Keep reading the specs and diagnostics in the server. The pages read versioned exports without needing a running project. The skill is a client of the CLI and does not prescribe how a project assigns implementation work.

## Language server

Launch `probata lsp` from the repository root. Read and write LSP JSON-RPC 2.0 messages on stdin and stdout. Frame each UTF-8 JSON object with `Content-Length: N\r\n\r\n` where N counts body bytes. Reserve stdout for frames. A request has an `id`, a `method` and optional `params`. Echo its id in one result. Notifications omit id and receive no response.

1. Accept `initialize`. Return `result.capabilities` as below. Wait for `initialized` and publish diagnostics before the next request.
2. Process document and workspace messages in order. Unsupported requests return JSON null, unknown notifications have no effect.
3. Return null for `shutdown`, accept `exit`, flush replies and exit successfully.

```json
{
  "textDocumentSync": {"openClose": true, "change": 1, "save": true},
  "completionProvider": {"triggerCharacters": ["@", ":", " ", "[", "/"]},
  "hoverProvider": true,
  "definitionProvider": true
}
```

### Workspace and document state

Read `workspaceFolders[0].uri` or fall back to `rootUri`. Decode percent-encoded UTF-8 file paths. Encode outgoing `file://` URIs leaving letters, digits, slash, dot, underscore, tilde and hyphen unchanged. Other URI schemes cannot identify a disk file. Resolve each string in `initializationOptions.roots` relative to the workspace. An absent or empty list selects the whole workspace. For example, with `["specs","specs/demo"]` a term declared in both roots must resolve independently.

For each document use the deepest configured ancestor, or the document's parent for a buffer outside the configured roots. Rebuild a separate model per active root from the recursively discovered spec files (`.feature`, `probata.toml`, `<name>.toml` beside a feature and `adr/*.md`). Skip hidden directories, dependency trees named `node_modules`, build directories named `target` and directory symlinks. Partition the discovered paths by root before analysis. Include open specs that have never been saved. Overlay open text by path and use disk text for the rest. Use the same reading and lint checks as the CLI. An open buffer of any spec file, TOML and Markdown included, replaces its file on disk.

| Notification | Action before rebuilding and publishing |
| --- | --- |
| `textDocument/didOpen` | Set buffer to `textDocument.text` for `textDocument.uri`. |
| `textDocument/didChange` | Replace the whole buffer with the last `contentChanges[].text` if present. |
| `textDocument/didSave` | Refresh disk sources, preserving open buffers. |
| `textDocument/didClose` | Remove overlay. Read disk again or forget a draft with no file. |
| `workspace/didChangeWatchedFiles` | Refresh disk sources including additions and deletions. |

Send `textDocument/publishDiagnostics` with `{uri, diagnostics}` for every current file. Send an empty array even for a disappeared file if it previously had diagnostics. Include `source: "probata"`, stable diagnostic `code`, `message`, severity 1 for errors or 2 for warnings, and `range` with zero-based `start` and `end` positions. Subtract one from the reported line and column, then measure the line prefix and range in UTF-16 code units. A non-BMP character counts as two units on the wire and one Unicode scalar in the reader. At column zero underline the line, elsewhere use the word length. Give the range at least one character on that line.

### Document requests

All use `params.textDocument.uri`. Hover, definition and completion also take `params.position` as `{line, character}`. Map the incoming UTF-16 offset to a Unicode scalar index, rounding down inside a surrogate pair and clamping to the line length. Use the current buffer, falling back to disk. Derive the component from the feature the document is, from the `@spec:` tag when it has one, or, for a TOML or Markdown file, from the feature it belongs to. The server offers no formatting: Probata does not format Gherkin, TOML or Markdown.

* `textDocument/hover` returns `{contents:{kind:"markdown",value:description}}`. `textDocument/definition` returns a single `{uri,range}` at column zero of the declaration line, with identical start and end. Unknown names return null. A definition may be in a feature, a `probata.toml`, a `<name>.toml` or an `adr/<id>.md` file.
* In a `.feature` file, hover and definition answer on three things under the cursor. A tag: the name of an extension or a runner resolves to its `[runner.<name>]` in `probata.toml` or its `extension.json`, and a judgment to what it is and who judges it (`manual` to a reminder); `@decision:<id>` to the ADR; `@spec:<component>.<name>` to that rule. A `Rests on:` or `Applies to:` value: the ADR. A `[[reference]]` in a text: the term, rule, ADR, machine or event it names.
* Resolve local names in the document component and `component/name` in the specified component. Treat a two-part name whose first segment is not a component as a local machine event. Also accept full three-part event references.

Hover starts with the declaration category in bold and identifier in code font. A decision shows its status and title. Terms include their explanation and machines show states with `*` initial and `!` final. For events show every matching transition with source alternatives, destination and optional guard, and jump to the first one.

### Completion vocabulary

Return `{isIncomplete:false,items:[{label,detail,kind}]}` from `textDocument/completion` in `.feature` files. Use details for the category, declaration summary or field name. Return an empty list for an unsupported slot, such as a step or a title.

Read the line up to the cursor and the lines above it. A line starting with `#`, `|` or a step keyword is not a slot. An unmatched `[[` on the current line takes precedence. A tag line is a tag slot. A description is the text between a title and its first step; in it, the start of a line is a key slot and the text after `Key:` is a value slot.

| Context | Suggestions |
| --- | --- |
| After `@` | The installed extensions and declared runners, the judgments and `manual`, and the keywords `decision:`, `id:` and `spec:`. |
| After `@decision:` | The accepted ADRs of the component, bare, and of the components it depends on, qualified. |
| After `@spec:` | The components, each followed by a dot. |
| Start of a line in a description | `Rests on:`, `Applies to:`, `Criteria:`, `Crosses:`, `Assets:`, `Evidence:`, and `When:` and `Then:` in the description of a `Rule`. |
| After `Rests on:` or `Applies to:` | The same accepted ADRs, with their titles. |
| After `Crosses:` | The operations, events and data of the component's boundaries, and of those of the components it depends on, qualified. |
| After `[[` | Everything a reference can name: local names bare and external names qualified for rules, terms, machines and events. |

## VS Code walkthrough

Distribute `editors/vscode` as a VSIX with the manifest, JavaScript entry point and `vscode-languageclient` runtime. The extension registers no language and no grammar: Gherkin is coloured by a Cucumber extension, and Probata does not format files. The entry point starts one language client for file-scheme documents matching `**/*.feature`, invokes the same executable with argument `lsp` for run and debug, passes the configured roots in initialization options, re-reads the workspace when a `.feature`, `.toml` or `.md` file changes and stops on disposal or deactivation. It activates when the workspace contains a `.feature` file.

1. Install the packaged extension and reload. Open a feature. Resolve nonempty string setting `probata.path` first, then the first workspace folder containing `.bazel-links/bazel-bin/probata`, then `~/.local/bin/probata`, then `probata` on PATH. With an invalid explicit path display the failed command and error, the build instruction `bazelisk build //:probata` and the setting to fix. Restore the executable and reload.
2. Set `probata.roots` to two independent relative folders. Defaults are an empty array and an empty path. Put the same component in each. Check isolation, open a reference in one folder, edit the definition in another file of that folder and inspect the changed hover before saving. Break a tag, a description key or a `[[reference]]` and restore it to see diagnostics appear and clear. Check go to definition, contextual completion and an external disk edit to `probata.toml`, a component's `.toml` or an ADR while the target file is closed.
3. Write a scenario with the tag of a runner, a `Rests on:` line and a `Crosses:` line. Check navigation from a tag to its declaration in `probata.toml` and from a decision to its `adr/<id>.md`. After an emoji, place the cursor at a reference and confirm hover identifies the intended name.
4. Type `@bazle` above a scenario tagged `@bazel`. Check the typo warning (W115) and that completion after `@` offers the extensions, runners and judgments.

## Offline pages

Each page opens directly from disk and accepts JSON by picker or drop. An optional adjacent script can populate a global before the page draws. Wrong schema or unreadable JSON produces visible feedback. Render user text as escaped content and support backtick spans as inline code. No network service, remote script or installation is required. Treat companion scripts as executable code and use JSON for untrusted input.

### Rules and decisions

Both pages use `properties.when`, `properties.then` and, for its judgments, `properties.verify` for a rule. Use the human title, preserving case. Show the trigger, outcome and judgments in declared order. For an ADR show title, status, escaped body with preserved line breaks, `supersedes` and `superseded_by` where present.

A review graph may include the following test entry. Rule `cart/offer-help` references the filename through `rules[].tests`. Join this file to `tests[].file` and then to records matching the full rule reference. Never infer a pass from a file result or a different rule.

```json
{
  "file": "tests/help.flow",
  "methods": [{
    "rule": "cart/offer-help", "method": "mobile", "lines": [3, 7],
    "runner": "tools/mobile", "state": "valid",
    "artifacts": [{"path": "runs/help.mp4", "digest": "example", "available": true}]
  }]
}
```

Group detail by `method`, the name of what runs the tests. Show file and line numbers, runner path or absence, and state. Label `valid` as test passed and `unmet` as test failed. Preserve missing, stale and incomplete as distinct states. Keep the whole rule's review status separate. Call out rules without linked tests. A manual check is a reminder, with no ledger verdict. A missing artifact list requires no fallback proof. For each supplied artifact display the escaped path and availability, expanding to its digest. When the path is null, show that it is unavailable and retain the digest. These are repository-relative references. Do not fetch a path from dropped JSON or assume it is relative to the viewer. For changed rules, compare each old and new property in `was.properties` individually.

### Views walkthrough

Open `renderers/web/index.html` and drop the output of `probata view examples/shop`. Alternatively set `window.PROBATA_VIEWS` in adjacent `views.js`. Input has `schema: "probata.views/0"`, `components` with id, rules and machines counts, and `views` keyed by component and view type. Use the component id in the URL fragment. Fall back to the first component with a rule, then the first component. Update on hash changes, showing counts and the selected component's cards in export order. Skip unsupported views and give an empty message if nothing can be drawn.

* Open checkout. Read the shipping rules, their `when` and `then` texts, the required judgments and source file and line. Read the child rules of the shipping rule beneath it.
* Read the decision card for `hold-payments`: title, status, body and the rules that rest on it.
* Follow the order state diagram. Place states in columns, drawing adjacent edges directly, long edges below and backward edges above. Label arrows with events and guards. Initial states have thick borders and final states have double borders.
* To exercise the glossary cards too, export this separate project via `probata view <folder>` and check the term definition.

```toml
# specs/shop.toml
[term.basket]
says = "A list of selected goods."
```

```gherkin
# specs/shop.feature
Feature: Shop

  Scenario: Cart
    When a buyer opens the cart
    Then the [[basket]] is shown
```

### Review walkthrough

Open `renderers/web/review.html` and load `sample/graph.json` relative to it, or set `window.PROBATA_GRAPH` in adjacent `graph.js`. Accept `schema: "probata.graph/0"` with components, rules, machines, events, decisions and tests. Join by component id, full reference and test file. Respect the hash on initial load: the rule detail shows a `link` to `#/r/<component>/<rule>`, the full reference, so a rule can be shared and opens on its detail. A newly selected graph starts at Changes when `against` exists and Overview otherwise. Check browser history, active tabs and a light/dark switch that remembers `probata-theme` when storage is available.

1. **Changes** (`#/changes`). Disable when no comparison exists. Show baseline revision, new, changed and removed rule counts, touched parts and decisions, then reopened tests with runners and judgements with kinds. Use `against.counts` and `against.reopens`. The bundled comparison against `HEAD~1` changes one rule. It reopens `tests/shipping_test.rs`. Group by component, show decisions, rules in new/changed/removed order and changed lifecycle events. Fold unchanged rules and decisions. Strike removals. Compare `was` properties to current fields by matching common lines in order and highlighting changed words. Check the old and new description of the heavy parcel limit.
2. **Overview** (`#/overview`). Show component ownership, live counts, rule boxes coloured by state, decision tables, status of decisions and lifecycle diagrams. Use one edge per transition source with event tooltip. Skip unchanged components without rules, machines or decisions. Remove deleted entries from live totals.
3. **Rules** (`#/rules` or `#/c/<component>`). Read a sentence per rule with test count, state and change and related decisions. Include lifecycle event states, decision status, body and dependent counts. Map passed, failed, stale and not-verified to proven, failed, stale and not proven yet. Preserve unfamiliar states as text.
4. **Detail** (`#/r/<component>/<rule>`). Include breadcrumbs, sentence, state explanation, changed fields, child rules, linked decisions, test file with runner and state, scope paths, reference and source position as available. An unknown reference gets an empty message. Disable the detail tab until a selection exists and let `#/detail` return to that selection.

## Validation skill walkthrough

Ship `skills/probata-validation/SKILL.md` with YAML front matter containing `name: probata-validation` and a description of its scope and trigger. This skill describes an independent review workflow. It cannot certify who reviewed the change.

Use a sample project with a single rule with a unit test and an end-to-end test, plus a manual reminder. Both tests pass, but exercise only a basket over €50 for a rule limiting free delivery to totals above €50. A validator who wrote the work must disclose this and hand it off. A different validator should proceed as follows.

1. Read `probata validate`. Exit 2 means unreadable, 1 means pending and 0 permits manual reminders. Report `untested` rules and `unrun` tests to the author. Never edit specs, tests, implementation or ledger files manually while reviewing.
2. Run pending `test` items together with `probata validate`. Read individual outcomes. Revalidate, even after success, because older runners can leave judgements pending.
3. When asked to check the rule, review its adequacy on demand: inspect all cited assertions and runner selection together and give one verdict for the rule after all its tests pass. In this example the verdict is `unmet` because free shipping for every order would pass. The command prints it, exits 1 and records nothing; report it. Use `probata judge <reference> <verdict> --kind adequate --reasoning <findings> --nearest-wrong <counterexample>`. Reassess after the author adds checks at and below the boundary. For events inspect all transitions and guards. A parent rule also gets a `composition` judgement of its direct children's contracts, recorded with `--kind composition`.
4. A `manual` item is advice to relay without a judgement or ledger pass.
5. Revalidate. Report unresolved work, manual reminders and evidence limitations separately. The ledger is shared by Probata as it writes, outside the branch; local reasoning stays under `.probata/runs/`. Adequacy is never a validation item.

## Reproduction and limits

Run `tools/clients_contract_test.sh <probata-binary>` from the project root. It needs Python 3 and a JavaScript engine (Node.js or the built-in macOS `osascript` JavaScript runtime). It exercises stdio with real buffers and runs both inline page programs against a small simulated DOM. The walkthroughs also require a browser and VS Code to inspect layout and editor integration.

Only the first workspace folder sets the base, and relative runner paths depend on the process working directory. Review groups by component, rule list and rule detail. It does not derive a separate hierarchy of refinements. Offline artifact metadata describes the export and cannot confirm the current contents of external files.
