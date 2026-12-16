Feature: Boundaries

  @cli
  Scenario: A contract is a real file
    When Coverage reads the files that count
    Then A boundary `contract` that is not a file that counts is C014, reported where it is declared.

  Rule: Components say what crosses their boundaries

    @unit @cli
    Scenario: Declare a boundary
      When A component declares `boundary <id> { … }`
      Then The component is its provider. The boundary gives a `title`, its `consumers` (a component by name, or an outside consumer as text), what crosses it as `operations`, `events` and `data` (distinct kebab-case names, at least one), the `compatibility` it promises as text, and optionally its `contract` (a quoted path to the authoritative schema or protocol) and the `writers` that may write its data (components; the provider alone when it says none). A missing or malformed property, an unknown one, `writers` without `data`, or a repeated name is P140; a consumer or a writer that names no component is P141.

    @unit @cli
    Scenario: Rules say which crossings they promise
      When A rule gives `crosses: ["<boundary>/<name>", …]`
      Then Each entry names an operation, an event or a data item of a boundary of the rule's component, or `<component>/<boundary>/<name>` of another one, which needs `depends on` that component (P091). An entry that names nothing is P142.

    @unit @cli
    Scenario: A crossing without a rule is a warning
      When No rule crosses an operation, an event or a data item a boundary declares
      Then Check warns W111 at the boundary, naming the crossing, so every promise of a boundary has a rule that says what it does.

    @unit
    Scenario: Approval diffs name the boundary that changed
      When A boundary is renamed, or its properties change, since the baseline
      Then Its provider component is marked changed, and the previous value lists each boundary by its id with its properties, so a reviewer can tell which contract changed.

    @cli
    Scenario: Views and the graph show boundaries
      When A client reads the view or the graph of a component with boundaries
      Then Each boundary appears with its provider, consumers, crossings, writers, contract and compatibility, and each crossing lists the rules that cross it.
