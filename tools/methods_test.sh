#!/usr/bin/env bash
# spec: protocol/projects-can-connect-independent-tools-and-check-their-results/link-tests-before-installing-tools
# Exercise the public CLI with the project's own rules, in a disposable Git index.
set -euo pipefail
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{src,specs/layout,tools}
cat > "$work/specs/probata.toml" <<'TOML'
[runner.unit]
[runner.cli]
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
text = text.replace("    Scenario: Formatting is stable", "    @unit\n    Scenario: Formatting is stable")
text = text.replace("    Scenario: Check is read-only", "    @cli\n    Scenario: Check is read-only")
feature.write_text(text)
base = "layout/checking-leaves-files-untouched/"
mark = "spec: "
(root / "src/layout.rs").write_text(f"// {mark}{base}formatting-is-stable\n")
(root / "tools/contract.sh").write_text(f"# {mark}{base}check-is-read-only\n# {mark}{base}check-is-read-only\n")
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
assert set(links) == {(stable, "unit"), (check, "cli")}, links
assert all(i["kind"] == "unrun" for i in links.values())
assert len(links[check, "cli"]["read"]) == 2
assert items() == links, "a warm cache gives the same links"
test = Path("src/layout.rs")
original = test.read_text()
# The form before 0.11 is never taken for a missing test: the mark is refused, with the one to write.
for suffix in [" [unit]", " [cli]"]:
    test.write_text(original.replace("\n", suffix + "\n"))
    for said in [run(1, "check"), run(2, "validate", "--list")]:
        assert "write `spec: " + stable + "`" in said, said
test.write_text("")
result = items()
assert result[stable, "unit"]["kind"] == "untested", result
assert result[check, "cli"] == links[check, "cli"]
# Quoted marks in exempt documentation cannot stand in for tests.
Path("guide.md").write_text("// " + "spec: " + stable + " [unit]\n")
assert "guide.md:1:" in run(1, "check")
subprocess.run(["git", "add", "guide.md"], check=True)
Path("specs/docs").mkdir()
Path("specs/docs/docs.feature").write_text("Feature: Docs\n")
Path("specs/docs/docs.toml").write_text('exempt = ["guide.md"]\n')
run(0, "check")
assert items()[stable, "unit"]["kind"] == "untested"
test.write_text(original)
assert items() == links

# What a machine names in `verify` must run tests here, and is one.
feature = Path("specs/layout/layout.feature")
source = feature.read_text()
machine = Path("specs/layout/layout.toml")
for value in ["[]", '["unit", "cli"]', '["unti"]', '["agent"]']:
    machine.write_text(f'[machine.Doc]\nverify = {value}\nstates = ["open*", "closed!"]\ntransitions = [{{ event = "close", from = "open", to = "closed" }}]\n')
    assert "P119" in run(1, "check"), value
    assert "P119" in run(2, "validate", "--list"), value
machine.unlink()
# A typo of a runner is a warning, and the scenario does not say which of the two runs its tests.
feature.write_text(source.replace("@unit", "@unti"))
message = run(1, "check")
assert "W115" in message and "P119" in message, message
# A runner declared twice, in two files, is refused.
Path("specs/layout/probata.toml").write_text("[runner.unit]\n")
assert "P119" in run(1, "check")
Path("specs/layout/probata.toml").unlink()
# With two runners each rule names one, and only one.
feature.write_text(source.replace("    @cli\n", ""))
message = run(1, "check")
assert "P119" in message and "`cli`, `unit`" in message, message
feature.write_text(source.replace("@unit", "@unit @cli"))
assert "P119" in run(1, "check")
# With one, none needs to.
declared = Path("specs/probata.toml").read_text()
Path("specs/probata.toml").write_text("[runner.unit]\n")
feature.write_text(source.replace("    @unit\n", "").replace("    @cli\n", ""))
assert set(items()) == {(stable, "unit"), (check, "unit")}
Path("specs/probata.toml").write_text(declared)
# Runners are available across files: the declarations live in `probata.toml` alone.
feature.write_text(source)
run(0, "check")
assert items() == links

# spec: language/authors-can-name-rules-and-find-naming-mistakes/renaming-keeps-marks-and-results
renamed = "layout/canonical-layout"
assert "needs --title" in run(2, "rename", parent, "--title", "A", "--to", "x")
out = run(0, "rename", parent, "--title", "Canonical layout")
assert out.startswith(parent + " -> " + renamed), out
assert "rewrote src/layout.rs" in out, out
assert renamed + "/formatting-is-stable\n" in test.read_text()
assert "Rule: Canonical layout" in feature.read_text()
assert items() == {(s.replace(parent, renamed), m): {**i, "subject": i["subject"].replace(parent, renamed)} for (s, m), i in links.items()}
PY
