# Probata clients

The products here are a stdio language server, a VS Code extension, two local HTML pages and an independent reviewer skill. Keep parsing, diagnostics and formatting in the server. The pages read versioned exports without needing a running project. The skill is a client of the CLI and does not prescribe how a project assigns implementation work.

## Language server

Launch `probata lsp` from the repository root. Read and write LSP JSON-RPC 2.0 messages on stdin and stdout. Frame each UTF-8 JSON object with `Content-Length: N\r\n\r\n` where N counts body bytes. Reserve stdout for frames. A request has an `id`, a `method` and optional `params`. Echo its id in one result. Notifications omit id and receive no response.

1. Accept `initialize`. Return `result.capabilities` as below. Wait for `initialized` and publish diagnostics before the next request.
2. Process document and workspace messages in order. Unsupported requests return JSON null, unknown notifications have no effect.
3. Return null for `shutdown`, accept `exit`, flush replies and exit successfully.

```json
{
  "textDocumentSync": {"openClose": true, "change": 1, "save": true},
  "documentFormattingProvider": true,
  "completionProvider": {"triggerCharacters": [" ", ":", "|", "/", "[", ","]},
  "hoverProvider": true,
  "definitionProvider": true
}
```

### Workspace and document state

Read `workspaceFolders[0].uri` or fall back to `rootUri`. Decode percent-encoded UTF-8 file paths. Encode outgoing `file://` URIs leaving letters, digits, slash, dot, underscore, tilde and hyphen unchanged. Other URI schemes cannot identify a disk file. Resolve each string in `initializationOptions.roots` relative to the workspace. An absent or empty list selects the whole workspace. For example, with `["specs","specs/demo"]` a term declared in both roots must resolve independently.

For each document use the deepest configured ancestor, or the document's parent for a buffer outside the configured roots. Rebuild a separate model per active root from recursively discovered `.probata` files. Skip hidden directories, dependency trees named `node_modules`, build directories named `target` and directory symlinks. Partition the discovered paths by root before analysis. Include open specs that have never been saved. Overlay open text by path and use disk text for the rest. Use the same parse, lint and type checks as the CLI.

| Notification | Action before rebuilding and publishing |
| --- | --- |
| `textDocument/didOpen` | Set buffer to `textDocument.text` for `textDocument.uri`. |
| `textDocument/didChange` | Replace the whole buffer with the last `contentChanges[].text` if present. |
| `textDocument/didSave` | Refresh disk sources, preserving open buffers. |
| `textDocument/didClose` | Remove overlay. Read disk again or forget a draft with no file. |
| `workspace/didChangeWatchedFiles` | Refresh disk sources including additions and deletions. |

Send `textDocument/publishDiagnostics` with `{uri, diagnostics}` for every current file. Send an empty array even for a disappeared file if it previously had diagnostics. Include `source: "probata"`, stable diagnostic `code`, `message`, severity 1 for errors or 2 for warnings, and `range` with zero-based `start` and `end` positions. Subtract one from the parser line and column, then measure the line prefix and range in UTF-16 code units. A non-BMP character counts as two units on the wire and one Unicode scalar in the parser. At column zero underline the line, elsewhere use the word length. Give the range at least one character on that line.

### Document requests

All use `params.textDocument.uri`. Hover, definition and completion also take `params.position` as `{line, character}`. Map the incoming UTF-16 offset to a Unicode scalar index, rounding down inside a surrogate pair and clamping to the line length. Use the current buffer, falling back to disk. Select the contiguous word touching the cursor, including ASCII letters, digits, hyphens, underscores and slashes. Derive the component from the leading declaration.

* `textDocument/formatting` returns null on parse errors. Otherwise return one edit `{range, newText}` covering the complete document, even if unchanged. End at the last line and its exact UTF-16 length, including an empty final line after a trailing newline. Canonical formatting overrides client indentation options. Never write the file.
* `textDocument/hover` returns `{contents:{kind:"markdown",value:description}}`. `textDocument/definition` returns a single `{uri,range}` at column zero of the declaration line, with identical start and end. Unknown names return null.
* Resolve local names in the document component and `component/name` in the specified component. Treat a two-part name whose first segment is not a component as a local rule part or machine event. Also accept full three-part references. Prefer event lookup in a known machine, then case or example lookup in the named rule.

