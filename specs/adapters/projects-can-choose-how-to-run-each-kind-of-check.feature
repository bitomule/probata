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

    Scenario: Run every test target
      When The complete run calls the Bazel extension
      Then It runs in one `bazel test` every test target of the project, cited by a rule or not, and leaves to Bazel's cache which ones need to run again. A target tagged `manual` runs only when a rule cites its test. `tests` in `[runner.bazel]` is the query expression that chooses the targets, `//...` by default. A target that does not fit the platform is skipped, and its rule, if it has one, is not proved.

    Scenario: Reject uncertain builds
      When Bazel omits a summary or the report contradicts the process result
      Then Never infer a pass from an exit code alone. Reject ambiguous execution evidence.

    Scenario: Count execution, not the queue
      When A Bazel invocation waits in a queue before it starts, and its runner has a time limit
      Then Start the clock at the first event of its report, since a queued invocation writes none: a wait longer than the limit still records the pass of tests that ran within it. Tests still running when the limit is over are cut and record nothing. A queue that stops a run to start it again later empties its report: the wait and the clock start again, and only the last run's report counts.

    Scenario: Cut a hung build
      When Bazel exits with a truncated report or with no events, reports its end and does not exit, or the run is cancelled
      Then A report without its end or without events records nothing. A Bazel that reported its end and does not exit in five minutes is stopped, and its report counts as if it had exited, since the tests had ended. A cancel records nothing: it interrupts Bazel, then kills it if it does not stop. The host bounds the whole call, queue included, with the runner's `hang` setting, four hours by default, asking the extension to stop before killing it.

    Scenario: Run shared targets once per pass
      When Two tasks of one verification run the same targets with the same command and flags
      Then Bazel runs each target once in that pass and the later task reuses its summary, also when it runs a suite whose patterns name the target; the next pass runs it again.

    Scenario: Say why a marked test did not pass
      When A filter leaves out a marked test, Bazel skips it, serves it from its cache, or fails before testing
      Then A test left out or skipped is not a pass and the result says so; a pass from the cache is a pass, since the cache key covers the test's inputs; a failure of the build or of Bazel records nothing.
