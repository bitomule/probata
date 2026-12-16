Feature: Runtime

  Rule: Automation can distinguish command results from diagnostics

    @cli
    Scenario: Diagnostics stay out of JSON
      When A client enables PROBATA_TIMING=1 during validation
      Then Emit phase timings on stderr. Preserve the JSON and exit code. Disable timings for 0.

    @cli
    Scenario: Distinguish errors from work
      When An agent calls the CLI
      Then Exit 1 for pending automated validation, 2 for an unreadable spec during validation or status or an unknown command and 0 for clean validation. The retired verify command exits 2 and names validate.

    @cli
    Scenario: Help runs nothing
      When Any command is given --help or -h, or probata help names it
      Then Print that command's usage on stdout and exit 0 without reading or writing anything. probata --help and probata help list every command.
