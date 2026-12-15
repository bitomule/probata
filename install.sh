#!/usr/bin/env bash
# implements: distribution
# Builds probata with Bazel, puts it in ~/.local/bin, and installs the VS Code extension.
# Safe to run again: it rebuilds and reinstalls.
set -euo pipefail
cd "$(dirname "$0")"

say() { printf '\033[1m==> %s\033[0m\n' "$*"; }

# 1. Bazel (through bazelisk, which reads .bazelversion).
if ! command -v bazelisk >/dev/null 2>&1; then
  if command -v brew >/dev/null 2>&1; then
    say "Installing bazelisk with Homebrew"
    brew install bazelisk
  else
    echo "probata builds with Bazel. Install bazelisk (https://github.com/bazelbuild/bazelisk) and run this again." >&2
    exit 1
  fi
fi

# 2. Build and test. The first build downloads the Rust toolchain: a few minutes.
say "Building probata (the first time takes a few minutes)"
bazelisk build //:probata
say "Running the tests"
bazelisk test //...

# 3. The binary.
bin="$HOME/.local/bin"
mkdir -p "$bin"
install -m 755 .bazel-links/bazel-bin/probata "$bin/probata"
say "Installed $("$bin/probata" --version) to $bin/probata"
case ":$PATH:" in
  *":$bin:"*) ;;
  *) echo "    Add $bin to your PATH, e.g.: echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.zshrc" ;;
esac

# 4. The VS Code extension, when VS Code and Node are there.
if command -v code >/dev/null 2>&1 && command -v npm >/dev/null 2>&1; then
  say "Installing the VS Code extension"
  (cd editors/vscode && npm install --no-audit --no-fund --silent)
  vsix="$(mktemp -d)/probata.vsix"
  python3 tools/make_vsix.py editors/vscode "$vsix" >/dev/null
  code --install-extension "$vsix" --force >/dev/null
  echo "    Done. Reload VS Code (Cmd+Shift+P → Developer: Reload Window)."
else
  echo "    Skipped the VS Code extension: it needs the \`code\` command and npm."
fi

say "Try it: probata check examples/shop && probata coverage --root examples/shop"
