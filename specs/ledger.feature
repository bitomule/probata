Feature: Ledger

  @unit
  Scenario: Every program that links Probata reads the same ledger
    When Two programs record and read the same ledger, and another dependency of one of them turns on serde_json's `preserve_order` feature
    Then Both compute the same fingerprints and write the same ledger bytes, so what one records as valid the other reads as valid: every fingerprint digests JSON with the keys of each object sorted at every depth and arrays in their order

  Rule: Merging branches keeps recent passes and preserves objections

    @unit @cli
    Scenario: Keep recent passes from both branches
      When Git merges two histories of passing tests
      Then Alternate entries from the two histories, starting with ours and reading each newest first. Keep the first eight distinct fingerprints at most.

    @unit @cli
    Scenario: A rejection survives a conflicting approval
      When One branch accepts the evidence and another rejects it for the same fingerprint
      Then Keep one unmet verdict and preserve evidence from both branches, regardless of merge direction.

    @unit @cli
    Scenario: Refuse unknown ledger fields
      When Either side of a ledger merge contains an unrecognised field, another format or a verdict Probata does not know
      Then Refuse the merge and leave our file untouched so the developer can resolve the conflict.
