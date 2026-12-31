@bazel
Feature: Library

  Rule: Programs can use Probata as a library

    Scenario: Read from a folder, a commit or proposed files
      When A program reads the same spec texts from the folder on disk, from a git commit, or as proposed files laid over either
      Then The model, the diagnostics and the file names are the same from all three. A proposed file replaces, adds or removes the file of its name, and a commit is read through git without checking anything out.

    Scenario: A proposal reads only what the folder would
      When A proposal adds or replaces a file that reading the folder would not read once it is written: outside the spec paths, inside a hidden, `target` or `node_modules` folder, or that is not a spec file: a `.feature` file, a `probata.toml`, a `<name>.toml` beside its `.feature` or an `adr/*.md`
      Then That file is not part of the model nor of the files read, and a W114 warning names it. Reading the proposal gives the same model and files as writing it to disk and reading the folder, so a spec moved out of the spec paths leaves the model.

    Scenario: Reading runs and writes nothing
      When A program reads specs that name a runner, from any of the three sources
      Then No runner, extension or test starts, and no file of the project changes: running and recording are separate calls.

    Scenario: Run the checks of one component
      When A program runs the pending checks naming one component of a project that has others with pending or failing checks
      Then Only that component's checks run, and their results stay in this clone: they are not a complete run, so nothing reaches the ledger and the complete run is still listed as left. A component the specs do not declare is refused before anything runs.

    Scenario: List every check with its fingerprint
      When A program asks for the checks of a project whose rules and machine events are proven, pending, stale, judged and reminders
      Then It gets one entry for the complete run and one for each run apart, one for the tests and one for each judgment of each rule and event, with its subject, method, kind, state, evidence files and who judges it. Each judgment carries the fingerprint the ledger records it at and the files and settings it rests on, and each test the content of the run that proves it; one with no test, no runner, no evidence or only a reminder carries none. Those neither valid nor waiting for a run are exactly the items validate lists, in the same order. Nothing runs and no file changes.

    Scenario: Say which results the remote holds
      When A program asks for the checks of a project before and after its ledger reaches the remote
      Then Each check with a fingerprint says whether the remote's ledger, as the clone last read it, holds a result at that fingerprint. A stale check is not held. Without a remote no check says it.

    Scenario: Every operation without the command line
      When A program depends on the library without the `cli` feature
      Then It checks, lists what is left to validate, runs and records checks, judges, reads states, the graph, the views, the difference against a baseline and the context of some code, renames and joins two ledger versions, with no language server built in. The command line and the language server are the `cli` feature.

    Scenario: Leaves the JSON of the program alone
      When A program that writes JSON objects with serde_json depends on the library
      Then Its objects keep the key order they had without Probata: the library turns on no serde_json feature, such as `preserve_order`, that would change how every object of the program is ordered and hashed

  Rule: Check warns when two runners would run the same tests

    Scenario: Two runners that run the same
      When Two runners name the same program with the same settings, and those settings say what it runs
      Then Check warns W113 at the second one: each pass would run the same tests twice. Runners that have no settings but `inputs` and `selectors` run only the tests of the rules that name each, and are not reported.

  Rule: Check fails on components too large to validate alone

    Scenario: Too many implementing files
      When More than 100 files say `implements:` one component or its rules
      Then Check fails with P150 at the component, with the number of files. A component at 100 files passes.

    Scenario: A file that is an input of too many components
      When One file implements or tests more than 3 components
      Then Check fails with P151, naming the file and its components. A document that cites rules is no input of their components, whatever their number. The tools of a runner (its program, inputs, selectors and package) are declared in probata.toml and do not count.

    Scenario: A judgment that rests on a whole component
      When A rule judged by an agent or a person has no file that says `implements:` it or a parent rule, so it would read the code of all its component
      Then Check fails with P152 at the rule. A mark on the rule or on a parent rule, or a judgment of a capture or a video, which names its evidence, passes.

  Rule: Check says how to split a component that is too large

    Scenario: Too many rules or files
      When A component has more than 30 rules, or more than 40 files say `implements:` it or one of its rules
      Then Check warns W119 at the component, with how many it has and how to split it, and does not fail. An event of a machine counts as a rule, and a parent rule counts only when tests or a judgment prove it. A component with 30 rules and 40 files passes.

    Scenario: The parts are the spec files that change together
      When A component that is too large is written in several spec files
      Then The warning lists the parts it would have: its spec files, joined by how often they and the code of their rules changed in the same commits, never past 30 rules or 40 files. A part of fewer than 10 rules joins the one it changed most with. A file that marks the whole component goes to the part it changed most with, or is named as still to place. A commit that changed most of the parts does not count, and without history each spec file is a part.

    Scenario: One spec file
      When All the rules of a component that is too large are in one spec file
      Then The warning says to split that file and names the files that implement the component and changed in the same commits

  Rule: A synthetic corpus holds the hard cases of a migration

    Scenario: Each hard case gives what the README says
      When A project moves its specs to Probata and its hard cases are read, run and judged: titles that collide across files, a superseded ADR still cited, a valid and a stale judgment, an open proposal, and a test target that two components share
      Then Each gives what the corpus's README says: two rules for two equal titles, a warning naming the successor ADR, only the judgment whose inputs changed reopened, the proposal's changes marked against the approved specs with the judgments they reopen, and the shared target run once in the complete run

    Scenario: Walk a change end to end
      When A proposal changes a validated corpus: it is read against the approved specs, approved, implemented, run and reviewed, and the changed rule now says where a refund goes
      Then Its difference names each changed and new rule; once approved, validation lists the new rule's missing test and the complete run at the new content, and refuses delivery; an adequate review asked for on demand finds the changed rule's test blind to where the refund goes, says unmet and records nothing; a test that expects the shop balance fails an implementation that pays the card and passes one that pays the balance; the review on demand is then met naming the card case, validation finds nothing left and allows delivery, and a plain `probata validate` and `probata validate --all` agree

  Rule: Check asks for marks by section in a large Markdown document

    Scenario: A large document bound whole
      When A Markdown file of more than 500 lines holds `implements:` marks and all of them sit before its first heading
      Then Check warns W118 at the first mark: every edit to the document reopens everything that cites it. Put each mark under the heading of the section it implements.
