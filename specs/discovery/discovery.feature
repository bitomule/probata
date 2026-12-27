@bazel
Feature: Discovery

  Scenario: Index implementation links
    When A file that counts declares the components or rules it implements
    Then Keep implementation links distinct from tests. Resolve all references, reject unknown ones and reopen affected checks on edits, renames or removals. A rebuilt local index must give the same answer.

  Scenario: Inherit implementation inputs
    When A parent or component is linked from production code
    Then Include its inputs for every descendant, expose them in the graph and keep the design review separate from the code of its own component. Reopen composition when a direct child contract changes.

  Scenario: A file belongs to one component
    When A file says `implements:` two components, or a file says nothing
    Then `check` and `coverage` fail with C002 at the first mark of the second component. Marks of one component and its rules are fine in one file, and a file without marks is no error: no owner is asked of it.

  Rule: Validation finds the right specs and follows edits to their tests

    Scenario: Prefer the project specs
      When The project has a specs directory and a separate demo outside it
      Then Validate only the project specs by default. An explicit path selects the demo instead.

    Scenario: A mark names its rule alone
      When A test cites a rule with `spec: component/rule`, and another one adds a method in brackets, the form before 0.11
      Then The first is a test of the rule, run by what runs that rule's tests. The second fails `check` with C015, at its line and with the mark to write, and stops `validate`, `status` and `judge`, so it is never taken for a missing test.

    Scenario: Follow edits to tests
      When A developer edits or deletes a test without staging the change
      Then On the next validation, report the current links and line numbers. Exclude files that do not count, such as those a `.gitignore` or `.probataignore` ignores.

  Rule: A mark inside a Markdown section binds only that section

    Scenario: A mark under a heading binds that section
      When An `implements:` or a `spec:` mark sits in a Markdown file under a heading
      Then The mark binds the text of that section, from its heading to the next heading of the same level or a higher one, with its subsections. The section is named by the titles of its headings, as `docs/design.md#States > Closing`, in `context`, `coverage` and the reasons a check reopens. Editing the section reopens what rests on it, and editing another section of the file does not.

    Scenario: A mark before the first heading binds the whole file
      When An `implements:` or a `spec:` mark sits in a Markdown file before its first heading, or an `implements:` mark in a file that is not Markdown
      Then The mark binds the whole file, as before: any edit to the file reopens what rests on it.

    Scenario: A document cites a rule without owning it
      When A Markdown file says `spec: component/rule`
      Then The mark is a citation: `coverage`, `context` and `graph` list the document or its section apart from the tests of the rule. It is no test, so a rule only documents cite is untested; it gives the document no component, and an edit to it reopens no test.

    Scenario: A judgment rests on the documents that cite its rule
      When A Markdown file cites with `spec:` a rule that is judged, and the file changes
      Then The section that holds the mark, or the whole file for a mark before its first heading, is an input of every judgment of the rule, and one of what the judge reads. Editing it reopens the judgment, and `validate --why` names it as `changed document <file#section>`; editing another section reopens nothing, and no test reopens either way.

    Scenario: A hash inside a code block is not a heading
      When A Markdown file holds a fenced code block with lines that start with `#`
      Then Those lines do not open or close a section.