In `method` and `runner` declarations and inside `verify: […]`, look up the method in the project-wide declarations, including other files. Resolve to that declaration even when the same name identifies a rule. Describe the runner path if configured, a missing runner otherwise, and a manual reminder for `manual`. A titled method rule can be inspected on its quoted title or by reference. Show the title, condition, outcome and ordered methods. A decision name shows status and summary. Follow an ADR's `supersedes` target to the older declaration.

Hover starts with the declaration category in bold and identifier in code font. Terms include their explanation, kinds list alternatives, machines show states with `*` initial and `!` final, and classic rules include trigger, actions or statement and rationale. Resolve a bare state to the first containing machine in its component. Include the condition, outcome verb and exact text of a case. Identify examples by reference. For events show every matching transition with source alternatives, destination and optional guard, and jump to the first one.

### Completion vocabulary

Return `{isIncomplete:false,items:[{label,detail,kind}]}` from `textDocument/completion`. Keyword kind is 14, value and state kind 20, other names 7. Use details for the category, declaration summary, field type or list of kind alternatives. Return an empty list for an unsupported slot.

Read the prefix through the cursor. Disregard hash comments and quoted contents including escaped quotes when tracking syntax. Push the declaration head on opening braces, pop on closing braces and start a fresh fact after a brace or semicolon. Treat a partial last word as the slot being completed. An unmatched `[[` on the current raw line takes precedence even inside a string. Offer local names bare and external names qualified for rules, cases, examples, terms, machines and events.

| Context | Suggestions |
| --- | --- |
| File | component, depends, uses, term, kind, rule, machine, decision, adr, extension, method, runner, owns, exempt |
| Rule | when, while, if, does, says, because, decides, case, otherwise, example, judged, evidence, across, criteria, watches, rests and imported fact names |
| Case | when, while, if and verbs from the parent rule's `decides` kind |
| Example | given, on, expect |
| Machine | states, then machine state names in transition slots after a colon |
| Decision | status, says, because, considered, superseded |
| Term | says |
| After depends / depends on | on / other component ids |
| After uses | local extensions and qualified external extensions |
| After decides or across | local and qualified external kinds. After `across Kind:` offer the kind's values. |
| After otherwise | outcomes from the rule's chosen kind |
| After judged / judged by | by / capture, video, agent, person |
| Example given or expect between colon and equals | Text, Int, Decimal, Bool, Size, Duration, Percent, Time and visible kinds |

For `rule "Title" { … }` offer `when:`, `then:` and `verify:` once each. Offer `rests on:` when a local component or a declared dependency has a proposed or accepted decision. Within this list suggest quoted ids, qualifying external decisions and excluding superseded or rejected ones. For `adr id { … }` use `title:`, `body:` and `supersedes:`. Detect preceding fields without relying on semicolons. Ignore delimiters in triple-quoted bodies across lines. Inside the verification list, including immediately after `[` or a comma, offer project method names excluding earlier selections. Do not invent built-in names from runners.

Collect used extensions from the model and already typed `uses` lines. In a fact, split on commas outside strings. Offer unused field names with a trailing colon. After a field's colon strip a type's optional suffix, offer true and false for Bool and resolve named kinds relative to the extension's declaring component.

## VS Code walkthrough

Distribute `editors/vscode` as a VSIX with the manifest, JavaScript entry point, language configuration, TextMate grammar and `vscode-languageclient` runtime. Register language id `probata`, extension `.probata`, scope `source.probata` and activation `onLanguage:probata`. The entry point starts one language client for file-scheme Probata documents, invokes the same executable with argument `lsp` for run and debug, passes the configured roots in initialization options, watches `**/*.probata` and stops on disposal or deactivation.

