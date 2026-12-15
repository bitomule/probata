#!/usr/bin/env bash
# spec: protocol/projects-can-connect-independent-tools-and-check-their-results/link-tests-before-installing-tools [cli]
# Exercise the public CLI with the project's own rules, in a disposable Git index.
set -euo pipefail
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{src,specs,tools}
cp specs/formatting.probata "$work/specs/"
printf "\nmethod unit;\nmethod cli;\n" >> "$work/specs/formatting.probata"
cp src/fmt.rs "$work/src/"
cp tools/fmt_contract.sh "$work/tools/"
cd "$work"
git init -q
git add .
python3 - "$probata" <<'PY'
import json
from pathlib import Path
import subprocess
import sys

def run(code, *args):
    # A commit holds only what git has, so verification refuses a spec nobody added.
    subprocess.run(["git", "add", "-N", "--", "*.probata"], capture_output=True)
    out = subprocess.run([sys.argv[1], *args], text=True, capture_output=True)
    assert out.returncode == code, (args, out.returncode, out.stdout, out.stderr)
    return out.stdout + out.stderr

def items():
    result = json.loads(run(1, "validate", "--list", "--json"))
    assert result["status"] == "pending"
    assert len([i for i in result["items"] if i["kind"]=="composition"])==1
    return {(i["subject"], i["method"]): i for i in result["items"] if i["kind"]!="composition"}

Path("demo.probata").write_text("invalid demo;\n")
run(0, "check")
run(2, "validate", "--list", "demo.probata")
run(1, "validate")
run(0, "fmt", "--check")
run(1, "status", "--strict")
stable = "formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/formatting-is-stable"
check = "formatting/checking-leaves-files-untouched-and-formatting-twice-gives-the-same-result/check-is-read-only"
links = items()
assert set(links) == {(stable, "unit"), (stable, "cli"), (check, "cli")}, links
assert all(i["kind"] == "unrun" for i in links.values())
assert len(links[check, "cli"]["read"]) == 2
assert items() == links  # A warm cache must retain method names.
test = Path("src/fmt.rs")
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
Path("specs/docs.probata").write_text('component docs;\nexempt "guide.md";\n')
assert items()[stable, "unit"]["kind"] == "untested"
test.write_text(original)
assert items() == links

spec = Path("specs/formatting.probata")
source = spec.read_text()
for value in ["[]", "[unit, unit]", "[unti]", '["unit"]', "unit"]:
    spec.write_text(source.replace("[unit, cli]", value))
    assert "P119" in run(2, "validate", "--list"), value
spec.write_text(source + "\nmethod unit;\n")
assert "P119" in run(1, "check")
# Methods are available across files, even when declarations load last.
spec.write_text(source.replace("method unit;", ""))
Path("specs/testing.probata").write_text("component testing;\nmethod unit;\n")
run(0, "check")
assert items() == links

# spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/renaming-keeps-marks-and-results [cli]
parent = stable.rsplit("/", 1)[0]
renamed = "formatting/canonical-layout"
assert "needs --title" in run(2, "rename", parent, "--title", "A", "--to", "x")
out = run(0, "rename", parent, "--title", "Canonical layout")
assert out.startswith(parent + " -> " + renamed), out
assert "rewrote src/fmt.rs" in out, out
assert renamed + "/formatting-is-stable [unit]" in test.read_text()
assert 'rule "Canonical layout"' in spec.read_text()
assert items() == {(s.replace(parent, renamed), m): {**i, "subject": i["subject"].replace(parent, renamed)} for (s, m), i in links.items()}
PY
