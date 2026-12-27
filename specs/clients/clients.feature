Feature: Clients

  Rule: Reviewers can inspect changes and their evidence offline

    @bazel
    Scenario: Offline renderer inputs
      When A reader downloads the standalone web clients
      Then Provide a local file picker, drop target and optional companion script for views or graph data as appropriate. Bundle a marked graph with consistent component and test links. Require no remote scripts.

    @manual
    Scenario: Read a component offline
      When A reader opens the views page with the shop example
      Then Check component navigation, rule properties, decisions, glossary and legible state transitions against the views walkthrough in docs/contracts/clients.md.

    @manual
    Scenario: Review a change offline
      When A reviewer opens the bundled marked graph
      Then Check the three zoom levels, state labels, reopened work and before and after differences against the review walkthrough in docs/contracts/clients.md.

    @manual
    Scenario: Link to one rule
      When A reviewer opens a rule's detail and copies its link into a chat or pull request
      Then Opening that link in the same page with the same graph loads the page on that rule's detail, whatever tab was last open, as the review walkthrough in docs/contracts/clients.md describes.

    @bazel
    Scenario: Read architecture decisions
      When A new ADR replaces a decision
      Then Complete title, body and supersedes independently of braces in multiline text. Navigate to the superseded decision. Offer rests on with local or dependency references to standing decisions. Show titles, bodies and replacement references on the offline pages.

    @bazel
    Scenario: Read rule contracts
      When A reader opens a titled rule in the views or review page
      Then Show the human title, condition, outcome and what proves it, in order. In review detail, show earlier values for changed properties and distinguish manual reminders from tests.

    @bazel
    Scenario: Inspect the evidence of a rule
      When A reviewer opens a rule whose tests share a file with another rule
      Then Show only that rule's evidence, under what runs its tests or judges it. Include file, lines, runner, execution state and any artifact paths, digests and availability. Identify missing links separately from manual checks and render paths as text.

  Rule: A second agent can challenge the evidence before accepting a rule

    @bazel
    Scenario: Validation skill interface
      When An agent loads the probata-validation skill
      Then Provide discovery metadata, instructions for all six validation item kinds and command templates for both kinds of judgement between initial and final validation.

    @manual
    Scenario: Independent evidence review
      When An agent uses the skill on a rule covered by tests, a judgment and a manual reminder
      Then Check that the agent keeps authoring and validation separate, challenges the combined assertions, records a single justified verdict for the rule and relays the manual reminder without claiming a pass.