1. Install the packaged extension and reload. Open a spec. Resolve nonempty string setting `probata.path` first, then the first workspace folder containing `.bazel-links/bazel-bin/probata`, then `~/.local/bin/probata`, then `probata` on PATH. With an invalid explicit path display the failed command and error, the build instruction `bazelisk build //:probata` and the setting to fix. Restore the executable and reload.
2. Set `probata.roots` to two independent relative folders. Defaults are an empty array and an empty path. Put the same component in each. Check isolation, open a reference in one folder, edit the definition in another file of that folder and inspect the changed hover before saving. Delete a closing delimiter and restore it to see diagnostics appear and clear. Check go to definition, contextual completion and an external disk edit while the target file is closed.
3. Write a titled rule, method declaration, runner and ADR. Check distinct TextMate scopes for declarations, property keys, methods in a verification list and triple-quoted bodies. Check method navigation across files and inspect the rule title. After an emoji, place the cursor at a reference and confirm hover identifies the intended name.
4. Check two-space indentation, spaces and format on save. Pair braces, brackets and quotes, skipping quote auto-close inside comments and strings. Support hash line comments, brace folding and indentation and slash-qualified hyphenated word selection. Distinguish declaration names, type names, comments, escaped quotes, explanatory strings with inline code, exact strings, guards, outcomes, paths, units, percentages, times, states, arrows and separators.

## Offline pages

Each page opens directly from disk and accepts JSON by picker or drop. An optional adjacent script can populate a global before the page draws. Wrong schema or unreadable JSON produces visible feedback. Render user text as escaped content and support backtick spans as inline code. No network service, remote script or installation is required. Treat companion scripts as executable code and use JSON for untrusted input.

### Method rules and decisions

Both pages use `properties.when`, `properties.then` and `properties.verify` for a method rule. Use the human title when present, preserving case. Older views without a title fall back to the id with hyphens replaced by spaces. Show the trigger, outcome and verification methods in declared order. Keep classic rule presentation when these properties are absent. For an ADR show title, status, escaped body with preserved line breaks, `supersedes` and `superseded_by` where present. Display classic standalone decisions with their rationale and alternatives.

A review graph may include the following test entry. Rule `cart/offer-help` references the filename through `rules[].tests`. Join this file to `tests[].file` and then to records matching **both** the full rule reference and each required method. Never infer a method pass from a file result or a different rule.

```json
{
  "file": "tests/help.flow",
  "methods": [{
    "rule": "cart/offer-help", "method": "ui", "lines": [3, 7],
    "runner": "tools/mobile", "state": "valid",
    "artifacts": [{"path": "runs/help.mp4", "digest": "example", "available": true}]
  }]
}
```

Group detail by method. Show file and line numbers, runner path or absence, and state. Label `valid` as test passed and `unmet` as test failed. Preserve missing, stale and incomplete as distinct states. Keep the whole rule's review status separate. Call out automated methods without linked tests. A manual check is a reminder, with no ledger verdict. A missing artifact list requires no fallback proof. For each supplied artifact display the escaped path and availability, expanding to its digest. When the path is null, show that it is unavailable and retain the digest. These are repository-relative references. Do not fetch a path from dropped JSON or assume it is relative to the viewer. For changed rules, normalize `was.props` pairs into a name/value object and compare each old and new property individually.

### Views walkthrough

Open `renderers/web/index.html` and drop the output of `probata view examples/shop`. Alternatively set `window.PROBATA_VIEWS` in adjacent `views.js`. Input has `schema: "probata.views/0"`, `components` with id, rules and machines counts, and `views` keyed by component and view type. Use the component id in the URL fragment. Fall back to the first component with a rule, then the first component. Update on hash changes, showing counts and the selected component's cards in export order. Skip unsupported views and give an empty message if nothing can be drawn.

* Open checkout. Read the shipping rule, explanatory text, rationale and source file and line. Show a statement or trigger with actions, using a list for several actions. Show judging mode, evidence patterns, criteria, matrix values and expected capture count where present.
* Read the decision table in first-match order. Show numbered case names, condition text, outcome verbs and exact text, followed by otherwise. The heavy parcel case must precede the free-shipping case.
* Follow the order state diagram. Place states in columns, drawing adjacent edges directly, long edges below and backward edges above. Label arrows with events and guards. Initial states have thick borders and final states have double borders.
* Open vocabulary cards for kind names and values. If shape data is supplied show field names, types and optional defaults. To exercise example and glossary cards too, export this separate file via `probata view <file>`. Check the term definition and the ordered Given, On, Expect fields. Render typed bindings as name, type and value.

```text
component shop;
term basket {
  says "A list of selected goods.";
}
rule cart {
  says "Show the [[basket]].";
  example empty {
    given "no items";
    on "opening the cart";
    expect "an empty list";
  }
}
```

### Review walkthrough

