@bazel
Feature: Conventions

  Rule: A convention is checked on every rule that follows it

    Scenario: One check on each rule that follows it
      When A convention is proved by tests and rules rest on its ADR
      Then It is one check on each of those rules, named `<convention>[<runner>]@<rule>`, which runs in the complete run or, for a runner that declares `inputs`, in its run apart. The ledger keeps no result for each one.

    Scenario: A convention passes with the tests that follow it and fails with one that breaks it
      When The runner of a convention checks each rule's tests and code
      Then The convention passes once every check on every rule passes. A test that breaks it fails the check on its rule only, and the convention with it, while the rule keeps its own state.

    Scenario: A convention without subjects cannot pass
      When No rule rests on the ADR a convention applies to
      Then `check` warns W117, naming the convention and the ADR. The check of the convention is an `untested` item that says no rule rests on that ADR, nothing runs, and the convention is not verified.

    Scenario: Validate, status and coverage show each convention check
      When A project has a convention
      Then `validate` lists each pending check with the rule it is on (`on`), what it reads (the convention, the rule, each test mark and the code) and its state; `status` gives the convention a row with each check, its rule and its state (`checks`); and `coverage` lists every convention with each check, the tests and code it reads and its state.

    Scenario: An agent judges a convention on each rule that follows it
      When A convention is tagged `@agent` or `@person` and rules rest on its ADR
      Then It is one judgment on each of those rules, recorded in the ledger of the convention's component at `conventions/<convention>/<judgment>/<rule>.json`. `validate` lists each pending one with the rule it is on and what the judge reads: the convention, its criteria, the rule, each mark of a test that cites it and its `implements:` code. Its fingerprint and its ledger entry rest on the convention, its criteria, its ADR, the rule, those tests and that code, so a change to one rule's tests or code reopens only the judgment on that rule. A convention tagged `@capture`, `@video` or `@manual` is one judgment or reminder of the convention itself, not one on each rule.

    Scenario: Judge a convention on one rule
      When A validator runs `probata judge <convention> met|unmet --method agent|person --by <judge> --on <rule>`
      Then The verdict is recorded for that convention on that rule alone, and the convention passes once its judgment on every rule is met; an unmet one fails the convention on that rule while the rule keeps its own state. Without `--on`, or with a rule the convention does not apply to, the judgment is refused and names the rules it applies to. A rule with no test that cites it and no code is refused until one exists, and a convention no rule rests on has nothing to judge and cannot pass.
