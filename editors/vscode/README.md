<!-- spec: clients/authors-can-edit-specs-and-follow-references-in-their-editor/editor-experience -->

# Probata for VS Code

Everything `probata lsp` offers, in `.feature` files: diagnostics as you type, completion, hover
and go to definition.

- **Diagnostics** are those of `probata check`, re-run on the whole workspace on every change: a
  scenario that does not say which of several extensions runs it, an unknown decision, a tag or a key one typo from a real one, a
  `[[reference]]` that names nothing.
- **Completion** offers extensions, runners and judgments after `@`, `decision:` and `spec:` values, the keys of a scenario
  description (`Rests on:`, `Criteria:`, `Crosses:`, `Assets:`, `Evidence:`, and `When:` / `Then:`
  under a `Rule:`), the ADRs after `Rests on:`, the crossings after `Crosses:` and anything a `[[`
  can name.
- **Hover and go to definition** work on tags, decisions and `[[references]]`: the tag of a runner
  jumps to its settings in `probata.toml` or to its extension, a decision to its `adr/<id>.md`.

The extension starts the server for files that match `**/*.feature` and re-reads the workspace when
a `.feature`, `.toml` or `.md` file changes, so edits to `probata.toml`, a component's `.toml` file
or an ADR show up in the diagnostics of the features that use them.

## Highlighting

The extension registers no language and no grammar: it does not colour Gherkin. Install a Cucumber
extension for that, for example [Cucumber](https://marketplace.visualstudio.com/items?itemName=CucumberOpen.cucumber-official)
(`CucumberOpen.cucumber-official`). Such an extension may underline steps that have no step
definition; Probata specs have none, so turn that check off in its settings if it gets in the way.
Probata does not format `.feature` files either.

## Install (local, from this repo)

Build the server, package the extension as a `.vsix`, and install it:

```sh
bazelisk build //:probata                                   # the server
(cd editors/vscode && npm install)                          # the client library
python3 tools/make_vsix.py editors/vscode /tmp/probata.vsix # package, no download needed
code --install-extension /tmp/probata.vsix --force
```

Reload VS Code. A folder symlinked into `~/.vscode/extensions` does not load in current VS Code;
install the `.vsix` instead, and package and install it again after changing the extension.

## Try it

Open `examples/shop/specs/checkout.feature`, go to the tag above `Scenario: Refund window` and
type `@bazle` instead of `@bazel`: the tag gets warning `W115` (a tag one typo from a known
name) and, since the shop has two runners and the scenario now names none, error `P119`. Completion after `@` offers
both runners and the judgments.

## Settings

| Setting | Meaning |
|---|---|
| `probata.path` | The `probata` binary. Empty: the open workspace's `.bazel-links/bazel-bin/probata`, then `~/.local/bin/probata`, then `probata` on `PATH`. To use the extension in another repository, point it at the built binary. |
| `probata.roots` | Folders, relative to the workspace, that are independent spec workspaces, each checked on its own. Empty: the whole workspace is one. In this repository: `["examples/shop", "extensions"]`. |
