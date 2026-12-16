#!/usr/bin/env bash
# Test the public CLI from a clean project with no local extensions or prior ledger.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
# Keep the fixture independent of an outer bazel run, Git hook or Python configuration.
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q
python3 -I - "$probata" <<'PY'
import json
from pathlib import Path
import subprocess
import sys


def run(expected, *args):
    result = subprocess.run([sys.argv[1], *args], text=True, capture_output=True)
    if result.returncode != expected:
        raise AssertionError((args, result.returncode, result.stdout, result.stderr))
    return result.stdout + result.stderr


Path("specs/mail").mkdir(parents=True)
spec = Path("specs/mail/mail.feature")
methods = Path("specs/probata.toml")
METHODS = "[method.unit]\n[method.cli]\n"
methods.write_text(METHODS)
original = '''@unit @cli
Feature: Mail

  Scenario:   Open inbox --- 42?!  
    When A new message arrives
    Then Open the inbox
'''
spec.write_text(original)
ref = "mail/open-inbox-42"

# spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/titles-yield-readable-references [cli]
views = json.loads(run(0, "view"))["views"]
assert [v["ref"] for v in views if v["view"] == "rule"] == [ref], views
for title, slug in [("007", "007"), ("V2Beta42", "v2beta42")]:
    spec.write_text(original.replace("  Open inbox --- 42?!  ", title))
    views = json.loads(run(0, "view"))["views"]
    assert [v["ref"] for v in views if v["view"] == "rule"] == ["mail/" + slug], views
spec.write_text(original)

# spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/duplicate-names-identify-both-declarations [cli]
Path("specs/second").mkdir()
duplicate = Path("specs/second/second.feature")
duplicate.write_text(original.replace("  Open inbox --- 42?!  ", "Open inbox 42"))
message = run(1, "check")
assert "error[P070]" in message and ref in message, message
assert "second.feature:4:" in message and "mail.feature:4" in message, message
duplicate.unlink()
Path("specs/second").rmdir()

# spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/resolve-methods-across-files [cli]
machine = Path("specs/mail/mail.toml")
for names in ('["unit", "unit"]', '["unknown"]'):
    machine.write_text(f'[machine.Inbox]\nverify = {names}\nstates = ["open*", "read!"]\ntransitions = [{{ event = "read", from = "open", to = "read" }}]\n')
    assert "error[P119]" in run(1, "check")
machine.unlink()
run(0, "check")
# Where the methods are declared does not matter: any `probata.toml` under the specs counts.
Path("specs/declarations").mkdir()
methods.rename("specs/declarations/probata.toml")
run(0, "check")
methods = Path("specs/declarations/probata.toml")


def missing():
    report = json.loads(run(1, "validate", "--list", "--json"))
    assert report["status"] == "pending", report
    return {i["method"] for i in report["items"] if i["subject"] == ref and i["kind"] == "untested"}


# spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/prefer-the-project-specs [cli]
Path("demo").mkdir()
demo = Path("demo/demo.feature")
demo.write_text("not gherkin\n")
assert missing() == {"unit", "cli"}
assert "demo.feature" in run(2, "validate", "--list", "demo")
# Invert the fixture to distinguish selecting a path from loading both trees.
Path("demo/probata.toml").write_text(METHODS)
demo.write_text(original.replace("Feature: Mail", "Feature: Demo"))
spec.write_text("not gherkin\n")
assert "mail.feature" in run(2, "validate", "--list")
selected = json.loads(run(1, "validate", "--list", "demo", "--json"))
assert sorted((i["subject"], i["method"]) for i in selected["items"]) == [
    ("demo/open-inbox-42", "cli"), ("demo/open-inbox-42", "unit")
], selected
spec.write_text(original)

# spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/match-each-method-independently [cli]
test = Path("tests with spaces.py")
marker = "# " + "spec: " + ref
test.write_text(f"{marker}\n")
subprocess.run(["git", "add", str(test)], check=True)
assert missing() == {"unit", "cli"}
test.write_text(f"{marker}\n{marker} [cli]\n")
assert missing() == {"unit"}
test.write_text(f"{marker} [unit]\n")
assert missing() == {"cli"}

# spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/follow-edits-to-tests [cli]
test.write_text(f"\n\n{marker} [unit]\n{marker} [cli]\n")
assert missing() == set()
items = json.loads(run(1, "validate", "--list", "--json"))["items"]
for name, line in [("unit", 3), ("cli", 4)]:
    locations = [i["read"] for i in items if i["subject"] == ref and i.get("method") == name]
    assert locations == [[f"{test}:{line}"]], items
test.unlink()
assert missing() == {"unit", "cli"}
Path("ignored.py").write_text(f"{marker} [unit]\n")
Path(".gitignore").write_text("ignored.py\n")
assert missing() == {"unit", "cli"}
Path(".gitignore").unlink()
Path(".probataignore").write_text("ignored.py\n")
assert missing() == {"unit", "cli"}
Path(".probataignore").unlink()
assert missing() == {"cli"}


def merge(ours, theirs, expected=0):
    left, right = Path("ours.json"), Path("theirs.json")
    left.write_text(json.dumps(ours))
    right.write_text(json.dumps(theirs))
    before = left.read_bytes()
    run(expected, "merge-ledger", "base.json", str(left), str(right))
    if expected:
        assert left.read_bytes() == before
    return json.loads(left.read_text())


# spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches [cli]
def passes(*fingerprints):
    return {"format": 1, "entries": [{"fingerprint": f, "verdict": "met", "evidence": []} for f in fingerprints]}


first = passes("a", "common", "b", "c", "d", "e")
second = passes("x", "common", "y", "z", "w", "v")
joined = [e["fingerprint"] for e in merge(first, second)["entries"]]
assert joined == ["a", "x", "common", "b", "y", "c", "z", "d"], joined

# spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/a-rejection-survives-a-conflicting-approval [cli]
accepted = {"format": 1, "entries": [{"fingerprint": "f", "verdict": "met", "evidence": ["a", "b"]}]}
rejected = {"format": 1, "entries": [{"fingerprint": "f", "verdict": "unmet", "evidence": ["b", "c"]}]}
for left, right in [(accepted, rejected), (rejected, accepted)]:
    [entry] = merge(left, right)["entries"]
    assert entry["verdict"] == "unmet" and entry["fingerprint"] == "f", entry
    assert sorted(entry["evidence"]) == ["a", "b", "c"], entry

# spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/refuse-unknown-ledger-fields [cli]
for valid in [first, accepted]:
    invalid = dict(valid, unexpected="preserve this")
    merge(valid, invalid, expected=1)
    merge(invalid, valid, expected=1)
unexpected_entry = dict(accepted["entries"][0], unexpected="preserve this")
invalid = dict(accepted, entries=[unexpected_entry])
merge(accepted, invalid, expected=1)
merge(invalid, accepted, expected=1)
PY
