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

  Rule: A developer can start a project with one command

    @cli
    Scenario: Initialise a project
      When A developer runs init in a folder without specs/probata.toml
      Then It writes specs/probata.toml declaring the unit and manual methods and an example feature that passes check, and the same call in a folder with specs/probata.toml refuses with a failure and leaves every file as it was.

  Rule: Validation reads only what changed

    @unit
    Scenario: A file read once is not read again
      When A clone validates again, in any of its worktrees
      Then It reads only the files whose content it had not read, and finds in every file what reading all of them finds.

    @unit
    Scenario: A damaged cache changes no answer
      Given What the clone keeps of earlier validations is altered, cut short or removed, or git is told not to look at a file
      When The project is validated
      Then The answer is the one of reading every file.

    @unit
    Scenario: A change is followed from the last validation
      Given A validated project
      When Files change, are added, moved, removed or committed, or a result is recorded or taken out of the ledger
      Then Listing what is left evaluates only the components the change reaches and gives what validating the whole project gives.

    @unit
    Scenario: What the last validation cannot answer is validated whole
      Given A validated project
      When A spec, an ignore file or how a method runs changes, or a file marks a component that does not exist
      Then The whole project is validated again.

    @cli
    Scenario: A new worktree starts from what the clone validated
      Given A validated project
      When A worktree is added to the clone and what is left is listed there
      Then It gives what the first one gave without evaluating every check.

  Rule: A merge is validated before it happens

    @cli
    Scenario: What two branches cross is pending in their merge
      Given Two branches that each passed on their own
      When validate --merge-with names one of them from the other
      Then It lists what is not valid in the merge of the two: the tests of a component both changed, and the reviews that rest on what each one changed. It exits 1 while anything automated is pending or failed, and 0 when nothing is. Listing checks nothing out.

    @cli
    Scenario: What is pending runs on the merge
      When validate --merge-with runs what is pending
      Then The checks run in a temporary checkout of the merge, which is removed at the end whatever they gave, and their passes count once the merge happens. No branch, index or file of the work tree changes, and a change not committed is not part of the merge.

    @cli
    Scenario: A conflict is an error
      When The two sides conflict, or the revision does not exist
      Then It exits 2 and runs nothing. A conflict names the files.
