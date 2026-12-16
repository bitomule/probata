# Probata for VS Code

Highlighting plus everything `probata lsp` offers: diagnostics as you type, format on save,
completion (keywords per block, machine states, methods in `verify:`, components after
`depends on`, ADRs after `rests on:`, and anything a `[[` can name), hover and go to definition
(terms, rules, ADRs, methods, machines, states and transitions).

Titled rules complete their `when:`, `then:` and `verify:` fields. Inside the list, completion
offers remaining project methods. Hover a title for the complete rule or jump from a method
to its declaration. Use `rests on:` to reference standing decisions. ADRs support `title:`, `body:` and `supersedes:` with multiline text.

## Gherkin

In a project that writes components as `.feature` files, the same server gives them diagnostics as
you type (a rule with no `verify`, an unknown decision, a tag or a key one typo from a real one),
completion (methods after `@`, `decision:` ids, the keys of a description, ADRs after `Rests on:`,
crossings after `Crosses:`), hover and go to definition on tags and `Rests on:` values. Highlighting
and formatting of the Gherkin itself are left to a Cucumber extension; Probata does not format
`.feature` files.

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

## Settings

| Setting | Meaning |
|---|---|
| `probata.path` | The `probata` binary. Empty: the open workspace's `.bazel-links/bazel-bin/probata`, then `~/.local/bin/probata`, then `probata` on `PATH`. To use the extension in another repository, point it at the built binary. |
| `probata.roots` | Folders, relative to the workspace, that are independent spec workspaces, each checked on its own. Empty: the whole workspace is one. In this repository: `["examples/shop", "extensions"]`. |

<!-- implements: clients -->
