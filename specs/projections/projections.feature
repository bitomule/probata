Feature: Projections

  Rule: Developers can trace a file to its rules and tests

    @cli
    Scenario: Account for text that counts
      When A developer asks which files the specs cover
      Then Count the files that count, but list only readable text outside specs. Show the component each file implements, exemption reasons, citations and lines.

    @cli
    Scenario: Keep the text report short in a large project
      When A developer asks for the text coverage of a project with thousands of files without a spec
      Then Each tier of the deletion test names at most ten files and says how many more there are; `--json` still lists every file.

    @cli
    Scenario: Trace the exact citation
      When A file that counts cites a method, a rule and a machine event
      Then Return the file, line, reference and optional method for each citation. Count only direct marks on each event. Ignore lookalikes outside comments.

    @cli
    Scenario: Diagnose broken citations
      When A mark contains invalid characters or names a missing rule
      Then Warn with C008 for invalid characters and fail coverage with C003 for an unresolved reference. Locate both at the offending lines and keep valid marks.

    @cli
    Scenario: Explain what a file belongs to
      When The selected files include code that says `implements:`, a watched file and a file without any spec
      Then List every rule of the component the file implements, only affected rules of the watcher, their decisions and dependencies, and the uncovered files. Distinguish implementing from watching.

    @cli
    Scenario: Find the proof from a test
      When A test names one method of a rule that requires two
      Then Show the cited rule, both required methods, the test path and its current status in context. Include its sibling rules only when selecting the whole component.

    @cli
    Scenario: Inspect shared method evidence
      When Two methods use the same test file with different runners
      Then Expose each method with its own runner, lines and execution state in graph. Changing the rule reopens that file once in both comparison outputs.

    @unit @cli
    Scenario: See the conventions that apply
      When An agent asks the context of a rule, of its component or of the files that implement it
      Then Each rule lists the conventions that apply to it, with their title, their text, their methods and the state of their checks on that rule, and the component that owns a convention lists it with every rule it is checked on. `probata.context/0` only gains fields.
