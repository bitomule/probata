@bazel
Feature: Verification

  Scenario: Adequacy is judged on demand
    When A validator runs `probata judge <ref> met|unmet --kind adequate` on a rule or event whose tests all pass
    Then Print the verdict, the fingerprint of the tests and runner selection it rests on and what was read, exit 1 when it is unmet, and write nothing: no ledger entry and no local record. Validate, status, context and graph never list adequacy and never wait for it: a unit is passed when its tests and its judgments are. Before every test passes the review is refused. A validation that runs removes the `adequate/` folders an earlier version recorded and names each one.

  Scenario: A rule is proved by tests, judgments or both
    When A rule is proved by the tests an extension runs, by judgments, or by both
    Then Require all of them, and list each one in validate, before any extension is installed too. A test names no judgment and a judgment needs no mark. None ranks above another: the reviewer judges whether the combined evidence demonstrates the rule.

  Scenario: A group is proved by the tests of its rules
    When A rule has child rules, or a rule of a group is added, changed, renamed or moved
    Then Nothing asks whether the children cover the group: validate, status, context, graph and what `--against` says a change reopens list no review of it, and `probata judge --kind composition` is refused and records nothing. The group has the worst state of its own checks and its children, so it is passed when all of them are. What it promises itself, with a `When` and a `Then` of its own, needs a test of its own.

  Rule: Reviewers can distinguish current results from work still to do

    Scenario: Only requested results count
      When A runner returns results for a batch of checks
      Then Reject the whole response if a check appears twice or was never requested. A missing result leaves that check pending even if it passed earlier.

    Scenario: Verify current inputs
      When A runner needs an input that counts and a rule to produce a result
      Then Report an unreadable project if the required input is missing on disk. Refuse to credit a run if the rule changes during execution.

    Scenario: Run the selected tests again
      When A developer changes which tests a runner selects
      Then The content is another one, so the complete run is pending; for a runner that declares `inputs`, its run apart is. Once it passes, the rules are valid again.

    Scenario: Machine events are checks
      When A project declares a machine
      Then Each of its events is a check, marked as component/Machine/event and run like a rule, by the only installed extension or by the one the machine names in `verify`. A judgment in `verify` is P119.

    Scenario: Manual checks are reminders
      When A rule requires only manual verification
      Then Show the reminder without blocking automated validation or strict status. Never record a pass in the ledger.

    Scenario: Overlapping runs keep each other's passes
      When Two runs of one project share a ledger, and one records its complete run while the other has not started
      Then The other reads the ledger again before it starts and, at the same content, runs nothing. A run with `--all` runs all the same. A run that starts over takes out the line it replaces, so one cut short is never left passed.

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
      When Probata records the pass of a run apart or a judgment
      Then Its fingerprint is the digest of a list of inputs, each a role (meaning, method, test, code, evidence, document…), an id (a path, a name or `rule`) and a digest, never content. This clone keeps that list outside the ledger. The ledger that every clone shares holds the fingerprint and, for a judgment, its verdict, the evidence files of a capture or a video and the model that judged, when given. The line of a complete run has no list: it rests on the content of the whole project.

    @decision:a-green-run-proves-the-tests-of-a-commit
    Scenario: A green run proves every rule with a test
      When A test file cites each rule with `spec:`, and the complete run of the tests passes at the present content
      Then Every one of those rules and machine events whose tests are part of the complete run is proved by them at once: only a judgment it also needs can still be missing. The mark only links the rule to the file of its test. The complete run is every test of the runners without `inputs`: with the Bazel extension every test target, cited by a rule or not; with any other runner every check it runs. A rule that needs a test and that no test cites stays untested whatever the run gives.

    @decision:a-green-run-proves-the-tests-of-a-commit
    Scenario: No change expires a rule with a test
      When The code, the test or the text of a rule changes
      Then For the tests of the complete run, validate lists one item, that run when none passed at the new content, and no rule while a test still cites it, whatever the number of rules or components the change touches. The runs apart and judgments that rest on what changed are listed on their own. No change leaves a rule `stale` for its tests: until the run passes, status says that the rule waits for it, or that it failed when its test did.

    @decision:a-green-run-proves-the-tests-of-a-commit
    Scenario: A red test validates no rule
      When One test of the complete run fails, or a runner answers without the result of a cited test
      Then The run is red and proves no rule. Status says `failed` for the rules that test proves, and validate lists them as `unmet` and names every test that failed, also those no rule cites; the other rules wait for a green run. Validating again at the same content runs the complete run again.

    @decision:a-green-run-proves-the-tests-of-a-commit
    Scenario: Two branches on one component reopen nothing
      When Two branches that each passed change different files of one component, and one merges the other
      Then No rule is reopened for its tests on either branch nor in the merge: the merge asks for one complete run of the merged content, because both changed that component. A judgment that rests on files both branches changed is asked for again.

    @decision:a-green-run-proves-the-tests-of-a-commit
    Scenario: Tests outside the complete run say what they rest on
      When A runner declares `inputs` in `probata.toml`
      Then Its tests are left out of the complete run and make a run apart, for tests that are slow or need a machine of their own. It rests on the tests that cite its rules, the files its settings match, the global files, its program and its settings: that run is pending again when any of them changes and never for another change, `validate --why` names what changed, and a green complete run does not prove its rules. A runner without `inputs` is part of the complete run.

    @decision:a-green-run-proves-the-tests-of-a-commit
    Scenario: A project without Bazel runs all its tests
      When A project whose runner is not the Bazel extension validates at a content no run passed at
      Then Every check of the complete run runs, those that passed at another content too: the ledger keeps no result for each test. A run apart runs only when it is pending. An extension that knows which tests to repeat may answer for the others from its own cache, as Bazel does.

    Scenario: A global file reopens every run apart
      When A file that `global` in `probata.toml` names or matches (the toolchain, `MODULE.bazel`, a `.bzl`) changes, is added or is removed, or the list comes to match other files
      Then Every run apart is pending and says `global` and the file as the reason; the complete run is pending as after any change. Being global reopens no judgment: those rest on what they cite. A pattern that matches no file stops validate and names it.

    Scenario: Validate says why
      When A run apart or a judgment is stale and validate runs with `--why`
      Then Each stale item lists what was added, removed or changed since its newest entry, as `added|removed|changed <role> <id>`; with `--json` every item carries the same list as `changed`. The complete run gives no list: any change of content asks for it. The list comes from what this clone recorded: a result another clone or an earlier version recorded says so.

    Scenario: A contract that cannot be read stops validation
      When A component depends on another one whose boundary names a contract that is not a file that counts, or that cannot be read
      Then Validate stops and names the contract, so no result rests on it. A change to the contract reopens no rule with a test.

    Scenario: A file nobody claims reopens no judgment
      When A file is not a spec, an ignore file, the program of a runner or a file of an extension, it holds no `spec:` or `implements:` mark, no global pattern or runner pattern matches it, and no rule, judge or boundary names it as an asset, evidence, instructions or contract
      Then Adding, editing or removing it reopens no judgment and no run apart.

    Scenario: A controlled change reopens only what it touches
      When One thing changes after the complete run and every judgment was recorded
      Then Changed code, a changed rule or a changed asset reopens the judgments that rest on it; no rule is listed for its tests while a test still cites it. Validating again right after recording reopens nothing.

  Rule: A judgment rests on the instructions its judge follows

    Scenario: Instructions are part of the fingerprint
      When `[judge.<kind>]` names an `instructions` file in `probata.toml`
      Then The content of that file is an input of the fingerprint of every judgment of that kind, so changing the instructions reopens them. A kind with no `instructions` fingerprints as before. A file that cannot be read makes the judgment missing.

    Scenario: The model that judged is kept, not fingerprinted
      When A judgment is recorded with the model that judged it
      Then The model is stored in the judgment entry of the ledger and shown by validate. Entries recorded without one still read, and judging again with another model does not reopen anything.
