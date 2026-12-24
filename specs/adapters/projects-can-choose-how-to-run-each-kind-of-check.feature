@spec:adapters.projects-can-choose-how-to-run-each-kind-of-check
Feature: Projects can choose how to run each kind of check

  @cli
  Scenario: Bind methods to installed capabilities
    When A method names a capability before installing its extension
    Then Allow the specification and show unrun until installation. Reject an unknown capability in an installed package. Resolve, run and assess the raw evidence through the package before accepting a result.

  Rule: A shared Bazel run credits only checks whose targets passed

    @cli
    Scenario: Discover test sources
      When A Bazel method leaves its targets unspecified
      Then Query test sources once per resolution, follow nested filegroups and collect every matching source target for each linked file. Prefer sources over data and consider data only for explicitly named test wrappers.

    @cli
    Scenario: Reject incomplete discovery
      When The query fails, a linked file has no eligible test, or a target changes after resolution
      Then Refuse the request before running tests. Explicit target mappings resolve without a query.

    @cli
    Scenario: Require a complete mapping
      When A linked file matches no configured Bazel target or the supplied task no longer matches
      Then Refuse the request before starting the build.

    @cli
    Scenario: Batch overlapping targets
      When Many checks share Bazel targets
      Then Run the union once. Credit a check only when every required target has a passing summary. Isolate unrelated failures on a reported test failure.

    @cli
    Scenario: Reuse unchanged targets
      When A target's fingerprint, from its rule, its sources and everything it depends on, equals the one recorded with a pass
      Then Credit it from the record and run only the targets whose fingerprint changed, which includes the dependents of a changed package. Never record a target from a refused or failing report.

    @cli
    Scenario: Say what each test reads
      When The Bazel extension reports the targets of a check
      Then It says what they read directly: their sources, the module they test (the `crate` they compile and what they depend on in their package), their data, the build file of their package and the folders of all of those. A target tagged `probata-all-deps` reads every file it depends on.

    @cli
    Scenario: Run shared targets once
      When Several checks or methods require the same target
      Then Run it once. Later requests find its pass recorded at the same fingerprint.

    @cli
    Scenario: Reject uncertain builds
      When Bazel omits a summary or the report contradicts the process result
      Then Never infer a pass from an exit code alone. Reject ambiguous execution evidence.

    @cli
    Scenario: Count execution, not the queue
      When A Bazel invocation waits in a queue before it starts, and its method has a time limit
      Then Start the clock at the first event of its report, since a queued invocation writes none: a wait longer than the limit still records the pass of tests that ran within it. Tests still running when the limit is over are cut and record nothing.

    @cli @unit
    Scenario: Cut a hung build
      When Bazel reports its end and does not exit, exits with a truncated report or with no events, or the run is cancelled
      Then Stop Bazel and record nothing: a cancel interrupts it, then kills it if it does not stop. The host bounds the whole call, queue included, with the method's `hang` setting, four hours by default, asking the extension to stop before killing it.

    @cli
    Scenario: Run shared targets once per pass
      When Two tasks of one verification run the same targets with the same command and flags
      Then Bazel runs each target once in that pass and the later task reuses its summary, also when it runs a suite whose patterns name the target; the next pass runs it again.

    @cli
    Scenario: Say why a marked test did not pass
      When A filter leaves out a marked test, Bazel skips it, serves it from its cache, or fails before testing
      Then A test left out or skipped is not a pass and the result says so; a pass from the cache is a pass, since the cache key covers the test's inputs; a failure of the build or of Bazel records nothing.
