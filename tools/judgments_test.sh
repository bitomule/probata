#!/usr/bin/env bash
# Judgment methods through the public CLI only.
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
SPEC = '''component cart {
  owns "src/"
}

method shots;
method look judged capture;
method review judged person;

runner shots "runner" {
  inputs: ["project.cfg"]
}

rule "Total includes shipping" {
  when: "A basket holds items that ship"
  then: "The cart screen shows the total with shipping"
  verify: [shots, look]
  criteria: ["The total line says that shipping is included"]
  evidence: ["captures/cart-*.png"]
}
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
        self.spec = self.root / "cart.probata"
        self.spec.write_text(SPEC)
        runner = self.root / "runner"
        runner.write_text(RUNNER)
        runner.chmod(0o755)
        (self.root / "project.cfg").write_text("fixture")
        (self.root / "src").mkdir()
        (self.root / "src" / "cart.py").write_text("total = 1\n")
        (self.root / "cart_snapshot.py").write_text("# " + f"spec: {RULE} [shots]\n")
        (self.root / "captures").mkdir()
        self.capture = self.root / "captures" / "cart-light.png"
        self.capture.write_bytes(b"\x89PNG first")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    # spec: library/programs-can-use-probata-as-a-library/specs-with-errors-list-and-record-nothing [cli]
    def test_specs_with_errors_list_and_record_nothing(self):
        (self.root / "broken.probata").write_text("component broken {\n")
        for command in (["validate", "--list"], ["status"], ["validate"], ["judge", RULE, "met", "--method", "look", "--by", "agent", *REASONING]):
            done = subprocess.run([PROBATA, *command, "--root", str(self.root), str(self.root)], capture_output=True, text=True)
            self.assertNotEqual(done.returncode, 0, command)
            self.assertIn("fix the errors first", done.stderr, command)
        self.assertFalse((self.root / ".probata").exists(), "something was recorded")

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

    # spec: verification/people-and-agents-judge-what-tests-cannot/declare-judgment-methods [cli]
    def test_judgment_methods_say_what_they_look_at_and_who_judges(self):
        self.cli(0, "check")
        for wrong in ["method look judged capture video;", "method look judged robot;",
                      "method look judged agent by person;", "method look judged capture by robot;",
                      "method look judged capture uses ui/shots;", "method manual judged person;"]:
            self.spec.write_text(SPEC.replace("method look judged capture;", wrong))
            self.assertIn("error[P119]", self.cli(1, "check"), wrong)
        self.spec.write_text(SPEC + "\nmachine Basket {\n  verify: [look];\n  states open*, paid!;\n  pay: open -> paid;\n}\n")
        self.assertEqual(self.check("P119"), 1)
        self.spec.write_text(SPEC.replace("method look judged capture;", "method look judged video by person;"))
        self.cli(0, "check")

    # spec: verification/people-and-agents-judge-what-tests-cannot/rules-say-what-is-judged-and-on-what [cli]
    def test_judged_rules_give_criteria_and_evidence(self):
        self.edit('  criteria: ["The total line says that shipping is included"]\n', "")
        self.assertEqual(self.check("P123"), 1)
        self.spec.write_text(SPEC.replace('  evidence: ["captures/cart-*.png"]\n', ""))
        self.assertEqual(self.check("P124"), 1)
        for value in ["[]", '[""]', "[look]", '"text"']:
            self.spec.write_text(SPEC.replace('["The total line says that shipping is included"]', value))
            self.assertEqual(self.check("P123"), 1, value)
        for value in ["[]", '["/abs/cart.png"]', '["../cart.png"]']:
            self.spec.write_text(SPEC.replace('["captures/cart-*.png"]', value))
            self.assertEqual(self.check("P124"), 1, value)
        # Criteria and evidence belong to rules a judge reads.
        self.spec.write_text(SPEC.replace("verify: [shots, look]", "verify: [shots]"))
        self.assertEqual((self.check("P123"), self.check("P124")), (1, 1))
        self.spec.write_text(SPEC.replace("verify: [shots, look]", "verify: [shots, review]"))
        self.assertEqual((self.check("P123"), self.check("P124")), (0, 1))

    # spec: verification/people-and-agents-judge-what-tests-cannot/record-a-judgment [cli]
    def test_a_judgment_is_recorded_until_what_it_judged_changes(self):
        self.assertEqual(self.judgments(), [("look", "missing")])
        self.cli(1, "validate")
        # Pending judgments do not hold back the adequate review of the tests.
        self.cli(0, "judge", RULE, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", "A total without shipping")
        self.assertEqual(self.judgments(), [("look", "missing")])
        self.assertIn("judged by agent", self.cli(1, "judge", RULE, "met", "--method", "look", "--by", "person", *REASONING))
        self.assertIn("judged by agent", self.cli(1, "judge", RULE, "met", "--method", "look", *REASONING))
        self.assertIn("no judgment method `shots`", self.cli(1, "judge", RULE, "met", "--method", "shots", "--by", "agent", *REASONING))
        self.cli(1, "judge", RULE, "met", "--method", "look", "--by", "agent")
        self.cli(0, "judge", RULE, "met", "--method", "look", "--by", "agent", *REASONING)
        entry = json.loads((self.root / ".probata/ledger/cart/methods/total-includes-shipping/look.json").read_text())
        self.assertEqual([e.split(" ")[0] for e in entry["entries"][0]["evidence"]], ["captures/cart-light.png"])
        record = json.loads((self.root / ".probata/runs/judgements.jsonl").read_text().splitlines()[-1])
        self.assertEqual((record["kind"], record["method"], record["by"]), ("judgment", "look", "agent"))
        self.cli(0, "validate", "--list")
        # A new evidence file, a changed one or new criteria reopen it.
        self.capture.write_bytes(b"\x89PNG second")
        self.assertEqual(self.judgments(), [("look", "stale")])
        self.cli(0, "judge", RULE, "unmet", "--method", "look", "--by", "agent", *REASONING)
        self.assertEqual(self.judgments(), [("look", "unmet")])
        self.cli(0, "judge", RULE, "met", "--method", "look", "--by", "agent", *REASONING)
        self.cli(0, "validate", "--list")
        self.edit("shipping is included", "shipping is included and named")
        self.assertEqual(self.judgments(), [("look", "stale")])
        self.edit('["captures/cart-*.png"]', '["captures/cart-*.png", "captures/missing.png"]')
        self.assertEqual(self.judgments(), [("look", "missing")])
        self.assertIn("matches no file", self.cli(1, "judge", RULE, "met", "--method", "look", "--by", "agent", *REASONING))

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/rules-rest-on-approved-assets [cli]
    def test_a_new_version_of_an_asset_reopens_the_rule(self):
        (self.root / "design").mkdir()
        design = self.root / "design" / "cart.png"
        design.write_bytes(b"\x89PNG approved")
        subprocess.run(["git", "add", "design"], cwd=self.root, check=True)
        self.edit('  evidence:', '  assets: ["design/*.png"]\n  evidence:')
        self.cli(0, "check")
        self.cli(1, "validate")
        self.cli(0, "judge", RULE, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", "A total without shipping")
        self.cli(0, "judge", RULE, "met", "--method", "look", "--by", "agent", *REASONING)
        self.cli(0, "validate", "--list")
        items = json.loads(self.cli(0, "validate", "--list", "--json"))["items"]
        self.assertEqual(items, [])
        design.write_bytes(b"\x89PNG approved again")
        kinds = sorted((i["kind"], i["state"]) for i in json.loads(self.cli(1, "validate", "--list", "--json"))["items"])
        self.assertEqual(kinds, [("judgment", "stale"), ("test", "stale")])
        self.edit('"design/*.png"', '"design/*.svg"')
        self.assertIn("asset `design/*.svg` of cart/total-includes-shipping matches no tracked file", self.cli(2, "validate", "--list"))
        self.edit('["design/*.svg"]', '["../design.png"]')
        self.assertIn("error[P126]", self.cli(1, "check"))


GUARD = '''component old {
  owns "src/"
}

