# Extensions

## Project methods (`probata.methods/1`)

A scenario is tagged with the methods that prove it (`@unit`) and tests link themselves with a method annotation.
[Bazel](bazel/README.md) maps linked files to targets and reads build events.
[Contract](contract/README.md) checks that what a command prints equals a contract file a rule cites.
[mav](mav/README.md) runs mav YAML flows on a simulator, replaying their network mocks.

Each folder is an installable package (`probata install extensions/<name>` into
another project, `probata extensions` to list them). A method of
`probata.toml` binds to one with `uses`: `[method.unit]` with `uses =
"bazel/test"`, `[method.surface]` with `uses = "contract/snapshot"`,
`[method.flow]` with `uses = "mav/flow"`. A method without an extension can
name any executable of the project that speaks the protocol with
`[runner.<method>]` and its `path`.
See the [wire contract](../docs/method-protocol.md) for the executables.
