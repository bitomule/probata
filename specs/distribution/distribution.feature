Feature: Distribution

  Rule: Developers can install a tested CLI with examples and editor support

    @cli
    Scenario: Test before installing
      When A user runs the installer with Bazelisk available and no editor
      Then Build the CLI and run all tests before copying an executable to ~/.local/bin. Abort on test failure and permit repeated installs.

    @cli
    Scenario: Attach a binary to each release
      When A release whose tag starts with `v` is published
      Then A workflow builds the CLI on macOS arm64 from the tag with `cargo build --release --locked` and attaches `probata-darwin-arm64` and `probata-darwin-arm64.sha256`, the `shasum -a 256` line of that file, to the release. It can be run again by hand for a tag.

    @cli
    Scenario: Package the editor
      When An extension directory is packaged as a VSIX
      Then Include its nested assets below extension/, content types and a manifest identifying the package name, publisher and version.

    @manual
    Scenario: Install with the editor
      When Both npm and code are available
      Then Check a clean install in a disposable profile. Reload VS Code and open a spec to confirm that the local binary and language extension work together.

    @cli
    Scenario: Ship working examples
      When A developer opens an example
      Then Each workspace passes check independently.
