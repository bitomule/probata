#!/usr/bin/env bash
# The real command runner, with two rules and a temporary project and ledger.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp -L extensions/suite/probata-suite "$work/probata-suite"
chmod +x "$work/probata-suite"
cd "$work"
git init -q
python3 -I - "$probata" <<'PY'
import json
from pathlib import Path
import subprocess
import sys


def run(expected, *args):
    p = subprocess.run([sys.argv[1], *args], text=True, capture_output=True, timeout=15)
    if p.returncode != expected:
        raise AssertionError((args, p.returncode, p.stdout, p.stderr))
    return p.stdout


def pending(*items):
    report = json.loads(run(1 if items else 0, "validate", "--list", "--json"))
    assert report["status"] == ("pending" if items else "clean"), report
    actual = sorted((i["subject"], i["kind"], i["state"]) for i in report["items"])
    assert actual == sorted(items), report


def judge(rule, verdict="met", expected=0):
    run(expected, "judge", rule, verdict, "--kind", "adequate",
        "--reasoning", "Synthetic review in an isolated CLI test",
        "--nearest-wrong", "An empty invoice might still count as paid")


spec = Path("billing.probata")
spec.write_text('''component billing;
method suite;
runner suite "probata-suite" {
  command: ["python3", "tests.py", "{junit}"]
  inputs: ["settings.txt"]
}

rule "Paid" {
  when: "Payment clears"
  then: "Show paid"
  verify: [suite]
}

rule "Refund" {
  when: "An order is returned"
  then: "Show refunded"
  verify: [suite]
}
''')
paid, refund = "billing/paid", "billing/refund"
settings = Path("settings.txt")
settings.write_text("first")
log = Path("runs")
failure = Path("simulate-failure")

# Build markers at runtime so fixture references stay local to this test.
tests = Path("tests.py")
tests.write_text('''import sys
from pathlib import Path

# MARK billing/paid [suite]
def test_paid(): pass

# MARK billing/refund [suite]
def test_refund(): pass

with open("runs", "a") as log:
    log.write("x")
failed = Path("simulate-failure").exists()
problem = "<failure/>" if failed else ""
Path(sys.argv[1]).write_text(f'<testsuite><testcase name="test_paid"/>'
                             f'<testcase name="test_refund">{problem}</testcase></testsuite>')
sys.exit(int(failed))
'''.replace("MARK", "spec:"))
subprocess.run(["git", "add", "."], check=True)

# spec: suites/one-suite-run-provides-separate-evidence-for-each-rule/run-the-suite-once [cli]
# spec: suites/one-suite-run-provides-separate-evidence-for-each-rule/review-each-rule-separately [cli]
pending((paid, "test", "missing"), (refund, "test", "missing"))
judge(paid, expected=1)
assert not log.exists()
run(1, "validate")
assert log.read_text() == "x"
pending((paid, "adequate", "missing"), (refund, "adequate", "missing"))
judge(paid)
pending((refund, "adequate", "missing"))
judge(refund, "unmet")
pending((refund, "adequate", "unmet"))
judge(refund)
pending()
run(0, "validate")
assert log.read_text() == "x"
run(0, "status", "--strict")

# spec: suites/one-suite-run-provides-separate-evidence-for-each-rule/keep-individual-junit-results [cli]
failure.touch()
run(1, "validate", "--all")
pending((refund, "test", "unmet"))
run(1, "status", "--strict")
judge(refund, expected=1)
failure.unlink()
run(0, "validate")
pending()
assert log.read_text() == "xxx"

# spec: suites/one-suite-run-provides-separate-evidence-for-each-rule/distinguish-test-changes-from-suite-settings [cli]
settings.write_text("second")
pending((paid, "test", "stale"), (refund, "test", "stale"))
run(0, "validate")
pending()
assert log.read_text() == "xxxx"

# Editing the shared test file reopens both reviews after the next grouped run.
tests.write_text(tests.read_text() + "\n# Revised assertions\n")
run(1, "validate")
pending((paid, "adequate", "stale"), (refund, "adequate", "stale"))
assert log.read_text() == "xxxxx"
PY
