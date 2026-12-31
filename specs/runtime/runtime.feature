@bazel
Feature: Runtime

  Rule: Automation can distinguish command results from diagnostics

    Scenario: Diagnostics stay out of JSON
      When A client enables PROBATA_TIMING=1 during validation
      Then Emit phase timings on stderr. Preserve the JSON and exit code. Disable timings for 0.

    Scenario: Distinguish errors from work
      When An agent calls the CLI
      Then Exit 1 for pending automated validation, 2 for an unreadable spec during validation or status or an unknown command and 0 for clean validation. The retired verify command exits 2 and names validate.

    Scenario: Help runs nothing
      When Any command is given --help or -h, or probata help names it
      Then Print that command's usage on stdout and exit 0 without reading or writing anything. probata --help and probata help list every command.

  Rule: A developer can start a project with one command

    Scenario: Initialise a project
      When A developer runs init in a folder without specs/probata.toml
      Then It writes specs/probata.toml, whose comments say what it may hold, and an example feature with no tags that passes check, and the same call in a folder with specs/probata.toml refuses with a failure and leaves every file as it was.

  Rule: Validation reads only what changed

    Scenario: A file read once is not read again
      When A clone validates again, in any of its worktrees
      Then It reads only the files whose content it had not read, and finds in every file what reading all of them finds.

    Scenario: A damaged cache changes no answer
      Given What the clone keeps of earlier validations is altered, cut short or removed, or git is told not to look at a file
      When The project is validated
      Then The answer is the one of reading every file.

    Scenario: A change is followed from the last validation
      Given A validated project
      When Files change, are added, moved, removed or committed, or a result is recorded or taken out of the ledger
      Then Listing what is left evaluates only the components the change reaches and gives what validating the whole project gives.

    Scenario: What the last validation cannot answer is validated whole
      Given A validated project
      When A spec, an ignore file or how tests run changes, or a file marks a component that does not exist
      Then The whole project is validated again.

    Scenario: A new worktree starts from what the clone validated
      Given A validated project
      When A worktree is added to the clone and what is left is listed there
      Then It gives what the first one gave without evaluating every check.

  Rule: A merge is validated before it happens

    Scenario: What two branches cross is pending in their merge
      Given Two branches that each passed on their own
      When validate --merge-with names one of them from the other
      Then It lists what is not valid in the merge of the two: the judgments and runs apart that rest on what each one changed, and the complete run of the merged content, as one item, only when the two sides cross: both changed one component, or either one changed a global file or how the tests of the complete run are run. It exits 1 while anything automated is pending or failed, and 0 when nothing is. Listing checks nothing out.

    Scenario: Two branches that do not cross need no run of their merge
      Given A branch checked out that holds a green complete run, and another one, where no component was changed by both and neither changed a global file or how the tests of the complete run are run
      When validate --merge-with names the other
      Then The complete run is not listed, though no run passed at the merged content, and whether or not the other side holds a green run. A side changes a component with its rules, the files that implement it, the files of its tests, or a contract of a component it depends on. Without a green run on the branch checked out, the complete run is listed even if the two sides do not cross. A run apart is listed when the merge holds no pass for it at the files and settings it rests on there. Once merged, that content is not verified until a complete run passes at it.

    Scenario: What is pending runs on the merge
      When validate --merge-with runs what is pending
      Then The checks run in a temporary checkout of the merge, which is removed at the end whatever they gave, and their passes count once the merge happens. No branch, index or tracked file of the work tree changes, and a change not committed is not part of the merge.

    Scenario: A conflict is an error
      When The two sides conflict, or the revision does not exist
      Then It exits 2 and runs nothing. A conflict names the files.
