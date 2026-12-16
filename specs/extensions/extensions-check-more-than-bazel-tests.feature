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

  Rule: Prove a screen change with its accessibility tree

    @cli
    Scenario: Read the tree and the lines a rule expects
      When A rule's mark sits in a `.uitree` file and its method uses `ui-tree/diff`
      Then The file names a screen with `screen: <id>` and lists the nodes expected on it, each line starting with `+` (appears on the branch), `-` (disappears) or `=` (is in both). A node is `<role> "<label>" #<id> [states] -> <screen>`, every part after the role optional, with roles and states from a closed list and no coordinates or colours. A line before any screen, an unknown role or state, a malformed label, a screen with no lines or a node listed twice is refused before anything runs, naming the file and line.

    @cli
    Scenario: Capture the base and the branch in one work tree
      When The check of a `.uitree` file runs
      Then The project's capture command writes `<screen>.tree`, and a `.png` when it can, for each screen asked, once on the branch and once at the commit the branch starts from, in the same work tree. It refuses a work tree with changes that are not committed, and always checks the branch out again, after a failure or a stop too. The capture of the base is kept per commit and per command, twenty commits at most, and a failed capture is not kept.

    @cli
    Scenario: Decide from the trees alone, again on a new base
      When Both captures are done
      Then The check passes only when every expected line holds, and its detail names the base and the branch commits. A command that fails, a screen with no tree on the branch or a tree that cannot be read fails the check with the reason; a screen the base lacks is new, so only `+` lines can hold on it. Both trees and captures are the check's artifacts. A rebase that changes a file the capture rests on reopens the check, which captures the new base.
