Feature: Protocol

  Rule: Projects can connect independent tools and check their results

    @cli
    Scenario: Link tests before installing tools
      When A project has declared its methods without configuring runners
      Then Distinguish a test awaiting execution from a missing mark even after a warm cache read. An exempt guide cannot fill a gap.

    @cli
    Scenario: Partition checks before running
      When A resolver omits a check, claims one twice, names an undeclared input or replies in another protocol
      Then Reject its plan without invoking a task for that method. Keep the affected checks pending.

    @cli
    Scenario: Exchange checks with independent tools
      When A project binds different methods to an executable
      Then Resolve each method with its own configuration and linked file locations. Send only the checks assigned to the task. Reserve inputs and timeout for the host.

    @cli
    Scenario: Combine the evidence
      When Two methods are required for one rule
      Then Keep the rule failed while one method fails and refuse an adequate review of it. Retry only the failed method; once both pass the rule is valid, and an adequate review on demand judges the combined evidence of both and records nothing.

    @unit
    Scenario: A convention check carries the files of the rule it is on
      When The host sends a runner a check of a convention
      Then The check keeps `id`, `rule`, `files` and `links`, and adds `convention`, the convention and its ADR, and `subject`: the rule it is checked on, its tests, each mark that cites it with its line, and its `implements:` code, apart. A check of a rule carries none of the new fields, so a runner of `probata.methods/1` keeps working.

  Rule: Reviewers can open evidence without committing recordings

    @cli
    Scenario: Keep artifact digests
      When A runner includes evidence files
      Then Reject missing files and paths outside the project. Store the digest of each valid artifact with the result.

    @cli @decision:separate-media
    Scenario: Browse evidence without committing media
      When A client opens a method result in the graph
      Then Expose each artifact path and digest. Mark missing or replaced artifacts unavailable, preserve the result and never copy the recording into the ledger or the run cache.

    @cli @decision:separate-media
    Scenario: Publish evidence automatically
      When A developer runs verify with no options
      Then Publish the complete method results and artifact references in an ignored local report. Never copy media or present an interrupted attempt as a complete run.

  Rule: Teams can reuse CI results and combine verification history

    @cli
    Scenario: Reuse a trusted CI run
      When A developer imports a complete report from a trusted CI job on identical inputs
      Then Restore each passing and failing method result without running the tests or importing a review. Keep the report independent of access to the original artifacts.

    @cli
    Scenario: Reject incompatible reports
      When An imported report is stale, incomplete, duplicated, foreign or has an invalid artifact path
      Then Reject it before updating any result. Never overwrite an existing file when exporting.

    @cli
    Scenario: Merge parallel work
      When Two clones have updated the same pass history
      Then Join them in the ref refs/probata/ledger as each write shares it, with no conflict to resolve. Keep passes from both sides.
