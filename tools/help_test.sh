#!/usr/bin/env bash
# Every command explains itself and does nothing else when asked for help.
set -euo pipefail
# spec: runtime/automation-can-distinguish-command-results-from-diagnostics/help-runs-nothing [cli]
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q
python3 -I - "$probata" <<'PY'
from pathlib import Path
import subprocess
import sys

COMMANDS = ["check", "view", "graph", "coverage", "validate", "rename", "judge",
            "status", "context", "extensions", "install", "merge-ledger", "register-merge-driver",
            "lsp", "version"]


def run(*args):
    return subprocess.run([sys.argv[1], *args], text=True, capture_output=True,
                          stdin=subprocess.DEVNULL)


def tree():
    return {str(p): p.read_bytes() for p in Path(".").rglob("*") if p.is_file()}


Path("specs").mkdir()
Path("specs/mail.feature").write_text('Feature: Mail\n')
for name in ["base", "ours", "theirs"]:
    Path(name).write_text(name)
before = tree()
failures = []

for flag in ["--help", "-h"]:
    top = run(flag)
    listed = {line.split()[1].rstrip(",") for line in top.stdout.splitlines()
              if line.startswith("  probata ")}
    if (top.returncode, top.stderr) != (0, "") or listed != set(COMMANDS):
        failures.append(f"probata {flag}: exit {top.returncode}, not listed: {set(COMMANDS) - listed}")
    for command in COMMANDS + ["--version"]:
        name = command.lstrip("-")
        result = run(command, flag)
        entries = [line.split()[1].rstrip(",") for line in result.stdout.splitlines()
                   if line.startswith("  probata ")]
        if (result.returncode, result.stderr) != (0, "") or not result.stdout.startswith("usage:\n") \
                or set(entries) != {name}:
            failures.append(f"probata {command} {flag}: exit {result.returncode}, "
                            f"{(result.stdout + result.stderr)[:80]!r}")

for args in [["check", "specs", "--help"], ["merge-ledger", "base", "ours", "theirs", "-h"],
             ["install", "specs", "--help"], ["register-merge-driver", "--root", ".", "--help"]]:
    result = run(*args)
    if result.returncode != 0 or not result.stdout.startswith("usage:\n"):
        failures.append(f"probata {' '.join(args)}: exit {result.returncode}")

for args in [["help"], ["help", "validate"]]:
    result = run(*args)
    entries = {line.split()[1].rstrip(",") for line in result.stdout.splitlines() if line.startswith("  probata ")}
    if (result.returncode, result.stderr) != (0, "") or entries != (set(COMMANDS) if args == ["help"] else {"validate"}):
        failures.append(f"probata {' '.join(args)}: exit {result.returncode}, {sorted(entries)}")

# `fmt` is gone: .feature files are not formatted by Probata.
for args in [["nonsense", "--help"], ["help", "nonsense"], ["fmt", "--help"], ["fmt", "specs"]]:
    if run(*args).returncode != 2:
        failures.append(f"probata {' '.join(args)}: an unknown command must exit 2")
if tree() != before:
    changed = sorted(k for k in before.keys() | tree().keys() if before.get(k) != tree().get(k))
    failures.append(f"asking for help changed files: {changed}")
if failures:
    sys.exit("\n".join(failures))
PY
