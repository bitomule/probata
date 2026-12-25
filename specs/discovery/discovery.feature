Feature: Discovery

  @cli
  Scenario: Index implementation links
    When A file that counts declares the components or rules it implements
    Then Keep implementation links distinct from tests. Resolve all references, reject unknown ones and reopen affected checks on edits, renames or removals. A rebuilt local index must give the same answer.

  @cli
  Scenario: Inherit implementation inputs
    When A parent or component is linked from production code
    Then Include its inputs for every descendant, expose them in the graph and keep the design review separate from the code of its own component. Reopen composition when a direct child contract changes.

  Rule: Validation finds the right specs and follows edits to their tests

    @cli
    Scenario: Prefer the project specs
      When The project has a specs directory and a separate demo outside it
      Then Validate only the project specs by default. An explicit path selects the demo instead.

    @cli
    Scenario: Match each method independently
      When One rule requires two methods
      Then A test mark links only the named method. Neither a bare reference nor a mark for the other method can satisfy a missing link.

    @cli
    Scenario: Follow edits to tests
      When A developer edits or deletes a test without staging the change
      Then On the next validation, report the current links and line numbers. Exclude files that do not count, such as those a `.gitignore` or `.probataignore` ignores.

  Rule: A mark inside a Markdown section binds only that section

    @unit
    Scenario: A mark under a heading binds that section
      When An `implements:` mark sits in a Markdown file under a heading
      Then The mark binds the text of that section, from its heading to the next heading of the same level or a higher one, with its subsections. The section is named by the titles of its headings, as `docs/design.md#States > Closing`, in `context`, `coverage` and the reasons a check reopens. Editing the section reopens what rests on it, and editing another section of the file does not.

    @unit
    Scenario: A mark before the first heading binds the whole file
      When An `implements:` mark sits in a Markdown file before its first heading, or in a file that is not Markdown
      Then The mark binds the whole file, as before: any edit to the file reopens what rests on it.

    @unit
    Scenario: A hash inside a code block is not a heading
      When A Markdown file holds a fenced code block with lines that start with `#`
      Then Those lines do not open or close a section.
