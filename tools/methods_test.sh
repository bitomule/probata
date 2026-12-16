#!/usr/bin/env bash
# spec: protocol/projects-can-connect-independent-tools-and-check-their-results/link-tests-before-installing-tools [cli]
# Exercise the public CLI with the project's own rules, in a disposable Git index.
set -euo pipefail
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{src,specs/layout,tools}
cat > "$work/specs/probata.toml" <<'TOML'
[method.unit]
[method.cli]
TOML
cat > "$work/specs/layout/layout.feature" <<'GHERKIN'
Feature: Layout

  Rule: Checking leaves files untouched
    Scenario: Formatting is stable
      When a developer formats a valid spec twice
      Then the second run leaves the file as it was after the first

    Scenario: Check is read-only
      When a developer only checks a spec
      Then the file is left as it was
GHERKIN
python3 - "$work" <<'PY'
import sys
from pathlib import Path
root = Path(sys.argv[1])
feature = root / "specs/layout/layout.feature"
text = feature.read_text()
text = text.replace("    Scenario: Formatting is stable", "    @unit @cli\n    Scenario: Formatting is stable")
text = text.replace("    Scenario: Check is read-only", "    @cli\n    Scenario: Check is read-only")
feature.write_text(text)
base = "layout/checking-leaves-files-untouched/"
mark = "spec: "
(root / "src/layout.rs").write_text(f"// {mark}{base}formatting-is-stable [unit]\n")
(root / "tools/contract.sh").write_text(f"# {mark}{base}formatting-is-stable [cli]\n# {mark}{base}check-is-read-only [cli]\n# {mark}{base}check-is-read-only [cli]\n")
PY
cd "$work"
git init -q
git add .
python3 - "$probata" <<'PY'
import json
from pathlib import Path
import subprocess
import sys

def run(code, *args):
    out = subprocess.run([sys.argv[1], *args], text=True, capture_output=True)
    assert out.returncode == code, (args, out.returncode, out.stdout, out.stderr)
    return out.stdout + out.stderr

def items():
    result = json.loads(run(1, "validate", "--list", "--json"))
    assert result["status"] == "pending"
    assert len([i for i in result["items"] if i["kind"]=="composition"])==1
    return {(i["subject"], i["method"]): i for i in result["items"] if i["kind"]!="composition"}

Path("demo.feature").write_text("not gherkin\n")
run(0, "check")
run(2, "validate", "--list", "demo.feature")
run(1, "validate")
run(1, "status", "--strict")
parent = "layout/checking-leaves-files-untouched"
stable = parent + "/formatting-is-stable"
check = parent + "/check-is-read-only"
links = items()
assert set(links) == {(stable, "unit"), (stable, "cli"), (check, "cli")}, links
assert all(i["kind"] == "unrun" for i in links.values())
assert len(links[check, "cli"]["read"]) == 2
assert items() == links  # A warm cache must retain method names.
test = Path("src/layout.rs")
original = test.read_text()
for suffix in ["", " [cli]", " [typo]", " [unit"]:
    test.write_text(original.replace(" [unit]", suffix))
    result = items()
    assert result[stable, "unit"]["kind"] == "untested", result
    assert result[stable, "cli"]["kind"] == "unrun"
    assert result[check, "cli"] == links[check, "cli"]
# Quoted marks in exempt documentation cannot stand in for tests.
Path("guide.md").write_text("// " + "spec: " + stable + " [unit]\n")
run(0, "check")
subprocess.run(["git", "add", "guide.md"], check=True)
Path("specs/docs").mkdir()
Path("specs/docs/docs.feature").write_text("Feature: Docs\n")
Path("specs/docs/docs.toml").write_text('exempt = ["guide.md"]\n')
assert items()[stable, "unit"]["kind"] == "untested"
test.write_text(original)
assert items() == links

# A method a rule names must be declared, and a machine's `verify` lists distinct ones.
feature = Path("specs/layout/layout.feature")
source = feature.read_text()
machine = Path("specs/layout/layout.toml")
for value in ["[]", '["unit", "unit"]', '["unti"]']:
    machine.write_text(f'[machine.Doc]\nverify = {value}\nstates = ["open*", "closed!"]\ntransitions = [{{ event = "close", from = "open", to = "closed" }}]\n')
    assert "P119" in run(1, "check"), value
    assert "P119" in run(2, "validate", "--list"), value
machine.unlink()
# A typo of a declared method is a warning, and the scenario has no check of it: it misses its verify.
feature.write_text(source.replace("@unit @cli", "@unti @cli"))
message = run(0, "check")
assert "W115" in message, message
# A method declared twice, in two files, is refused.
Path("specs/layout/probata.toml").write_text("[method.unit]\n")
assert "P119" in run(1, "check")
Path("specs/layout/probata.toml").unlink()
# A scenario without any method is a rule without a verify.
feature.write_text(source.replace("@unit @cli", "").replace("    @cli\n", ""))
assert "P113" in run(1, "check")
# Methods are available across files: the declarations live in `probata.toml` alone.
feature.write_text(source)
run(0, "check")
assert items() == links

# spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [cli]
renamed = "layout/canonical-layout"
assert "needs --title" in run(2, "rename", parent, "--title", "A", "--to", "x")
out = run(0, "rename", parent, "--title", "Canonical layout")
assert out.startswith(parent + " -> " + renamed), out
assert "rewrote src/layout.rs" in out, out
assert renamed + "/formatting-is-stable [unit]" in test.read_text()
assert "Rule: Canonical layout" in feature.read_text()
assert items() == {(s.replace(parent, renamed), m): {**i, "subject": i["subject"].replace(parent, renamed)} for (s, m), i in links.items()}
PY