method review judged agent;

rule "Safe" {
  when: "A caller asks whether an action is allowed"
  then: "Nothing is allowed"
  verify: [review]
  criteria: ["allowed() never returns true"]
}
'''


class CodeJudgments(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "old.probata").write_text(GUARD)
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

    # spec: verification/people-and-agents-judge-what-tests-cannot/a-code-judgment-rests-on-the-code-it-reads [cli]
    def test_a_code_judgment_reopens_when_its_implementation_changes(self):
        self.assertEqual(self.judgments(), [("review", "missing")])
        self.cli(0, "judge", "old/safe", "met", "--method", "review", "--by", "agent", "--reasoning", "checked")
        self.cli(0, "validate", "--list")
        self.unrelated.write_text("fn unrelated() { 1; }\n")
        self.cli(0, "validate", "--list")
        self.code.write_text(self.code.read_text().replace("{false}", "{true}"))
        self.assertEqual(self.judgments(), [("review", "stale")])


ORCHARD = '''component orchard {
  owns "src/"
}

method banana;
method kiwi judged person;
method unit;

rule "Ripe fruit is sold first" {
  when: "A crate holds ripe and unripe fruit"
  then: "The ripe fruit is offered first"
  verify: [banana, kiwi, unit]
  criteria: ["The shelf shows the ripe fruit before the rest"]
}
'''


class ProjectMethods(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "orchard.probata").write_text(ORCHARD)
        (self.root / "src").mkdir()
        (self.root / "src" / "orchard.py").write_text("ripe = True\n")
        (self.root / "orchard_test.py").write_text("# " + "spe" + "c: orchard/ripe-fruit-is-sold-first [unit]\n")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout

    # spec: verification/projects-name-their-own-methods [cli]
    def test_a_rule_requires_every_method_its_project_names(self):
        self.assertFalse((self.root / "extensions").exists())
        self.cli(0, "check")
        items = json.loads(self.cli(1, "validate", "--list", "--json"))["items"]
        listed = sorted((i["subject"], i["method"], i["kind"]) for i in items)
        self.assertEqual(listed, [
            ("orchard/ripe-fruit-is-sold-first", "banana", "untested"),
            ("orchard/ripe-fruit-is-sold-first", "kiwi", "judgment"),
            ("orchard/ripe-fruit-is-sold-first", "unit", "unrun"),
        ])


unittest.main(argv=["judgments"], verbosity=2)
PY
