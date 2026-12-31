@bazel
Feature: Protocol

  Rule: Projects can connect independent tools and check their results

    Scenario: Link tests before installing tools
      When A project cites its rules in tests before installing an extension
      Then Distinguish a test awaiting execution from a missing mark even after a warm cache read. An exempt guide cannot fill a gap.

    Scenario: Partition checks before running
      When A resolver omits a check, claims one twice, names an undeclared input or replies in another protocol
      Then Reject its plan without invoking a task of that runner. Keep the affected checks pending.

    Scenario: Exchange checks with independent tools
      When A project has several runners
      Then Resolve each one with its own configuration and linked file locations. Send only the checks assigned to the task. Reserve inputs and timeout for the host.

    Scenario: Ask a runner for every test it has
      When The complete run calls a runner
      Then The request says `complete`, with every check of that runner. A runner that has tests no check cites runs them too and answers which failed in `failed`; one failure there makes the run red. A runner that does not know the field answers for its checks as before.

    Scenario: Combine the evidence
      When A rule is proved by tests in several files, or by tests and a judgment
      Then Keep the rule failed while one of them fails and refuse an adequate review of it. Once the run is green and the judgment is met the rule is valid, and an adequate review on demand judges their combined evidence and records nothing.

    Scenario: A convention check carries the files of the rule it is on
      When The host sends a runner a check of a convention
      Then The check keeps `id`, `rule`, `files` and `links`, and adds `convention`, the convention and its ADR, and `subject`: the rule it is checked on, its tests, each mark that cites it with its line, and its `implements:` code, apart. A check of a rule carries none of the new fields, so a runner of `probata.methods/1` keeps working.

  Rule: Reviewers can open evidence without committing recordings

    Scenario: Keep artifact digests
      When A runner includes evidence files
      Then Reject missing files and paths outside the project. Store the digest of each valid artifact with the result.

    @decision:separate-media
    Scenario: Browse evidence without committing media
      When A client opens a result in the graph
      Then Expose each artifact path and digest. Mark missing or replaced artifacts unavailable, preserve the result and never copy the recording into the ledger or the run cache.

    @decision:separate-media
    Scenario: Publish evidence automatically
      When A developer runs verify with no options
      Then Publish the complete results and artifact references in an ignored local report. Never copy media or present an interrupted attempt as a complete run.

  Rule: Teams can reuse CI results and combine verification history

    Scenario: Reuse a trusted CI run
      When A developer imports a complete report from a trusted CI job at the same content
      Then Restore the result of the run, green or red, without running the tests or importing a review. Keep the report independent of access to the original artifacts.

    Scenario: Reject incompatible reports
      When An imported report is stale, incomplete, duplicated, foreign or has an invalid artifact path
      Then Reject it before updating any result. Never overwrite an existing file when exporting.

    Scenario: Merge parallel work
      When Two clones have updated the same pass history
      Then Join them in the ref refs/probata/ledger as each write shares it, with no conflict to resolve. Keep passes from both sides.
