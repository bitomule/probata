#!/usr/bin/env bash
# Judgments through the public CLI only.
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
PROJECT = '''[judge.capture]
by = "agent"

[runner.shots]
path = "runner"
inputs = ["project.cfg"]
'''
SPEC = '''Feature: Cart

  @shots @capture
  Scenario: Total includes shipping
    Criteria: The total line says that shipping is included
    Evidence: captures/cart-*.png
    When A basket holds items that ship
    Then The cart screen shows the total with shipping
'''
RUNNER = '''#!/usr/bin/env python3
import json
import sys

req = json.load(sys.stdin)
reply = {"protocol": "probata.methods/1"}
ids = sorted(c["id"] for c in req["checks"])
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "batch", "satisfies": ids, "inputs": ["project.cfg"], "payload": {}}]
else:
    reply["results"] = [{"id": key, "passed": True, "detail": "fixture"} for key in ids]
print(json.dumps(reply))
'''
RULE = "cart/total-includes-shipping"
REASONING = ("--reasoning", "The capture shows the total line with shipping included")


class Judgments(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.spec = self.root / "cart.feature"
        self.spec.write_text(SPEC)
        self.project = self.root / "probata.toml"
        self.project.write_text(PROJECT)
        runner = self.root / "runner"
        runner.write_text(RUNNER)
        runner.chmod(0o755)
        (self.root / "project.cfg").write_text("fixture")
        (self.root / "src").mkdir()
        (self.root / "src" / "cart.py").write_text("# " + "implements: cart\ntotal = 1\n")
        (self.root / "cart_snapshot.py").write_text("# " + f"spec: {RULE}\n")
        (self.root / "captures").mkdir()
        self.capture = self.root / "captures" / "cart-light.png"
        self.capture.write_bytes(b"\x89PNG first")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(p.returncode, expected, (args, self.spec.read_text(), p.stdout, p.stderr))
        return p.stdout + p.stderr

    def edit(self, old, new):
        text = self.spec.read_text()
        self.assertIn(old, text)
        self.spec.write_text(text.replace(old, new))

    def judgments(self):
        items = json.loads(self.cli(1, "validate", "--list", "--json"))["items"]
        return [(i["method"], i["state"]) for i in items if i["kind"] == "judgment"]

    def check(self, code):
        return self.cli(1, "check").count(f"error[{code}]")

    # spec: verification/people-and-agents-judge-what-tests-cannot/four-judgments-are-built-in
    def test_judgments_say_what_they_look_at_and_who_judges(self):
        self.cli(0, "check")
        for wrong in ['[judge.robot]', '[judge.agent]\nby = "person"', '[judge.capture]\nby = "robot"',
                      '[judge.capture]\nuses = "ui/shots"', '[judge.manual]']:
            self.project.write_text(PROJECT.replace('[judge.capture]\nby = "agent"', wrong))
            self.assertIn("error[G011]", self.cli(1, "check"), wrong)
        self.project.write_text(PROJECT.replace('[judge.capture]\nby = "agent"\n', ""))
        self.cli(0, "check")
        machine = self.root / "cart.toml"
        machine.write_text('[machine.Basket]\nverify = ["capture"]\nstates = ["open*", "paid!"]\ntransitions = [{ event = "pay", from = "open", to = "paid" }]\n')
        self.assertEqual(self.check("P119"), 1)
        machine.unlink()
        self.project.write_text(PROJECT.replace('[judge.capture]\nby = "agent"', '[judge.video]\nby = "person"'))
        self.cli(0, "check")

    # spec: verification/people-and-agents-judge-what-tests-cannot/rules-say-what-is-judged-and-on-what
    def test_judged_rules_give_criteria_and_evidence(self):
        self.edit("    Criteria: The total line says that shipping is included\n", "")
        self.assertEqual(self.check("P123"), 1)
        self.spec.write_text(SPEC.replace("    Evidence: captures/cart-*.png\n", ""))
        self.assertEqual(self.check("P124"), 1)
        for value in ["/abs/cart.png", "../cart.png"]:
            self.spec.write_text(SPEC.replace("captures/cart-*.png", value))
            self.assertEqual(self.check("P124"), 1, value)
        # Criteria and evidence belong to rules a judge reads.
        self.spec.write_text(SPEC.replace("@shots @capture", "@shots"))
        self.assertEqual((self.check("P123"), self.check("P124")), (1, 1))
        self.spec.write_text(SPEC.replace("@shots @capture", "@shots @agent"))
        self.assertEqual((self.check("P123"), self.check("P124")), (0, 1))

    # spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment
    def test_a_judgment_is_recorded_until_what_it_judged_changes(self):
        self.assertEqual(self.judgments(), [("capture", "missing")])
        self.cli(1, "validate")
        # Pending judgments do not hold back the adequate review of the tests.
        self.cli(0, "judge", RULE, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", "A total without shipping")
        self.assertEqual(self.judgments(), [("capture", "missing")])
        self.assertIn("judged by agent", self.cli(1, "judge", RULE, "met", "--method", "capture", "--by", "person", *REASONING))
        self.assertIn("judged by agent", self.cli(1, "judge", RULE, "met", "--method", "capture", *REASONING))
        self.assertIn("has no `shots` judgment", self.cli(1, "judge", RULE, "met", "--method", "shots", "--by", "agent", *REASONING))
        self.cli(1, "judge", RULE, "met", "--method", "capture", "--by", "agent")
        self.cli(0, "judge", RULE, "met", "--method", "capture", "--by", "agent", *REASONING)
        # In git the ledger is the ref refs/probata/ledger, not files of the work tree.
        shown = subprocess.run(["git", "show", "refs/probata/ledger:cart/methods/total-includes-shipping/capture.json"],
                               cwd=self.root, capture_output=True, text=True, check=True)
        entry = json.loads(shown.stdout)
        self.assertEqual([e.split(" ")[0] for e in entry["entries"][0]["evidence"]], ["captures/cart-light.png"])
        record = json.loads((self.root / ".probata/runs/judgements.jsonl").read_text().splitlines()[-1])
        self.assertEqual((record["kind"], record["method"], record["by"]), ("judgment", "capture", "agent"))
        self.cli(0, "validate", "--list")
        # A new evidence file, a changed one or new criteria reopen it.
        self.capture.write_bytes(b"\x89PNG second")
        self.assertEqual(self.judgments(), [("capture", "stale")])
        self.cli(0, "judge", RULE, "unmet", "--method", "capture", "--by", "agent", *REASONING)
        self.assertEqual(self.judgments(), [("capture", "unmet")])
        self.cli(0, "judge", RULE, "met", "--method", "capture", "--by", "agent", *REASONING)
        self.cli(0, "validate", "--list")
        self.edit("shipping is included", "shipping is included and named")
        self.assertEqual(self.judgments(), [("capture", "stale")])
        self.edit("    Evidence: captures/cart-*.png\n", "    Evidence: captures/cart-*.png\n    Evidence: captures/missing.png\n")
        self.assertEqual(self.judgments(), [("capture", "missing")])
        self.assertIn("matches no file", self.cli(1, "judge", RULE, "met", "--method", "capture", "--by", "agent", *REASONING))

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets
    def test_a_new_version_of_an_asset_reopens_the_rule(self):
        (self.root / "design").mkdir()
        design = self.root / "design" / "cart.png"
        design.write_bytes(b"\x89PNG approved")
        subprocess.run(["git", "add", "design"], cwd=self.root, check=True)
        self.edit("    Evidence:", "    Assets: design/*.png\n    Evidence:")
        self.cli(0, "check")
        self.cli(1, "validate")
        self.cli(0, "judge", RULE, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", "A total without shipping")
        self.cli(0, "judge", RULE, "met", "--method", "capture", "--by", "agent", *REASONING)
        self.cli(0, "validate", "--list")
        items = json.loads(self.cli(0, "validate", "--list", "--json"))["items"]
        self.assertEqual(items, [])
        design.write_bytes(b"\x89PNG approved again")
        kinds = sorted((i["kind"], i["state"]) for i in json.loads(self.cli(1, "validate", "--list", "--json"))["items"])
        self.assertEqual(kinds, [("judgment", "stale"), ("test", "stale")])
        self.edit("design/*.png", "design/*.svg")
        self.assertIn("asset `design/*.svg` of cart/total-includes-shipping matches no file", self.cli(2, "validate", "--list"))
        self.edit("design/*.svg", "../design.png")
        self.assertIn("error[P126]", self.cli(1, "check"))


GUARD = '''@agent
Feature: Old

  Scenario: Safe
    Criteria: allowed() never returns true
    When A caller asks whether an action is allowed
    Then Nothing is allowed
'''


class CodeJudgments(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "old.feature").write_text(GUARD)
        (self.root / "probata.toml").write_text("")
        (self.root / "src").mkdir()
        self.code = self.root / "src" / "safe.rs"
        self.code.write_text("// " + "implements: old/safe\nfn allowed() -> bool {false}\n")
        (self.root / "lib").mkdir()
        self.unrelated = self.root / "lib" / "unrelated.rs"
        self.unrelated.write_text("fn unrelated() {}\n")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout

    def judgments(self):
        items = json.loads(self.cli(1, "validate", "--list", "--json"))["items"]
        return [(i["method"], i["state"]) for i in items if i["kind"] == "judgment"]

    # spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-rests-on-the-code-it-reads
    def test_a_code_judgment_reopens_when_its_implementation_changes(self):
        self.assertEqual(self.judgments(), [("agent", "missing")])
        self.cli(0, "judge", "old/safe", "met", "--method", "agent", "--by", "agent", "--reasoning", "checked")
        self.cli(0, "validate", "--list")
        self.unrelated.write_text("fn unrelated() { 1; }\n")
        self.cli(0, "validate", "--list")
        self.code.write_text(self.code.read_text().replace("{false}", "{true}"))
        self.assertEqual(self.judgments(), [("agent", "stale")])


ORCHARD = '''@banana @person
Feature: Orchard

  Scenario: Ripe fruit is sold first
    Criteria: The shelf shows the ripe fruit before the rest
    When A crate holds ripe and unripe fruit
    Then The ripe fruit is offered first
'''


class Proofs(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "orchard.feature").write_text(ORCHARD)
        (self.root / "probata.toml").write_text('[runner.banana]\n\n[runner.pear]\n')
        (self.root / "src").mkdir()
        (self.root / "src" / "orchard.py").write_text("# " + "implements: orchard/ripe-fruit-is-sold-first\nripe = True\n")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout

    # spec: verification/a-rule-is-proved-by-tests-judgments-or-both
    def test_a_rule_requires_its_tests_and_its_judgment(self):
        self.assertFalse((self.root / "extensions").exists())
        self.cli(0, "check")
        items = json.loads(self.cli(1, "validate", "--list", "--json"))["items"]
        listed = sorted((i["subject"], i["method"], i["kind"]) for i in items)
        self.assertEqual(listed, [
            ("orchard/ripe-fruit-is-sold-first", "banana", "untested"),
            ("orchard/ripe-fruit-is-sold-first", "person", "judgment"),
        ])
        (self.root / "orchard_test.py").write_text("# " + "spe" + "c: orchard/ripe-fruit-is-sold-first\n")
        items = json.loads(self.cli(1, "validate", "--list", "--json"))["items"]
        self.assertEqual(sorted((i["method"], i["kind"]) for i in items), [("banana", "unrun"), ("person", "judgment")])


unittest.main(argv=["judgments"], verbosity=2)
PY
