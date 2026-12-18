@decision:specs-are-gherkin
Feature: Language

  @unit
  Scenario: A feature file is a component and its scenarios are rules
    When A folder holds a `.feature` file
    Then Read its `Feature` as a component whose id is the slug of its title, each `Scenario`, `Example` or `Scenario Outline` as a rule whose id is the slug of its title, and each `Rule` as a parent that groups the scenarios under it, whose `Background` is its `given`. `Given` steps are `given`, a data table after the step it belongs to; one `When` or `Then` step is a text and several are a list; an `Examples` table is `examples`. The keywords come in the language of the file's `# language:` line.

  @unit
  Scenario: A feature can be one rule of a component and name its rules
    When A feature is tagged `@spec:<component>.<name>`, a scenario or a rule is tagged `@id:<id>`, or a feature, a rule or a scenario is tagged `@decision:<id>`
    Then The feature is the rule `<name>` of `<component>`, its `Background` is that rule's `given`, its scenarios are the rules under it and its `Rule`s are rules one level further down, so a rule has three levels at most. `@id` is the id of the scenario or rule, so retitling it keeps its reference, its fingerprint and its ledger; a malformed id is G016. `@decision` is an item of `rests on`, inherited by the scenarios below. A `@spec` that is not `<component>.<name>` is G015.

  @unit
  Scenario: Tags name the methods that verify a rule
    When A feature, a rule or a scenario carries tags
    Then The tags that name a declared method are the scenario's `verify`, in the order of the feature, the rule and the scenario, each once; any other tag is not Probata's and is ignored. A scenario none of whose tags names a method has no `verify`: P113.

  @unit
  Scenario: A description carries what Gherkin has no syntax for
    When The description of a scenario, a rule or an `@spec` feature has lines written `Key: value`
    Then `Rests on`, `Criteria`, `Crosses`, `Assets` and `Evidence` give the property of that name, one item of its list per line. A rule's or an `@spec` feature's description may also give `When:` and `Then:`, the contract of the parent itself, since Gherkin gives a `Rule` no steps. Any other line is prose.

  @unit
  Scenario: A feature that says what Gherkin cannot is reported with its line
    When A `.feature` file is not Gherkin, has a background outside a rule, steps out of the order given, when, then, a doc string, or a table where it cannot go
    Then Report G001 for a file that is not Gherkin, G004 for a feature's background, G003 for steps out of order, G005 for a doc string and G006 for a table that cannot be one, each at its line of the file.

  @unit
  Scenario: A project file and a component file hold what a feature has no place for
    When A folder holds a `probata.toml`, a `<name>.toml` beside `<name>.feature`, or an `adr/<id>.md`
    Then `probata.toml` declares the project's methods and runners; the component file declares its `depends`, `exempt`, terms, boundaries and machines, in the order written; an ADR is Markdown whose front matter, between `---` lines or as TOML between `+++` lines, gives `title`, `supersedes` and `component`, and it belongs to the one component beside its `adr` folder. A TOML or Markdown file that has no feature to belong to is not read. A mistake is G010 to G014 at its line of the file.

  @unit
  Scenario: A typo in a tag or a key is a warning
    When A tag is not a declared method but is a typo away from one, or a description line is `Key: value` with a key a typo away from a real one
    Then Warn W115 or W116 at its line: Gherkin would read it as prose or as another tag. A tag or a line that is not close to a known name is silent.

  @unit
  Scenario: A rule's when and then may be lists of steps
    When A scenario has several `When` or `Then` steps
    Then Keep them in order as a list: each step is a nonblank text, and the placeholders of `examples` may be used in any of them.

  @unit
  Scenario: The files of a component are specs and not code a spec must answer for
    When Coverage counts the files of a project
    Then A `.feature` file, a `probata.toml`, a component's TOML file and an ADR the model was read from are specs: none is code that needs a spec.

  Rule: Authors can combine declarations and locate invalid inputs

    @cli
    Scenario: Assemble component declarations
      When A project splits a component across several `.feature` files
      Then Merge the declarations of every file of the component in file order, and enforce valid names, paths and distinct identifiers across declaration kinds. Methods and runners are declared once for the project, in `probata.toml`.

    @cli
    Scenario: Resolve vocabulary and references
      When A text cites local or external declarations between double brackets
      Then Resolve terms, rules, machines, events and ADRs after reading all files. Require dependencies for external names and warn on unused terms or dependencies.

    @cli
    Scenario: Check method rule shape
      When A scenario names its verification methods with tags
      Then Require exactly one nonblank when and then plus a nonempty list of declared method names. Reject repeated declarations and invalid runner settings.

    @unit @cli
    Scenario: Steps and examples
      When A scenario gives `Given` steps with tables, or an `Examples:` table
      Then Read the `Given` steps as an ordered list, each a text with an optional data table. A `Background` in a `Rule` gives a parent's steps: they come first in each of its children as their background, and a parent with only a background just groups its children. An `Examples:` table is `examples`: a header row and at least one more row. In a scenario outline, every `<name>` in its steps or tables names one of the columns (P122); without examples, `<name>` is plain text. Views and the graph give tables as rows of cells, never as flattened text, and a change to a parent's steps changes what its children mean.

    @unit @cli
    Scenario: Rules rest on approved assets
      When A rule gives `assets`, the approved design resources it must match
      Then Read `assets` as a non-empty list of paths or globs relative to the root, without `..` (P126). The content of every file that counts they match is part of what the rule means: a new version of an asset reopens the rule's tests and judgments, and a capture or a video judge reads the assets beside the evidence. A pattern that matches no file that counts stops validate and names the rule and the pattern. A file it matches that cannot be read leaves every check of the rule missing, naming the file, and recording a judgment is refused until it is back.

  Rule: Authors can describe state changes

    @cli
    Scenario: Validate machine transitions
      When A machine declares states and guarded transitions
      Then Expand each source separately. Require an initial state, known endpoints, distinct event-source-guard triples and no exits from final states. Warn on unreachable states and nonfinal dead ends.

  Rule: Replacing a decision preserves the original and its history

    @cli
    Scenario: Keep ADR prose intact
      When A human records an architecture decision as a Markdown file with a title in its front matter
      Then Require a nonblank title and body, read its metadata, preserve multiline prose and expose it in view and graph.

    @cli
    Scenario: Append decision replacements
      When A new ADR supersedes an earlier ADR
      Then Derive immediate successor links and effective status without changing old files. Resolve chains across files and components regardless of file order. Reject missing targets, self-links, cycles and competing replacements.

    @cli
    Scenario: Explain method rules with decisions
      When A titled method rule lists decisions it rests on
      Then Resolve a nonempty list of distinct decision references. Require dependencies for external decisions, reject unknown decisions, warn with W110 on a superseded one, naming its successor, and expose the rule title and links to clients.

    @cli
    Scenario: Protect committed ADRs
      When A contributor checks the current specs against a Git revision
      Then Report P125 when an ADR disappears or its title, body or predecessor changes. Accept newly appended successors without treating derived status changes as edits.

  Rule: Authors can reuse methods across files and find naming mistakes

    @unit @cli
    Scenario: Titles yield readable references
      When A developer writes a rule title
      Then Use the component and the title as its reference. Lowercase ASCII letters, write accented Latin letters without their accent, preserve digits and separate runs of letters and digits with one hyphen. A title with no letter or digit is P110.

    @unit @cli
    Scenario: Child rules extend their parent's reference
      When A rule is declared inside another rule
      Then Its reference is its parent's followed by the slug of its own title, `component/parent/child`, so two children with the same title under different parents are different rules. Moving a rule to another parent changes its reference.

    @unit @cli
    Scenario: Duplicate names identify both declarations
      When Two declarations in one component share the same rule identifier
      Then Reject the later declaration with P070 and point to the earlier one, even across files.

    @unit @cli
    Scenario: Renaming keeps marks and results
      When A developer renames a rule with `probata rename <ref> --title <title>`, or moves it and runs `probata rename <old ref> --to <new ref>`
      Then Write the new title in the `.feature` file (a rule tagged `@id:<id>` keeps its reference when retitled), rewrite every `spec:` and `implements:` mark and every double-bracket reference to the rule and its children, and move their ledger files, from the ledger of the old reference's component to the ledger of the new one's, so a rule can move to another component. References and titles are not part of a fingerprint, the reference inside a mark is not part of the file it marks, and a double-bracket reference is not part of the meaning of the rule that holds it, so a rename in one component leaves what had passed or been judged valid. A rule that moves to another component keeps its results only while the new component owns and runs the same files, because the fingerprints cover what the component owns.

    @unit
    Scenario: A refused rename writes nothing
      When A rename would move a ledger file onto one that already exists
      Then Refuse it, naming the existing file, before writing anything: the spec, every mark and the ledger stay byte for byte as they were.

    @cli
    Scenario: Resolve methods across files
      When A scenario is tagged with methods declared in `probata.toml`, or a machine lists them
      Then Accept each declared method regardless of file order. Reject an unknown or repeated name in a machine's list, and a method or runner declared twice, with P119; a tag that names no method is not Probata's (P113 when it was the scenario's only one).

  Rule: Authors can write a convention once for every rule that rests on a decision

    @unit @cli
    Scenario: Declare a convention
      When A rule's description has an `Applies to: <adr>` line
      Then The rule is a convention of that ADR: the model keeps the ADR as `component/adr`, and `view` and `graph` show it as the rule's `applies_to`. It names one ADR of its component or of one it depends on: an unknown ADR or a second `Applies to:` line is P096, another component's ADR without `depends` is P091, and a superseded one is W110, the codes of `Rests on`.

    @unit
    Scenario: A convention applies to the rules that rest on its decision
      When A convention applies to an ADR
      Then Its subjects are the rules of any component that rest on that ADR, by a `Rests on:` line or a `@decision:` tag, including the tag a scenario inherits from its `Rule` or `Feature`, in model order, except the convention itself and the other conventions of that ADR. They are computed from the specs alone, without reading any file, and neither the convention nor its subjects name a file.
