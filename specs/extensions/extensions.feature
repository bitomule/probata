Feature: Extensions

  @cli
  Scenario: Validation runs what a runner can and lists the rest
    When A developer runs `probata validate` with checks a runner can do pending
    Then Run them through their runners, then list what is still not valid, with each check run under `ran` in the JSON. `validate --list` runs nothing and only lists.

  Rule: Projects install extensions and see what each offers

    @cli
    Scenario: Install an extension
      When A developer runs `probata install` with the folder of an extension
      Then Check its descriptor and copy it to `extensions/<name>`, keeping each command executable, without running any of them. An installed extension is replaced only with `--replace`; a descriptor without a name, a version, the protocol, a capability or one of its commands, or with an unknown limit, installs nothing.

    @cli
    Scenario: Install only a complete copy
      When The folder given to `probata install` holds a link, or a command the copy leaves out, such as a hidden file
      Then Install copies the folder to a staging folder beside `extensions/<name>`, refuses any link in it, and checks the staged descriptor and that each command it declares is there and executable before putting it in place; with `--replace` the previous installation is set aside and put back if the swap fails. When anything fails, install ends with 1 naming what is missing, the installed extension stays byte for byte as it was and no staging folder remains.

    @cli
    Scenario: Leave the tests of the package out
      When The folder given to `probata install` holds files with spec marks, such as the package's own tests
      Then Install leaves out every file that carries a mark, except the commands the descriptor declares, so the installing project gets no mark that names a component of the package's project and its coverage stays clean. It also leaves out Python caches, `__pycache__/` folders and `*.pyc` files.

    @cli
    Scenario: List what is installed
      When A developer runs `probata extensions`
      Then List each installed extension with its version and description, each capability as a method's `uses` names it with what it says it does and the methods that use it. A folder whose descriptor cannot be read or names another extension is listed with its problem, and the command ends with 1.

    @cli
    Scenario: Configure an installed capability
      When A method uses a capability and a `runner` for that method names the capability's run command
      Then Its settings go to that capability, as a runner's do. A runner naming another program for a method that uses a capability is P119.