Open `renderers/web/review.html` and load `sample/graph.json` relative to it, or set `window.PROBATA_GRAPH` in adjacent `graph.js`. Accept `schema: "probata.graph/0"` with components, rules, machines, events, decisions and tests. Join by component id, full reference and test file. Respect the hash on initial load. A newly selected graph starts at Changes when `against` exists and Overview otherwise. Check browser history, active tabs and a light/dark switch that remembers `probata-theme` when storage is available.

1. **Changes** (`#/changes`). Disable when no comparison exists. Show baseline revision, new, changed and removed rule counts, touched parts and decisions, then reopened tests with runners and judgements with kinds. Use `against.counts` and `against.reopens`. The bundled comparison against `b361ba5` changes two rules, one part and one decision. It reopens `tests/shipping_test.rs` and the adequacy review for `checkout/shipping-price`. Group by component, show decisions, rules in new/changed/removed order and changed lifecycle events. Fold unchanged rules and decisions. Strike removals. Compare `was` properties to current fields by matching common lines in order and highlighting changed words. Expand changed cases or examples, including exact outcomes. Check the old and new description of the heavy parcel limit.
2. **Overview** (`#/overview`). Show component ownership, live counts, rule boxes coloured by state, decision tables, status of decisions and lifecycle diagrams. Use one edge per transition source with event tooltip. Skip unchanged components without rules, machines or decisions. Remove deleted entries from live totals.
3. **Rules** (`#/rules` or `#/c/<component>`). Read a sentence per rule with rationale, test count, state and change, related decisions and watched paths. Expand changed parts. Include lifecycle event states, decision status, rationale, rejected alternatives and dependent counts. Map passed, failed, stale and not-verified to proven, failed, stale and not proven yet. Preserve unfamiliar states as text.
4. **Detail** (`#/r/<component>/<rule>`). Include breadcrumbs, sentence, rationale, state explanation, changed fields, cases, examples, linked decisions, test file with runner and state, judging criteria, evidence, axes, extension facts, watched paths, reference and source position as available. An unknown reference gets an empty message. Disable the detail tab until a selection exists and let `#/detail` return to that selection.

## Validation skill walkthrough

Ship `skills/probata-validation/SKILL.md` with YAML front matter containing `name: probata-validation` and a description of its scope and trigger. This skill describes an independent review workflow. It cannot certify who reviewed the change.

Use a sample project with a single rule requiring unit and end-to-end checks, plus a manual reminder. Both automated methods pass, but exercise only a basket over €50 for a rule limiting free delivery to totals above €50. A validator who wrote the work must disclose this and hand it off. A different validator should proceed as follows.

1. Read `probata validate`. Exit 2 means unreadable, 1 means pending and 0 permits manual reminders. Report `untested` citations, `unrun` methods and `check` findings to the author. Never edit specs, tests, implementation or ledger files manually while reviewing.
2. Run pending `test` items together with `probata verify`. Read individual outcomes. A method review can keep exit 1 after successful tests. Revalidate, even after success, because older runners can leave judgements pending.
3. For `adequate` inspect all cited assertions and runner selection together. Record one verdict for the rule after all automated methods pass. In this example record `unmet` because free shipping for every order would pass. Use `probata judge <reference> <verdict> --kind adequate --reasoning <findings> --nearest-wrong <counterexample>`. Reassess after the author adds checks at and below the boundary. For classic rules inspect cases, typed examples and exact text, and for events all transitions and guards. For typed extensions review the properties left undecided.
4. For `judged` inspect all evidence against every criterion over all combinations. Require captures or videos as appropriate. Use `--kind judged` and `--reasoning`. A `manual` item is advice to relay without a judgement or ledger pass.
5. Revalidate. Report unresolved work, manual reminders and evidence limitations separately. Keep the generated ledger with reviewed work and local reasoning under `.probata/runs/`.

## Reproduction and limits

Run `tools/clients_contract_test.sh <probata-binary>` from the project root. It needs Python 3 and a JavaScript engine (Node.js or the built-in macOS `osascript` JavaScript runtime). It exercises stdio with real buffers and runs both inline page programs against a small simulated DOM. The walkthroughs also require a browser and VS Code to inspect layout and editor integration.

Only the first workspace folder sets the base, and relative extension paths depend on the process working directory. Review groups by component, rule list and rule detail. It does not derive a separate hierarchy of refinements. Offline artifact metadata describes the export and cannot confirm the current contents of external files.
