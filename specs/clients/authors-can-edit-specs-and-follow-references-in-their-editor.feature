@spec:clients.authors-can-edit-specs-and-follow-references-in-their-editor
Feature: Authors can edit specs and follow references in their editor

  @bazel
  Scenario: Editor registration
    When VS Code reads the extension manifest
    Then Register the language client for `.feature` files, with the `probata.path` and `probata.roots` settings. Register no language and no grammar of its own: highlighting and formatting of Gherkin belong to a Cucumber extension.

  @manual
  Scenario: Editor experience
    When A person opens a workspace with the installed extension
    Then Check binary selection, live cross-file feedback on a `.feature` file and startup error guidance using the VS Code walkthrough in docs/contracts/clients.md.

  Rule: Edits and diagnostics stay in the right workspace

    @bazel
    Scenario: Language server session
      When A client starts probata lsp over standard input and output
      Then Exchange framed JSON-RPC messages. Advertise full text sync, hover, definitions and completion with the triggers in docs/contracts/clients.md. Reply null to unsupported requests, including formatting, and exit cleanly after shutdown.

    @bazel
    Scenario: Independent spec workspaces
      When Two nested roots define the same term and an unsaved file opens outside them
      Then Resolve each term in the most specific containing root. Analyze the outside buffer in its own folder. Closing an editor restores the disk version or drops an unsaved file.

    @bazel
    Scenario: Fresh diagnostics
      When A client opens, changes, saves or closes a file or reports a watched file change
      Then Publish current diagnostics per URI with source, severity, code, message and a zero-based range. Use the last full replacement. Clear obsolete errors even when the file disappears.

    @bazel
    Scenario: UTF16 editor positions
      When An editor sends a position after characters outside the Unicode basic multilingual plane
      Then Count UTF-16 code units for incoming completion and hover positions and for the bounds of diagnostics, keeping the reader's own character indexing internally.

  Rule: Authors can discover valid fields and jump to their definitions

    @bazel
    Scenario: Navigate symbols
      When A reader points at a tag, a `Rests on:` value or a reference between double brackets in a `.feature` file
      Then Return Markdown describing the named declaration and a file location at the start of its defining line: a decision, or a rule with its condition, outcome and what proves it. A tag that says what proves a rule describes it, and its location is the `[runner.<name>]` or `[judge.<kind>]` table or the descriptor of the extension; one with no settings has none. Return null for unknown names.

    @bazel
    Scenario: Contextual completion
      When A developer requests completion in a `.feature` file
      Then Use the line: after `@` offer what proves a rule and the keys `decision:`, `id:` and `spec:` (then the ADRs or the components); in a description before the first step offer its keys, after `Rests on:` the ADRs the component may cite and after `Crosses:` its crossings; inside double brackets the names a reference can take. Steps, titles and tables get no completion, and a `.feature` file is never formatted.

    @bazel
    Scenario: Complete what proves a rule
      When A developer writes a tag in a project with extensions installed and runners in `probata.toml`
      Then Offer each of them, the four judgments and `manual`, and resolve a tag to where it is set, even if a rule has the same name. Hovering a tag says what it does.

    @bazel
    Scenario: The same help for a program that links the library
      When A program that uses the library without the `cli` feature asks about a position in a `.feature` file, giving the model it read, the name of the file, the text it holds on screen, and the line and column counted from one in characters, as diagnostics give them
      Then It gets the completions the language server offers there and, for what is under the position, the same Markdown and the file and line that define it. It answers from that model and text, not from the files on disk. A file that is not a `.feature` gets none.
