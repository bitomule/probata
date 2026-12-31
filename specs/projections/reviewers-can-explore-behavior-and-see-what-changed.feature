@spec:projections.reviewers-can-explore-behavior-and-see-what-changed @bazel
Feature: Reviewers can explore behavior and see what changed

  Scenario: Connect the graph
    When A client opens the graph of a Git project
    Then Connect rules to test files and decisions in both directions. Keep what each rule needs and source locations on the rules. Show the same verification state and explanation as status.

  Scenario: Zoom in on a rule
    When A client selects a rule reference in view
    Then Keep the component overview and show only the selected rule. Preserve its properties and source location.

  Scenario: Draw machine transitions
    When A machine event moves a record from its initial state to a final state
    Then Group the transition under the event reference in graph. Show the same transition in view with its source line and the initial and final states.

  Rule: Reviewers can see which changes invalidate earlier results

    Scenario: Scope changes from the merge base
      When A developer asks for changed context against a branch that has diverged
      Then Include changes on the current branch since the common ancestor and staged and unstaged edits. Exclude changes unique to the other branch and untracked files. Reject an unknown revision.

    Scenario: Compare rule meanings
      When A developer opens graph or view against a Git revision
      Then Distinguish new, changed, removed and unchanged rules with matching counts. Ignore layout edits, retain removed content and report old values only for changed fields. Leave the working tree and index intact. Only `was.description` may accompany an unchanged item.

    Scenario: Tell a move and a rename from a change
      When A rule keeps its meaning under a new title, or keeps its title and meaning under another parent or component
      Then Mark it `renamed` or `moved` with its old reference in `was`, never as one removed and one new rule. A parent's rename renames its children. A new title with a new meaning is a removed and a new rule. Counts of rules give `moved` and `renamed`.

    Scenario: Tell a moved decision from a new one
      When An ADR keeps its ID, status, title, body and supersedes links in another component, and rules that rest on it move too
      Then Mark the ADR `moved` with its old reference in `was`, and each of those rules `moved` or `renamed`, whether they name the ADR by its ID or with its component. An ADR with other content, or a copy of one that stays, is new. A rule that stays and names the ADR at its new reference is changed. Counts of ADRs give `moved`. What the change reopens is the same as when both were marked removed and new.

    Scenario: Compare rules and decisions
      When A rule's condition and an ADR change in an existing component
      Then Mark the changed rule and ADR in both graph and view with their previous fields. Count each change once and leave unrelated machine events unchanged.

    Scenario: Explain what invalidates a result
      When The complete run and a run apart have passed
      Then Show in context the run apart and the judgments a change to a file would reopen, and nothing else: no rule is listed for the complete run.

    Scenario: Compare runner configuration
      When A setting of a runner that declares `inputs` changes without editing any rule
      Then List its run under reopens, for a test selection change and for a timeout change alone. A setting of any other runner lists nothing.

    Scenario: Name the rules whose text changed without their tests
      When Graph or view compares with a revision, and the meaning of a rule or of a machine event changed since then while no file that cites it with `spec:` did
      Then List it under `untouched_tests` with the files that cite it, and warn of it on stderr. It compares files and reads no language. It is a warning: no exit code changes and nothing is reopened. A rule with no test, a new one, and one that only moved or was renamed are not listed.

    Scenario: Explain specs and scenarios in prose
      When A feature, a rule or a scenario has description lines that are not `Key: value`
      Then Give them as `description` on the component or rule in graph and view.

    Scenario: Show earlier prose without calling it a change
      When Only the prose of a component or rule differs from the baseline
      Then Keep its mark and the counts, give the earlier text in `was.description`, and reopen nothing.

    Scenario: Name the steps a change adds and removes
      When The `Given`, `When` or `Then` steps of a changed rule differ
      Then List each step in order as added, removed or unchanged in `step_changes`.

    Scenario: Count changes by component
      When Graph or view compares with a revision
      Then Give each component its counts of rules, events and decisions, which add up to the totals.

    Scenario: Name the judgments a change reopens
      When A change to the specs makes a judgment of a rule pending
      Then List it under `reopens.judgements` with the rule, the judgment and who judges, and for a convention the rule it is judged on.

    Scenario: Keep a removed state machine whole
      When A state machine of the baseline is gone
      Then Give it in graph and view with its states, marked removed.
