#!/usr/bin/env bash
# Where a rule is seen, through the public CLI only.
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
  screens [cart, checkout]
}

method unit;
method shots sees snapshot;

runner shots "runner" {
  inputs: ["project.cfg"]
}

rule "Total includes shipping" {
  when: "A basket holds items that ship"
  then: "The cart screen shows the total with shipping"
  verify: [shots]
  seen in: snapshot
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


class Places(unittest.TestCase):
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
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True, timeout=15)
        self.assertEqual(p.returncode, expected, (args, self.spec.read_text(), p.stdout, p.stderr))
        return p.stdout + p.stderr

    def edit(self, old, new):
        text = self.spec.read_text()
        self.assertIn(old, text)
        self.spec.write_text(text.replace(old, new))

    # spec: verification/rules-are-proved-where-they-are-seen/screens-need-a-place [cli]
    def test_a_component_with_screens_needs_a_place(self):
        self.cli(0, "check")
        self.edit("  seen in: snapshot\n", "")
        message = self.cli(1, "check")
        self.assertIn("cart.probata:13:1: error[P130]", message)
        self.edit('  screens [cart, checkout]\n', '  screens [cart, checkout]\n  seen in snapshot\n')
        self.cli(0, "check")

    # spec: verification/rules-are-proved-where-they-are-seen/invalid-places-and-screens [cli]
    def test_unknown_places_and_screen_ids_are_refused(self):
        for old, new, line in [
            ("seen in: snapshot", "seen in: browser", 17),
            ("method shots sees snapshot;", "method shots sees device;", 7),
            ("screens [cart, checkout]", "screens [cart, Checkout]", 3),
            ("screens [cart, checkout]", "screens [cart, cart]", 3),
        ]:
            with self.subTest(new=new):
                self.spec.write_text(SPEC)
                self.edit(old, new)
                self.assertIn(f"cart.probata:{line}:", self.cli(1, "check"))
                self.assertIn("error[P131]", self.cli(1, "check"))

    # spec: verification/rules-are-proved-where-they-are-seen/methods-must-see-the-place [cli]
    def test_a_rule_proved_below_its_place_fails_check_before_anything_runs(self):
        self.edit("seen in: snapshot", "seen in: app")
        message = self.cli(1, "check")
        self.assertIn("error[P132]", message)
        self.assertIn("shots sees snapshot", message)
        self.cli(1, "verify")
        self.assertFalse((self.root / ".probata" / "ledger").exists())
        self.spec.write_text(SPEC)
        self.edit("verify: [shots]", "verify: [unit]")
        self.assertIn("error[P132]", self.cli(1, "check"))

    # spec: verification/rules-are-proved-where-they-are-seen/outputs-carry-the-places [cli]
    def test_validate_graph_and_view_carry_the_places(self):
        want = {
            "methods": {"unit": "test", "shots": "snapshot"},
            "components": {"cart": {"seen_in": None, "screens": ["cart", "checkout"]}},
            "rules": {RULE: {"seen_in": "snapshot", "from": "rule"}},
        }
        self.assertEqual(json.loads(self.cli(1, "validate", "--list", "--json"))["places"], want)
        self.assertEqual(json.loads(self.cli(0, "graph"))["places"], want)
        self.assertEqual(json.loads(self.cli(0, "view"))["places"], want)

    # spec: verification/rules-are-proved-where-they-are-seen/places-are-read [cli]
    def test_places_are_canonical_as_written(self):
        self.cli(0, "fmt", "--check", "cart.probata")
        self.spec.write_text(SPEC.replace("screens [cart, checkout]", "screens [ cart ,checkout ]")
                             .replace("seen in: snapshot", "seen in:snapshot"))
        self.cli(0, "fmt", "cart.probata")
        self.assertEqual(self.spec.read_text(), SPEC)

    # spec: verification/rules-are-proved-where-they-are-seen/places-stay-out-of-fingerprints [cli]
    def test_adding_or_changing_a_place_reopens_nothing(self):
        self.edit("  seen in: snapshot\n", "")
        self.edit('  screens [cart, checkout]\n', "")
        self.cli(1, "verify")
        self.cli(0, "judge", RULE, "met", "--kind", "adequate",
                 "--reasoning", "Synthetic review in an isolated workspace",
                 "--nearest-wrong", "A total without shipping")
        self.cli(0, "validate", "--list")
        self.edit('  owns "src/"\n', '  owns "src/"\n  screens [cart]\n  seen in test\n')
        self.edit("  verify: [shots]\n", "  verify: [shots]\n  seen in: snapshot\n")
        self.cli(0, "validate", "--list")
        self.edit("seen in: snapshot", "seen in: test")
        self.cli(0, "validate", "--list")
        self.edit("with shipping", "with shipping and taxes")
        self.cli(1, "validate", "--list")


unittest.main(argv=["places"], verbosity=2)
PY
