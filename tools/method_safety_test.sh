#!/usr/bin/env bash
# Drive the actual CLI with controlled extension responses, never a project runner.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
python3 -I - "$probata" <<'PY'
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

PROBATA = sys.argv.pop()
PROJECT = '''[method.unit]

[runner.unit]
path = "runner"
inputs = ["project.cfg"]
targets = ["targets-a"]
'''
SPEC = '''@unit
Feature: Shop

  Scenario: Charge
    When Payment clears
    Then Confirm the order

  Scenario: Refund
    When A buyer returns the order
    Then Refund the payment
'''
RUNNER = '''#!/usr/bin/env python3
import json
from pathlib import Path
import sys

req = json.load(sys.stdin)
reply = {"protocol": "probata.methods/1"}
assert req["protocol"] == reply["protocol"]
ids = sorted(c["id"] for c in req["checks"])
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "batch", "satisfies": ids, "inputs": ["project.cfg"], "payload": {}}]
else:
    assert req["request"] == "run"
    Path("last-target").write_text(req["config"]["targets"][0])
    mode = Path("mode").read_text()
    if mode == "foreign":
        ids.append("shop/other[unit]")
    elif mode == "duplicate":
        ids.append(ids[0])
    elif mode == "omit":
        ids.remove("shop/refund[unit]")
    elif mode == "rewrite":
        spec = Path("shop.feature")
        spec.write_text(spec.read_text().replace("Confirm the order", "Cancel the order"))
    reply["results"] = [{"id": key, "passed": True, "detail": "fixture"} for key in ids]
print(json.dumps(reply))
'''
RULES = ("shop/charge", "shop/refund")


