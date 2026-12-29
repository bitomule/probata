@spec:adapters.projects-can-choose-how-to-run-each-kind-of-check @bazel
Feature: Installed extensions run a project's tests

  Scenario: Run tests with the installed extension
    When A project cites its rules in tests before installing an extension
    Then Allow the specification and show unrun until installation. Installing one is enough to run them. Resolve, run and assess the raw evidence through the package before accepting a result.

  Rule: A shared Bazel run credits only checks whose targets passed

    Scenario: Discover test sources
      When A Bazel runner leaves its targets unspecified
      Then Query test sources once per resolution, follow nested filegroups and collect every matching source target for each linked file. Prefer sources over data and consider data only for explicitly named test wrappers.

    Scenario: Reject incomplete discovery
      When The query fails, a linked file has no eligible test, or a target changes after resolution
      Then Refuse the request before running tests. Explicit target mappings resolve without a query.

    Scenario: Require a complete mapping
      When A linked file matches no configured Bazel target or the supplied task no longer matches
      Then Refuse the request before starting the build.

    Scenario: Batch overlapping targets
      When Many checks share Bazel targets
      Then Run the union once. Credit a check only when every required target has a passing summary. Isolate unrelated failures on a reported test failure.

    Scenario: Reuse unchanged targets
      When A target's fingerprint, from its rule, its sources and everything it depends on, equals the one recorded with a pass, in this clone or in the shared ledger
      Then Credit it from the record and run only the targets whose fingerprint changed, which includes the dependents of a changed package. Never record a target from a refused or failing report, nor one whose files changed while it ran. The fingerprint is the same in clones at different paths.

    Scenario: List the targets nobody has passed
      When validate --list --targets is given a Bazel query expression
      Then Print the label of each test it chooses whose present fingerprint has no pass in the ledger, one per line or as JSON with its fingerprint, whether or not a rule cites it. A change to anything the test depends on lists it again, also when no spec names what changed. Run no test and write nothing. Exit 0 when none is left, 1 when some are, and 2 when they cannot be told.

    Scenario: Run shared targets once
      When Several checks require the same target
      Then Run it once. Later requests find its pass recorded at the same fingerprint.

    Scenario: Reject uncertain builds
      When Bazel omits a summary or the report contradicts the process result
      Then Never infer a pass from an exit code alone. Reject ambiguous execution evidence.

    Scenario: Count execution, not the queue
      When A Bazel invocation waits in a queue before it starts, and its runner has a time limit
      Then Start the clock at the first event of its report, since a queued invocation writes none: a wait longer than the limit still records the pass of tests that ran within it. Tests still running when the limit is over are cut and record nothing.

    Scenario: Cut a hung build
      When Bazel reports its end and does not exit, exits with a truncated report or with no events, or the run is cancelled
      Then Stop Bazel and record nothing: a cancel interrupts it, then kills it if it does not stop. The host bounds the whole call, queue included, with the runner's `hang` setting, four hours by default, asking the extension to stop before killing it.

    Scenario: Run shared targets once per pass
      When Two tasks of one verification run the same targets with the same command and flags
      Then Bazel runs each target once in that pass and the later task reuses its summary, also when it runs a suite whose patterns name the target; the next pass runs it again.

    Scenario: Say why a marked test did not pass
      When A filter leaves out a marked test, Bazel skips it, serves it from its cache, or fails before testing
      Then A test left out or skipped is not a pass and the result says so; a pass from the cache is a pass, since the cache key covers the test's inputs; a failure of the build or of Bazel records nothing.
