@spec:extensions.extensions-check-more-than-bazel-tests
Feature: Extensions check more than Bazel tests

  @cli
  Scenario: Check a structured contract
    When A rule's mark sits in a contract file and its method uses `contract/snapshot` with a command that prints the current form
    Then The check passes when what the command prints equals the contract line for line, mark lines and trailing spaces aside, and fails naming the first line that differs. It compares structure and never reads the rule's text. A command that fails records no pass.

  Rule: Run a mav flow

    @cli
    Scenario: Resolve a flow with what it replays
      When A rule's mark sits in a mav YAML flow and its method uses `mav/flow` with `flows` globs that match the flow
      Then Resolve runs `mav flow lint` on each flow and declares as inputs the HAR files and included flows it names, resolved from the file that names them, and `.mav/config.yaml`. A flow outside the globs, a flow that fails lint, or a flow without a `network.mock` step unless `network` is `any` is refused before anything runs.

    @cli
    Scenario: Pass only a replayed flow that ran every step
      When The flows of a batch run
      Then The app is built once for the batch: by the `build` command, or by the first flow, and every later run passes `--skip-build`. Each flow runs with `--record-mocks=none` and a JUnit report, so no mock is recorded again. A flow passes only with exit 0, no skipped step, no request without a mock and no request that reached a server, shown by mav's network log; its screenshots are copied under `.probata/runs/media/mav` as artifacts.

    @cli
    Scenario: A flow mav could not run records nothing
      When mav reports a code that is not about the app, such as a simulator, build, launch or network redirector failure, or exits with neither 0 nor 1
      Then The run is an error that records nothing, naming the flow and the code. A step that did not find what it expected, or a request without a mock, is a failure of the check.