class Methods(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.spec = self.root / "shop.feature"
        self.spec.write_text(SPEC)
        self.project = self.root / "probata.toml"
        self.project.write_text(PROJECT)
        runner = self.root / "runner"
        runner.write_text(RUNNER)
        runner.chmod(0o755)
        self.mode = self.root / "mode"
        self.mode.write_text("pass")
        (self.root / "project.cfg").write_text("fixture")
        marks = ["# " + f"spec: {rule} [unit]" for rule in RULES]
        (self.root / "checks.py").write_text("\n".join(marks) + "\n")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "shop.feature", "probata.toml", "runner", "project.cfg", "checks.py"],
                       cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True,
                           text=True)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout

    def pending(self):
        report = json.loads(self.cli(1, "validate", "--list", "--json"))
        self.assertEqual(report["status"], "pending")
        return {entry["subject"]: entry["kind"] for entry in report["items"]}

    # spec: discovery/index-implementation-links [cli]
    def test_implementation_index(self):
        def git(*args):
            subprocess.run(['git', *args], cwd=self.root, check=True)
        def files():
            return {r['ref']:r.get('implementation_files',[]) for r in json.loads(self.cli(0,'graph'))['rules']}
        prod=self.root/'order.py'
        prod.write_text('# implements: shop/charge\nprice = 1\n')
        for n in range(260):
            (self.root/f'fixture{n}').write_text(str(n))
        git('add','.')
        want={RULES[0]:['order.py'],RULES[1]:[]}
        self.assertEqual(files(),want)
        self.assertEqual(files(),want)
        self.passed_baseline()
        prod.write_text('# implements: shop/charge\nprice = 2\n')
        self.assertEqual(self.pending(),dict.fromkeys(RULES,'test'))
        view=json.loads(self.cli(0,'context','--json','order.py'))
        self.assertEqual(view['files'][0]['implemented_by'],[RULES[0]])
        prod.write_text('# implements: shop/charge shop/refund\n')
        self.assertEqual(self.pending(),dict.fromkeys(RULES,'test'))
        self.assertEqual(files(),dict.fromkeys(RULES,['order.py']))
        prod.write_text('# implements: shop/missing\n')
        self.assertIn('C011',self.cli(1,'coverage','--json'))
        self.cli(2,'validate','--list')
        prod.write_text('# implements: shop\n')
        git('mv','order.py','moved.py')
        self.assertEqual(files(),dict.fromkeys(RULES,['moved.py']))
        (self.root/'moved.py').unlink()
        self.assertEqual(files(),dict.fromkeys(RULES,[]))
        self.assertIn(RULES[0],self.pending())
        (self.root/'checks.py').write_text('# implements: shop/charge\n')
        self.assertEqual(self.pending(),dict.fromkeys(RULES,'untested'))

    # spec: discovery/inherit-implementation-inputs [cli]
    def test_inheritance(self):
        self.spec.write_text(SPEC.replace("  Scenario: Charge", "  Rule: Parent\n\n  Scenario: Charge"))
        (self.root/'p.py').write_text('# implements: shop/parent\n')
        checks=self.root/'checks.py'
        checks.write_text(checks.read_text().replace('shop/','shop/parent/'))
        nested=tuple(r.replace('shop/','shop/parent/') for r in RULES)
        subprocess.run(['git','add','.'],cwd=self.root,check=True)
        self.cli(1,'validate')
        self.assertEqual(self.pending()['shop/parent'],'composition')
        self.cli(0,'judge','shop/parent','met','--kind','composition','--reasoning','Both actions are present','--nearest-wrong','Missing refund')
        rows=json.loads(self.cli(0,'graph'))['rules']
        self.assertTrue(rows[0]['reviews']['composition']['current'])
        for r in rows:
            self.assertEqual(r['implementation_files'],['p.py'])
        (self.root/'p.py').write_text('# implements: shop/parent\nv=2\n')
        self.assertEqual(self.pending(),dict.fromkeys(nested,'test'))
        self.spec.write_text(self.spec.read_text().replace('Payment clears','Payment fails'))
        rows=json.loads(self.cli(0,'graph'))['rules']
        self.assertFalse(rows[0]['reviews']['composition']['current'])
        self.assertEqual(rows[0]['composition'],'stale')

    def clean(self):
        report = json.loads(self.cli(0, "validate", "--list", "--json"))
        self.assertEqual((report["status"], report["items"]), ("clean", []))

    def passed_baseline(self):
        self.cli(0, "validate")
        self.clean()

    # spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/only-requested-results-count [cli]
    def test_reject_foreign_and_duplicate_results(self):
        for mode in ("foreign", "duplicate"):
            with self.subTest(mode=mode):
                self.mode.write_text(mode)
                self.cli(1, "validate")
                self.assertEqual((self.root / "last-target").read_text(), "targets-a")
                self.assertEqual(self.pending(), dict.fromkeys(RULES, "test"))

    # spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/only-requested-results-count [cli]
    def test_omitted_result_cannot_reuse_previous_pass(self):
        self.passed_baseline()
        self.mode.write_text("omit")
        self.cli(1, "validate", "--all")
        self.assertEqual(self.pending().get("shop/refund"), "test")
        self.cli(1, "status", "--strict")

    # spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/verify-current-inputs [cli]
    def test_changed_rule_does_not_get_credit(self):
        self.passed_baseline()
        self.mode.write_text("rewrite")
        self.cli(1, "validate", "--all")
        self.assertIn("Cancel the order", self.spec.read_text())
        self.assertEqual(self.pending().get("shop/charge"), "test")
        # Reverting the edit must not revive the interrupted rerun either.
        self.spec.write_text(SPEC)
        self.assertEqual(self.pending().get("shop/charge"), "test")

    # spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/verify-current-inputs [cli]
    def test_unstaged_input_deletion_blocks_validation(self):
        self.cli(1, "validate", "--list")
        (self.root / "project.cfg").unlink()
        self.cli(2, "validate", "--list")

    # spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/run-the-selected-tests-again [cli]
    def test_target_change_runs_the_checks_again(self):
        self.passed_baseline()
        self.project.write_text(PROJECT.replace("targets-a", "targets-b"))
        self.assertEqual(self.pending(), dict.fromkeys(RULES, "test"))
        self.cli(0, "validate")
        self.assertEqual((self.root / "last-target").read_text(), "targets-b")
        self.clean()

    # spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/run-the-selected-tests-again [cli]
    def test_build_file_selects_a_different_test(self):
        self.project.write_text(PROJECT.replace('inputs = ["project.cfg"]', 'selectors = ["project.cfg"]'))
        self.passed_baseline()
        (self.root / "project.cfg").write_text("different targets")
        self.assertEqual(self.pending(), dict.fromkeys(RULES, "test"))
        self.cli(0, "validate")
        self.clean()

    # spec: verification/reviewers-can-distinguish-current-results-from-work-still-to-do/manual-checks-are-reminders [cli]
    def test_manual_only_needs_no_ledger(self):
        self.project.write_text("[method.manual]\n")
        self.spec.write_text('''@manual
Feature: Shop

  Scenario: Haptic feedback
    When A payment succeeds
    Then Check haptic feedback on a physical device
''')
        self.cli(0, "validate")
        report = json.loads(self.cli(0, "validate", "--list", "--json"))
        self.assertEqual(report["status"], "clean")
        [reminder] = report["items"]
        self.assertEqual((reminder["kind"], reminder["state"]), ("manual", "advice"))
        self.assertIn("Check haptic feedback on a physical device", reminder["read"])
        [row] = json.loads(self.cli(0, "status", "--strict", "--json"))
        self.assertEqual(row["state"], "manual")
        self.assertFalse(any((self.root / ".probata/ledger").rglob("*.json")))


unittest.main()
PY
