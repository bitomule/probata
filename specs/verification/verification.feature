@bazel
Feature: Verification

  Scenario: Adequacy is judged on demand
    When A validator runs `probata judge <ref> met|unmet --kind adequate` on a rule or event whose tests all pass
    Then Print the verdict, the fingerprint of the tests and runner selection it rests on and what was read, exit 1 when it is unmet, and write nothing: no ledger entry and no local record. Validate, status, context and graph never list adequacy and never wait for it: a unit is passed when its methods, its judgments and, for a parent, its composition are. Before every test passes the review is refused. A validation that runs removes the `adequate/` folders an earlier version recorded and names each one.

  Scenario: A rule is proved by tests, judgments or both
    When A rule is proved by the tests an extension runs, by judgments, or by both
    Then Require all of them, and list each one in validate, before any extension is installed too. A test names no judgment and a judgment needs no mark. None ranks above another: the reviewer judges whether the combined evidence demonstrates the rule.

  Rule: Reviewers can distinguish current results from work still to do

    Scenario: Only requested results count
      When A runner returns results for a batch of checks
      Then Reject the whole response if a check appears twice or was never requested. A missing result leaves that check pending even if it passed earlier.

    Scenario: Verify current inputs
      When A runner needs an input that counts and a rule to produce a result
      Then Report an unreadable project if the required input is missing on disk. Refuse to credit a run if the rule changes during execution.

    Scenario: Run the selected tests again
      When A developer changes which tests a runner selects
      Then Rerun the affected checks, even if the marked files stayed the same; once they pass the rule is valid again.

    Scenario: Machine events are checks
      When A project declares a machine
      Then Each of its events is a check, marked as component/Machine/event and run like a rule, by the only installed extension or by the one the machine names in `verify`. A judgment in `verify` is P119.

    Scenario: Manual checks are reminders
      When A rule requires only manual verification
      Then Show the reminder without blocking automated validation or strict status. Never record a pass in the ledger.

    Scenario: Overlapping runs keep each other's passes
      When Two runs of one project share a ledger, and one passes a check that the other found pending and has not started
      Then The other reads the ledger again before the checks of each runner, leaves that pass as it is and does not run the check again. A run with `--all` runs it all the same. A check with a result that a run starts over is incomplete until it finishes, so one cut short is never left passed.

  Rule: People and agents judge what tests cannot

    Scenario: Four judgments are built in
      When A rule is tagged `@agent`, `@person`, `@capture` or `@video`
      Then `@capture` and `@video` look at evidence files and an agent judges them, unless `[judge.capture]` or `[judge.video]` says `by = "person"`; `@agent` and `@person` are judged by that judge. No table is needed, and none runs anything: a machine does not list one (P119).

    Scenario: Rules say what is judged and on what
      When A rule is tagged with a judgment
      Then The rule gives `criteria`, a nonempty list of texts that say what the judge checks (P123), and for a capture or a video `evidence`, the files to look at (P124). Criteria without a judgment is P123 and evidence without a capture or a video is P124.

    Scenario: Record a judgment
      When A judge runs `probata judge <ref> met|unmet --method agent|person|capture|video --by agent|person --reasoning <text>`
      Then Refuse a judge other than the one of that judgment. Record the verdict at a fingerprint of the rule's meaning and criteria, the kind of judgment, its judge and the evidence files it names. An evidence file that counts but cannot be read is named by validate, which lists the judgment as missing, and recording it is refused, even when the other evidence files are readable. Validate lists the judgment until it is recorded, again when any of those changes, and as failed while it is unmet. Pending judgments do not hold back the adequate review of the rule's tests.

    Scenario: A code judgment rests on the code it reads
      When An agent or a person judges a rule, and a file changes
      Then Its fingerprint also rests on the content of the files marked `implements:` the rule, its component or a parent rule. A change to one of those files reopens the judgment, and a change to a file that neither is one of them nor cites the rule leaves it valid. Validate lists those files for the judge to read.

    Scenario: A code judgment needs code to read
      When An agent or a person judges a rule that has no code to read: no file is marked as implementing it, its parent or its component
      Then The specs stay valid before the code exists. Validate lists the judgment as missing, saying there is no code to read, and recording it is refused until there is. A file it reads that git still tracks but that cannot be read from disk, even when the other files it reads are readable.

  Rule: Results say what they rest on

    Scenario: Entries keep their inputs
      When Probata records a pass, a judgment or a composition review
      Then Its fingerprint is the digest of a list of inputs, each a role (meaning, method, test, implementation, contract, evidence, document…), an id (a path, a name or `rule`) and a digest, never content. This clone keeps that list outside the ledger, so the ledger that every clone shares holds only fingerprints. A child counts in its parent's review by its meaning, so renaming it keeps the review.

    Scenario: A change reopens every test of its component
      When A rule, a file that implements the component or one of its rules, or a file of its tests changes
      Then Every check that tests prove in that component reopens, and none of another component does. The only link between code and a component is an `implements:` mark: moving or renaming a marked file reopens nothing, and a file without one is in no component.

    Scenario: A review rests on the components its own depends on
      When A component that another one names in `depends` changes its rules, its implementation or its tests
      Then The composition reviews of the component that names it reopen. Those of a component that only reaches it through another one do not, and neither do its tests.

    Scenario: A global file reopens every test
      When A file that `global` in `probata.toml` names or matches (the toolchain, `MODULE.bazel`, a `.bzl`) changes, is added or is removed, or the list does
      Then Every check a runner runs reopens, of every component, and says `global` and the file as the reason. No judgment and no composition review does: those reopen by what they cite. A pattern that matches no file stops validate and names it. A project that declares none keeps every result it had.

    Scenario: Validate says why
      When A check, a judgment or a composition review is stale and validate runs with `--why`
      Then Each stale item lists what was added, removed or changed since its newest entry, as `added|removed|changed <role> <id>`; with `--json` every item carries the same list as `changed`. For a check that a test proves the list is that of its component. The list comes from what this clone recorded: a result another clone or an earlier version recorded says so.

    Scenario: Other components count through their contracts
      When A rule's component depends on another component
      Then A change to the other component's boundaries or the contract files they name reopens the checks of the rule's component; a change to its code does not, and reopens only the composition reviews. A contract that is not a file that counts, or that cannot be read, stops validate and names it, so no result rests on it. For a rule an extension runs, the package's own files and the files its selectors match count as well, except with Bazel.

    Scenario: A file nobody claims changes no check
      When A file marks no rule, no `implements:` mark names it, and no global pattern, runner pattern, package or package selector matches it
      Then It is in no component's state, for a direct runner and for an extension method alike: adding, editing or removing it reopens no check, judgment or composition review. A check rests only on what is declared to matter to it.

    Scenario: A rule checked with Bazel rests on its own
      When The Bazel extension runs the tests of a rule, and a build file its selectors match, or a file of the extension, changes
      Then It reopens no check: the state of the component holds the files that mark it or its rules, the files of its tests and the runner, and Bazel decides what a change reaches. A rule any other package runs still rests on its selected files and its own files.

    Scenario: A controlled change reopens only what it touches
      When One thing changes after every check, composition review and judgment was recorded
      Then Changed production code, a changed test file, a changed rule or a changed asset reopens the checks of the components it belongs to; a changed child reopens its parent's review too; a comment in a spec or a file nothing rests on reopens nothing; a lost mark leaves its check untested; and validating again right after recording reopens nothing.

  Rule: A convention is checked on every rule that follows it

    Scenario: One check on each rule that follows it
      When A convention is proved by tests and rules rest on its ADR
      Then It is one check on each of those rules, named `<convention>[<runner>]@<rule>` and recorded in the ledger of the convention's component at `conventions/<convention>/<runner>/<rule>.json`. Its fingerprint rests on the convention, its ADR, the rule it is on, the tests that cite that rule, its `implements:` code and the runner, so a change to one rule's tests reopens only the checks on that rule, and renaming that rule keeps its results.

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
      Then It is one judgment on each of those rules, recorded in the ledger of the convention's component at `conventions/<convention>/<judgment>/<rule>.json`. `validate` lists each pending one with the rule it is on and what the judge reads: the convention, its criteria, the rule, each mark of a test that cites it and its `implements:` code. Its fingerprint and its ledger entry rest on the convention, its criteria, its ADR, the rule, those tests and that code, so a change to one rule's tests or code reopens only the judgment on that rule.

    Scenario: Judge a convention on one rule
      When A validator runs `probata judge <convention> met|unmet --method agent|person --by <judge> --on <rule>`
      Then The verdict is recorded for that convention on that rule alone, and the convention passes once its judgment on every rule is met; an unmet one fails the convention on that rule while the rule keeps its own state. Without `--on`, or with a rule the convention does not apply to, the judgment is refused and names the rules it applies to. A rule with no test that cites it and no code is refused until one exists, and a convention no rule rests on has nothing to judge and cannot pass.

  Rule: A judgment rests on the instructions its judge follows

    Scenario: Instructions are part of the fingerprint
      When `[judge.<kind>]` names an `instructions` file in `probata.toml`
      Then The content of that file is an input of the fingerprint of every judgment of that kind, so changing the instructions reopens them. A kind with no `instructions` fingerprints as before. A file that cannot be read makes the judgment missing.

    Scenario: The model that judged is kept, not fingerprinted
      When A judgment is recorded with the model that judged it
      Then The model is stored in the judgment entry of the ledger and shown by validate. Entries recorded without one still read, and judging again with another model does not reopen anything.
