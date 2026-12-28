Feature: Distribution

  Rule: Developers can install a tested CLI with examples and editor support

    @bazel
    Scenario: Test before installing
      When A user runs the installer with Bazelisk available and no editor
      Then Build the CLI and run all tests before copying an executable to ~/.local/bin. Abort on test failure and permit repeated installs.

    @bazel
    Scenario: Attach a binary to each release
      When A release whose tag starts with `v` is published
      Then A workflow builds the CLI from the tag with `cargo build --release --locked` on macOS arm64, Linux x86_64 and Linux arm64 and attaches to the release, for each platform, `probata-<platform>` with its `probata-<platform>.sha256`, the `shasum -a 256` line of that file, and a signed GitHub provenance attestation of the binary that `gh attestation verify` checks. It can be run again by hand for a tag.

    @bazel
    Scenario: Package the editor
      When An extension directory is packaged as a VSIX
      Then Include its nested assets below extension/, content types and a manifest identifying the package name, publisher and version.

    @manual
    Scenario: Install with the editor
      When Both npm and code are available
      Then Check a clean install in a disposable profile. Reload VS Code and open a spec to confirm that the local binary and language extension work together.

    @bazel
    Scenario: Ship working examples
      When A developer opens an example
      Then Each workspace passes check independently.

  Rule: Every relative link of the documentation leads to a file

    @bazel
    Scenario: Relative links resolve
      When A Markdown file of the repository links to another file by a relative path
      Then The file exists. Links to a web address, a heading of the same page or a mail address are not followed.
