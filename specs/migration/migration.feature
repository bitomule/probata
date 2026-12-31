@bazel
Feature: Migration

  Scenario: What was judged stays judged
    When A developer runs `probata migrate` in a project whose specs declare methods and whose marks name them in brackets
    Then It rewrites `probata.toml`, the tags of the features, the machines and every mark, in one command, and records again, at their new fingerprint, the judgments and judged conventions that held. What was pending stays pending. The results of tests are not carried: the complete run proves them again, all together. Methods of one extension become one; the longest of their time limits stays. The marks of exempt files are sample text and stay as they are.

  Scenario: All or nothing
    When Something has no equal in the new form, such as two methods of one extension with different settings, or a rule that two extensions prove
    Then It says what stops it, with the difference and where, ends with 1, and changes no file and no result.

  Scenario: A dry run writes nothing
    When A developer runs `probata migrate --dry-run`
    Then It lists each line it would change and how many results hold now, and writes nothing.

  Scenario: It can run again
    When A branch of the earlier form is merged into a migrated project, or a migrated project is migrated again
    Then It takes out the brackets the branch brought and leaves the rest; with nothing to do it says so and writes nothing.
