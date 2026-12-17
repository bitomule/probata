Feature: Verification

  @unit @cli
  Scenario: Adequacy is judged on demand
    When A validator runs `probata judge <ref> met|unmet --kind adequate` on a rule or event whose automated methods all pass
    Then Print the verdict, the fingerprint of the tests and runner selection it rests on and what was read, exit 1 when it is unmet, and write nothing: no ledger entry and no local record. Validate, status, context and graph never list adequacy and never wait for it: a unit is passed when its methods, its judgments and, for a parent, its composition are. Before every automated method passes the review is refused. A validation that runs removes the `adequate/` folders an earlier version recorded and names each one.

  @cli
  Scenario: Projects name their own methods
    When A project declares methods with names of its own, plain or judged, and a rule lists several of them in `verify`
    Then Accept any kebab-case name without a built-in meaning or order, require every method the rule lists, and list each one in validate before any runner or extension is installed. No method ranks above another: the reviewer judges whether the combined evidence of the required methods demonstrates the rule.

  Rule: Reviewers can distinguish current results from work still to do

    @cli
    Scenario: Only requested results count
      When A runner returns results for a batch of checks
      Then Reject the whole response if a check appears twice or was never requested. A missing result leaves that check pending even if it passed earlier.

    @cli
    Scenario: Verify current inputs
      When A runner needs an input that counts and a rule to produce a result
      Then Report an unreadable project if the required input is missing on disk. Refuse to credit a run if the rule changes during execution.

    @cli
    Scenario: Run the selected tests again
      When A developer changes which tests a method's runner selects
      Then Rerun the affected checks, even if the marked files stayed the same; once they pass the rule is valid again.

    @unit
    Scenario: Machine events are checks
      When A machine names the methods that verify it
      Then Each of its events is a check of each method, marked as component/Machine/event with the method, and run like a rule. A machine without methods is an error.

    @cli
    Scenario: Manual checks are reminders
      When A rule requires only manual verification
      Then Show the reminder without blocking automated validation or strict status. Never record a pass in the ledger.

  Rule: People and agents judge what tests cannot

    @unit @cli
    Scenario: Declare judgment methods
      When A project declares `method <name> judged capture|video|agent|person [by agent|person]`
      Then A capture or a video method looks at evidence files and is judged by an agent unless it says `by person`; an agent or a person method is judged by that judge. A judgment method takes no `uses` or runner, and a machine does not list one (P119).

    @unit @cli
    Scenario: Rules say what is judged and on what
      When A rule's verify lists a judgment method
      Then The rule gives `criteria`, a nonempty list of texts that say what the judge checks (P123), and for a capture or a video method `evidence`, the files to look at (P124). Criteria without a judgment method is P123 and evidence without a capture or video method is P124.

    @unit @cli
    Scenario: Record a judgment
      When A judge runs `probata judge <ref> met|unmet --method <name> --by agent|person --reasoning <text>`
      Then Refuse a judge other than the method's. Record the verdict at a fingerprint of the rule's meaning and criteria, the method, its judge and the evidence files it names. An evidence file that counts but cannot be read is named by validate, which lists the judgment as missing, and recording it is refused, even when the other evidence files are readable. Validate lists the judgment until it is recorded, again when any of those changes, and as failed while it is unmet. Pending judgments do not hold back the adequate review of the rule's tests.

    @unit @cli
    Scenario: A code judgment rests on the code it reads
      When An agent or a person method judges a rule, and a file changes
      Then Its fingerprint also rests on the content of the files marked `implements:` the rule, its component or a parent rule. A change to one of those files reopens the judgment, and a change to any other file leaves it valid. Validate lists those files for the judge to read.

    @unit
    Scenario: A code judgment needs code to read
      When An agent or a person method judges a rule that has no code to read: no file is marked as implementing it, its parent or its component
      Then The specs stay valid before the code exists. Validate lists the judgment as missing, saying there is no code to read, and recording it is refused until there is. A file it reads that git still tracks but that cannot be read from disk, even when the other files it reads are readable.

  Rule: Results say what they rest on

    @unit @cli
    Scenario: Entries keep their inputs
      When Probata records a pass, a judgment or a composition review
      Then Its fingerprint is the digest of a list of inputs, each a role (meaning, method, test, implementation, contract, evidence…), an id (a path, a name or `rule`) and a digest, never content. The newest entry of each ledger file keeps that list; older entries keep only their fingerprints. A child counts in its parent's review by its meaning, so renaming it keeps the review.

    @cli
    Scenario: Validate says why
      When A check, a judgment or a composition review is stale and validate runs with `--why`
      Then Each stale item lists what was added, removed or changed since its newest entry, as `added|removed|changed <role> <id>`; with `--json` every item carries the same list as `changed`. An entry recorded before Probata kept its inputs says so.

    @cli
    Scenario: Other components count through their contracts
      When A rule's component depends on another component
      Then A change to the other component's boundaries or the contract files they name reopens the rule's checks; a change to its code does not. A contract that is not a file that counts, or that cannot be read, stops validate and names it, so no result rests on it. For an extension method, the package's own files and the files its selectors match count as well.

    @cli
    Scenario: A file nobody claims changes no check
      When A file marks no rule, no `implements:` mark names it, and no runner pattern, package or package selector matches it
      Then It is in no entry, for a direct runner and for an extension method alike: adding, editing or removing it reopens no check, judgment or composition review. A check rests only on what is declared to matter to it.

    @cli
    Scenario: A controlled change reopens only what it touches
      When One thing changes after every check, composition review and judgment was recorded
      Then Changed production code reopens its rules' checks; a changed test file reopens the checks of every rule whose tests it holds; a changed child reopens its own check and its parent's review, not its siblings; a comment in a spec or a file nothing rests on reopens nothing; a changed asset reopens the rules that name it; a lost mark leaves its check untested; and validating again right after recording reopens nothing.

  Rule: A judgment rests on the instructions its judge follows

    @unit
    Scenario: Instructions are part of the fingerprint
      When A judgment method names an `instructions` file in `probata.toml`
      Then The content of that file is an input of the fingerprint of every judgment of the method, so changing the instructions reopens them. A method with no `instructions` fingerprints as before. A file that cannot be read makes the judgment missing.

    @unit
    Scenario: The model that judged is kept, not fingerprinted
      When A judgment is recorded with the model that judged it
      Then The model is stored in the judgment entry of the ledger and shown by validate. Entries recorded without one still read, and judging again with another model does not reopen anything.
