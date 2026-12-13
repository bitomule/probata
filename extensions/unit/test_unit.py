# spec: adapters/expose-typed-unit-checks [cli]
"""Tests of the unit extension: `describe` of its type and its adequate policy, `check` (no
findings: a unit rule's text is for readers), `run` through Bazel (a fake one), and its protocol
answers. Run: python3 extensions/unit/test_unit.py"""

import json
import subprocess
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).parent
EXT = HERE / "probata-unit"
EXAMPLE = HERE / ".." / ".." / "examples" / "deeplink"
TEST = "App/Deeplink/Tests/ChatbotDeeplinkTests.swift"
CONFIG = {"tests": ["App/**/Tests/*.swift"], "command": ["tools/fake-bazel"], "test": ["--config=testing"]}
ID = "c/r"


def ask(request):
    request = dict(request, protocol="probata.extension/1")
    p = subprocess.run([sys.executable, str(EXT)], input=json.dumps(request), capture_output=True, text=True, cwd=EXAMPLE)
    return p.returncode, json.loads(p.stdout)


def rule(rid=ID):
    return {"id": rid, "properties": {"when": "w", "then": "t", "examples": ["`x://one` opens"]}}


class Describe(unittest.TestCase):
    def test_the_type_has_when_then_and_text_examples_and_reads_its_globs_from_the_settings(self):
        code, out = ask({"request": "describe", "config": CONFIG})
        self.assertEqual(code, 0, out)
        t = out["types"][0]
        self.assertEqual((t["name"], t["evidence"]["globs"]), ("unit", ["App/**/Tests/*.swift"]))
        props = {p["name"]: (p["type"], p["required"]) for p in t["properties"]}
        self.assertEqual(props, {"when": ("Text", True), "then": ("Text", True), "examples": ("[Text]", False)})
        code, out = ask({"request": "describe", "config": {}})
        self.assertEqual(code, 1)
        self.assertIn("say which files are tests", out["error"])

    def test_an_adequate_judgement_is_optional(self):
        _, out = ask({"request": "describe", "config": CONFIG})
        self.assertEqual(out["types"][0]["adequate"], "optional")


class Check(unittest.TestCase):
    def test_nothing_about_the_text_is_checked(self):
        # `when`, `then` and the examples are for readers: the proof is the cited test passing.
        test = 'final class T: QuickSpec {\n  // ' 'spec: c/r\n  it("works") { expect(1).to(equal(2)) }\n}\n'
        code, out = ask({"request": "check", "config": CONFIG, "rule": rule(), "evidence": [{"path": "T.swift", "content": test}]})
        self.assertEqual(code, 0, out)
        self.assertEqual((out["rule"], out["findings"], out["inputs"]), (ID, [], ["T.swift"]))

    def test_the_settings_are_still_checked(self):
        code, out = ask({"request": "check", "config": {"tests": ["*"], "colour": "red"}, "rule": rule(), "evidence": []})
        self.assertEqual(code, 1)
        self.assertIn("unknown setting `colour`", out["error"])


class Run(unittest.TestCase):
    def test_run_finds_the_targets_and_tests_them(self):
        r = rule()
        evidence = [{"path": TEST, "content": None}]
        code, out = ask({"request": "run", "config": CONFIG, "rule": r, "evidence": evidence, "params": {}})
        self.assertEqual(code, 0, out)
        self.assertEqual((out["passed"], out["detail"], out["inputs"]), (True, "//App/Deeplink:DeeplinkTests passed", [TEST]))
        broken = dict(CONFIG, command=["false"])
        code, out = ask({"request": "run", "config": broken, "rule": r, "evidence": evidence, "params": {}})
        self.assertEqual(code, 1)
        self.assertIn("`false query", out["error"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
