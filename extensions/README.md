# Extensions

## Project methods (`probata.methods/1`)

A rule names methods and tests link themselves with a method annotation.
[Suite](suite/README.md) runs one command per batch with optional JUnit results.
[Bazel](bazel/README.md) maps linked files to targets and reads build events.
[Contract](contract/README.md) checks that what a command prints equals a contract file a rule cites.

Each folder is an installable package (`probata install extensions/<name>` into
another project, `probata extensions` to list them): `method unit uses
bazel/test;`, `method cli uses suite/command;`, `method surface uses
contract/snapshot;`.
See the [wire contract](../docs/method-protocol.md) for both executables.
