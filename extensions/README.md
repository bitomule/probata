# Extensions

## What runs the tests (`probata.methods/1`)

A test names its rule in a comment (`spec: component/rule`) and the installed extension runs it.
[Bazel](bazel/README.md) maps linked files to targets and reads build events.
[Contract](contract/README.md) checks that what a command prints equals a contract file a rule cites.
[mav](mav/README.md) runs mav YAML flows on a simulator, replaying their network mocks.

Each folder is an installable package (`probata install extensions/<name>` into
another project, `probata extensions` to list them). With one installed, no
rule needs a tag. With several, tag a rule or its whole feature with the one that
runs its tests: `@bazel`, `@contract` or `@mav`. `[runner.<extension>]` in
`probata.toml` holds the settings of one. A project can also name an executable of its
own that speaks the protocol with `[runner.<name>]` and its `path`: it counts as one more.
See the [wire contract](../docs/method-protocol.md) for the executables.
