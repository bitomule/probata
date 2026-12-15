# spec: protocol/projects-can-connect-independent-tools-and-check-their-results/read-fresh-individual-evidence [cli]
"""Public protocol checks. Invoked by tools/extensions_test.sh."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

EXT = Path(__file__).resolve().with_name("probata-suite")
PROTOCOL = "probata.methods/1"
SOURCE = "tests/test_charge.py"


def check(rule, *lines, file=SOURCE):
    return {"id": f"{rule}[cli]", "rule": rule, "files": [file],
            "links": [{"file": file, "line": line} for line in lines]}


class Suite(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        (self.root / "tests").mkdir()
        (self.root / SOURCE).write_text(
            "# " "spec: c/full [cli]\n@mark\ndef test_charge(): pass\n"
            "# " "spec: c/free [cli]\nasync def test_free(): pass\n"
            "# " "spec: c/full [cli] junit: detail\n"
        )
        self.checks = [check("c/full", 1, 6), check("c/free", 4)]
        self.config = {"command": [sys.executable, "-c", "open('counter','a').write('a'); print(42)"],
                       "tests": ["tests/**/*.py"]}

    def ask(self, kind, expect=0, **extra):
        req = {"protocol": PROTOCOL, "request": kind, "method": "cli",
               "checks": self.checks, "config": self.config, **extra}
        p = subprocess.run([sys.executable, str(EXT)], input=json.dumps(req), cwd=self.root,
                           text=True, capture_output=True, timeout=10)
        self.assertEqual(p.returncode, expect, (p.stdout, p.stderr))
        answer = json.loads(p.stdout)
        self.assertEqual(answer.pop("protocol"), PROTOCOL)
        return answer

    def execute(self, expect=0):
        tasks = self.ask("resolve")["tasks"]
        self.assertEqual(len(tasks), 1)
        self.assertEqual(tasks[0]["satisfies"], ["c/free[cli]", "c/full[cli]"])
        reply = self.ask("run", expect=expect, task=tasks[0])
        if expect:
            return reply["error"]
        results = reply["results"]
        self.assertEqual([i["id"] for i in results], tasks[0]["satisfies"])
        return [i["passed"] for i in results]

    def junit(self, xml, code=0):
        self.config["command"] = [
            sys.executable, "-c", "import sys; open(sys.argv[1], 'w').write(sys.argv[2]); sys.exit(int(sys.argv[3]))",
            "{junit}", xml, str(code),
        ]

    def test_suites_run_once_for_multiple_rules_with_no_command_during_resolution(self):
        self.assertEqual(self.execute(), [True, True])
        self.assertEqual((self.root / "counter").read_text(), "a")
        self.config["command"] = [sys.executable, "-c", "raise SystemExit(1)"]
        self.assertEqual(self.execute(), [False, False])

    def test_run_rejects_extra_claim_before_starting_the_command(self):
        task = self.ask("resolve")["tasks"][0]
        task["satisfies"].append("c/other[cli]")
        self.ask("run", expect=1, task=task)
        self.assertFalse((self.root / "counter").exists())

    def test_invalid_requests_and_files_do_not_produce_a_task(self):
        for args in ({"checks": []}, {"checks": self.checks * 2}, {"method": "other"},
                     {"protocol": "old"}, {"config": {"command": "echo OK"}},
                     {"config": dict(self.config, tests=["*.py"])}, {"config": dict(self.config, typo=True)}):
            self.assertIn("error", self.ask("resolve", expect=1, **args))
        self.config["command"] = ["./does-not-exist"]
        self.assertIn("does-not-exist", self.execute(expect=1))

    def test_junit_all_claimed_tests_must_appear_and_pass(self):
        self.junit('<testsuites xmlns="urn:x"><testsuite><testcase name="test_charge"/>'
                   '<testcase name="tests::test_free"/><testcase name="detail"/></testsuite></testsuites>')
        self.assertEqual(self.execute(), [True, True])
        self.junit('<testsuite><testcase name="test_charge"/><testcase name="test_free"/></testsuite>')
        self.assertEqual(self.execute(), [True, False])  # Missing detail even though the suite succeeded.
        self.junit('<testsuite><testcase name="test_charge"/><testcase name="test_free"><skipped/></testcase>'
                   '<testcase name="detail"/></testsuite>')
        self.assertEqual(self.execute(), [False, True])

    def test_only_explained_test_failures_permit_partial_credit(self):
        xml = ('<testsuite><testcase name="test_charge"/><testcase name="test_charge"><error/></testcase>'
               '<testcase name="test_free"/><testcase name="detail"/></testsuite>')
        self.junit(xml, 1)
        self.assertEqual(self.execute(), [True, False])
        self.junit(xml, 2)
        self.assertEqual(self.execute(), [False, False])
        self.junit(xml.replace("<error/>", ""), 1)
        self.assertEqual(self.execute(), [False, False])

    def test_wrong_file_and_ambiguous_names_do_not_count(self):
        self.junit('<testsuite><testcase file="elsewhere.py" name="test_charge"/><testcase name="detail"/>'
                   '<testcase name="test_free" classname="A"/><testcase name="test_free" classname="B"/></testsuite>')
        self.assertEqual(self.execute(), [False, False])

    def test_two_files_with_the_same_name_need_file_evidence(self):
        other = "tests/other.py"
        (self.root / other).write_text("# " "spec: c/full [cli]\ndef test_free(): pass\n")
        self.checks[0] = check("c/full", 1, file=other)
        self.junit('<testsuite><testcase name="test_free"/></testsuite>')
        self.assertEqual(self.execute(), [False, False])
        self.junit('<testsuite><testcase file="tests/other.py" name="test_free"/></testsuite>')
        self.assertEqual(self.execute(), [False, True])

    def test_missing_stale_and_invalid_reports_never_fall_back_to_exit_status(self):
        (self.root / "results.xml").write_text('<testsuite><testcase name="test_free"/></testsuite>')
        self.config["command"] = [sys.executable, "-c", "pass", "{junit}"]
        self.assertIn("did not produce", self.execute(expect=1))
        for xml in ["<broken>", "<testsuite/>", "<!DOCTYPE bogus><testsuite/>"]:
            self.junit(xml)
            self.assertTrue(self.execute(expect=1))


if __name__ == "__main__":
    unittest.main()
