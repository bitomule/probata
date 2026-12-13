# Suite runner

Use an existing project test command for a Probata method. Copy the executable
`probata-suite` into your project and keep its executable bit. It needs Python
3.9+ with the standard library. Run its own tests with `python3 test_suite.py`.

## One command per batch

```probata
component testing;

method cli;

runner cli "extensions/suite/probata-suite" {
  command: ["make", "test-cli"]
  tests: ["tests/cli/**/*.sh"]
}
```

The runner accepts a non-empty `command` argument list and optional `tests`
globs. It runs from the project root without a shell. A complete `**` path
segment matches zero or more directories and `*` stays within a segment.
With globs, all files in the request must match at least one. With no globs,
the command is responsible for all tests marked with this method. Declare any
additional files that affect the command, such as a Makefile, in the engine's
`inputs` setting.

One `probata.methods/1` resolve request produces a single task. Resolution
checks the settings and evidence paths without starting the command. Run
checks that the task still matches the request, starts the command once and
returns one result per check.

A command with exit status alone reports **suite-level evidence**. Exit 0
counts for all requested checks. Any other status gives no passes. This
requires a command that really runs every linked test, even when only some
rules need new evidence. Globs limit which files may claim coverage but
cannot prove that the command includes them. Use JUnit to check individual
test execution.

## Individual results from JUnit XML

```probata
component testing;

method integration;

runner integration "extensions/suite/probata-suite" {
  command: ["python3", "-m", "pytest", "tests", "--junitxml={junit}"]
  tests: ["tests/**/*.py"]
}
```

Include the literal `{junit}` in an argument. Each run substitutes a fresh
temporary path, reads a UTF-8 JUnit report up to 16 MiB and removes the
temporary directory. A missing or malformed report fails the request.
The response gives the names checked in `detail`. It retains no XML artifact.

Place the mark above a simple `def`, `fn`, `func`, `it("…", …)` or
`test("…", …)` declaration. For other forms, append `junit: NAME` to the
mark, where NAME is the exact testcase name or `classname.name`.

For example, attach `spec: orders/refund [integration]` in a comment above
`def test_refund():` and `spec: orders/refund [integration] junit: Orders.test_fee`
in a comment above a second test with a custom reporting name.

The two marks above require both tests to pass. Simple names also match a
testcase name ending in `.name` or `::name`. File attributes, when present,
must match the linked project-relative path. Use unique names within each
suite. If a name occurs in multiple linked source files the report must
provide file attributes. Multiple distinct matching identities are ambiguous.
A skipped, missing, ambiguous or failing case prevents a pass. Duplicate runs
of one identity must all pass.

JUnit exit 1 can give partial credit when the report contains a failed or
errored test. Then only checks with all cases passing receive a pass. Other
non-zero exits, including an unexplained exit 1, give no passes. For tools
with different exit conventions, wrap the command to convert them first.
