Feature: Repository

  @cli
  Scenario: Probata's own specs are clean
    When A change to this repository is tested
    Then `probata check specs` reports no error and no warning.
