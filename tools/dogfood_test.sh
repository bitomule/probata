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
METHODS = "[runner.unit]\n"
methods.write_text(METHODS)
original = '''Feature: Mail

  Scenario:   Open inbox --- 42?!  
    When A new message arrives
    Then Open the inbox
'''
spec.write_text(original)
ref = "mail/open-inbox-42"

# spec: language/authors-can-name-rules-and-find-naming-mistakes/titles-yield-readable-references
views = json.loads(run(0, "view"))["views"]
assert [v["ref"] for v in views if v["view"] == "rule"] == [ref], views
for title, slug in [("007", "007"), ("V2Beta42", "v2beta42")]:
    spec.write_text(original.replace("  Open inbox --- 42?!  ", title))
    views = json.loads(run(0, "view"))["views"]
    assert [v["ref"] for v in views if v["view"] == "rule"] == ["mail/" + slug], views
spec.write_text(original)

# spec: language/authors-can-name-rules-and-find-naming-mistakes/duplicate-names-identify-both-declarations
Path("specs/second").mkdir()
duplicate = Path("specs/second/second.feature")
duplicate.write_text(original.replace("  Open inbox --- 42?!  ", "Open inbox 42"))
message = run(1, "check")
assert "error[P070]" in message and ref in message, message
assert "second.feature:3:" in message and "mail.feature:3" in message, message
duplicate.unlink()
Path("specs/second").rmdir()

# spec: language/authors-can-name-rules-and-find-naming-mistakes/one-extension-runs-the-tests-of-a-rule
machine = Path("specs/mail/mail.toml")
for names in ('["agent"]', '["unknown"]'):
    machine.write_text(f'[machine.Inbox]\nverify = {names}\nstates = ["open*", "read!"]\ntransitions = [{{ event = "read", from = "open", to = "read" }}]\n')
    assert "error[P119]" in run(1, "check")
machine.unlink()
run(0, "check")
# Where the runners are declared does not matter: any `probata.toml` under the specs counts.
Path("specs/declarations").mkdir()
methods.rename("specs/declarations/probata.toml")
run(0, "check")
methods = Path("specs/declarations/probata.toml")


def missing():
    report = json.loads(run(1, "validate", "--list", "--json"))
    assert report["status"] == "pending", report
    return {i["method"] for i in report["items"] if i["subject"] == ref and i["kind"] == "untested"}


# spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/prefer-the-project-specs
Path("demo").mkdir()
demo = Path("demo/demo.feature")
demo.write_text("not gherkin\n")
assert missing() == {"unit"}
assert "demo.feature" in run(2, "validate", "--list", "demo")
# Invert the fixture to distinguish selecting a path from loading both trees.
Path("demo/probata.toml").write_text(METHODS)
demo.write_text(original.replace("Feature: Mail", "Feature: Demo"))
spec.write_text("not gherkin\n")
assert "mail.feature" in run(2, "validate", "--list")
selected = json.loads(run(1, "validate", "--list", "demo", "--json"))
assert sorted((i["subject"], i["method"]) for i in selected["items"]) == [
    ("demo/open-inbox-42", "unit")
], selected
spec.write_text(original)

# spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/a-mark-names-its-rule-alone
test = Path("tests with spaces.py")
marker = "# " + "spec: " + ref
test.write_text(f"{marker} [unit]\n")
subprocess.run(["git", "add", str(test)], check=True)
for said in [run(1, "check"), run(2, "validate", "--list")]:
    assert f"write `spec: {ref}`" in said, said
test.write_text(f"{marker}\n")
assert missing() == set()

# spec: discovery/validation-finds-the-right-specs-and-follows-edits-to-their-tests/follow-edits-to-tests
test.write_text(f"\n\n{marker}\n{marker}\n")
assert missing() == set()
items = json.loads(run(1, "validate", "--list", "--json"))["items"]
locations = [i["read"] for i in items if i["subject"] == ref and i.get("method") == "unit"]
assert locations == [[f"{test}:3", f"{test}:4"]], items
test.unlink()
assert missing() == {"unit"}
Path("ignored.py").write_text(f"{marker}\n")
Path(".gitignore").write_text("ignored.py\n")
assert missing() == {"unit"}
Path(".gitignore").unlink()
Path(".probataignore").write_text("ignored.py\n")
assert missing() == {"unit"}
Path(".probataignore").unlink()
assert missing() == set()


PY
