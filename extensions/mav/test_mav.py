# spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/resolve-a-flow-with-what-it-replays [cli]
# spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/pass-only-a-replayed-flow-that-ran-every-step [cli]
# spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/a-flow-mav-could-not-run-records-nothing [cli]
"""The mav extension against a fake mav. No simulator, no mav needed."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

EXE = Path(__file__).absolute().with_name("probata-mav")
PROTOCOL = "probata.methods/1"
FLOW = """# spec: c/checkout [flow]
name: checkout
steps:
  - network.mock:
      file: mocks/checkout.har
      strict: true
  - include: { file: shared/login.yaml }
  - open: {}
  - wait: { id: checkout, timeout: 5s }
"""
LOGIN = """steps:
  - network.mock: { replay: ../mocks/login.har }
  - tap: { id: login }
"""
FAKE = """
import json, os, sys
from pathlib import Path
args = sys.argv[1:]
with open("calls", "a") as log:
    print(json.dumps({"args": args, "record": os.environ.get("MAV_RECORD_MOCKS")}), file=log)
if args[:2] == ["flow", "lint"]:
    bad = Path("lint-fails").exists() and Path("lint-fails").read_text() == args[2]
    print("fail code=flow_lint_failed errors=1" if bad else "ok cmd=flow.lint errors=0")
    sys.exit(1 if bad else 0)
assert args[0] == "run"
flow = args[1]
scenario = json.loads(Path("scenario").read_text()).get(flow, {})
junit = args[args.index("--junit") + 1]
run = scenario.get("run", "a1b2c3d4")
folder = Path(".mav/runs") / run
(folder / "steps").mkdir(parents=True, exist_ok=True)
(folder / "steps" / "01_checkout.png").write_bytes(b"png")
(folder / "network-mock.jsonl").unlink(missing_ok=True)
if "requests" in scenario:
    (folder / "network-mock.jsonl").write_text("".join(json.dumps(r) + "\\n" for r in scenario["requests"]))
code = scenario.get("code")
body = f'<failure type="{code}" message="flow failed">fail code={code}</failure>' if code else ""
out = scenario.get("out", f"ok cmd=run run={run} steps=4")
Path(junit).write_text(f'<testsuites><testsuite name="mav"><testcase name="x" classname="flows.x">'
                       f'<properties><property name="run" value="{run}"/></properties>{body}'
                       f'<system-out>{out}</system-out></testcase></testsuite></testsuites>')
sys.exit(scenario.get("exit", 1 if code else 0))
"""
REPLAYED = [{"event": "request", "type": "replayed", "method": "GET", "url": "https://api.example.com/item",
             "reached_server": False}]


class Mav(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "fake mav.py").write_text(FAKE)
        for path, text in {"flows/checkout.yaml": FLOW, "flows/shared/login.yaml": LOGIN,
                           "flows/mocks/checkout.har": "{}", "flows/mocks/login.har": "{}",
                           "flows/plain.yaml": "# spec: c/plain [flow]\nsteps:\n  - open: {}\n",
                           ".mav/config.yaml": "launch: {}\n"}.items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_text(text)
        self.scenario({})
        self.cfg = {"flows": ["flows/*.yaml"], "command": [sys.executable, "fake mav.py"]}
        self.req = {"protocol": PROTOCOL, "request": "resolve", "method": "flow", "config": self.cfg,
                    "checks": [{"id": "c/checkout[flow]", "rule": "c/checkout", "files": ["flows/checkout.yaml"],
                                "links": [{"file": "flows/checkout.yaml", "line": 1}]}]}

    def scenario(self, flows):
        (self.root / "scenario").write_text(json.dumps(flows))

    def invoke(self, error=None):
        p = subprocess.run([EXE], input=json.dumps(self.req), cwd=self.root, capture_output=True, text=True)
        data = json.loads(p.stdout)
        self.assertEqual(data["protocol"], PROTOCOL)
        if error is None:
            self.assertEqual(p.returncode, 0, (data, p.stderr))
        else:
            self.assertNotEqual(p.returncode, 0)
            self.assertIn(error, data["error"])
        return data

    def calls(self):
        path = self.root / "calls"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def plan(self):
        task, = self.invoke()["tasks"]
        self.req.update(request="run", task=task)
        return task

    def test_resolve_lints_each_flow_and_declares_its_mocks_and_the_config(self):
        task = self.plan()
        self.assertEqual(task["inputs"], [".mav/config.yaml", "flows/mocks/checkout.har",
                                          "flows/mocks/login.har", "flows/shared/login.yaml"])
        self.assertEqual([c["args"][:2] for c in self.calls()], [["flow", "lint"]])
        (self.root / "lint-fails").write_text("flows/checkout.yaml")
        self.invoke("mav flow lint flows/checkout.yaml exited 1")
        self.cfg["flows"] = ["other/*.yaml"]
        self.invoke("is not a mav flow of this runner")

    def test_a_flow_without_mocks_is_refused_unless_the_network_is_allowed(self):
        self.req["checks"] = [{"id": "c/plain[flow]", "rule": "c/plain", "files": ["flows/plain.yaml"]}]
        self.invoke("has no network.mock step")
        self.cfg["network"] = "any"
        self.assertEqual(self.invoke()["tasks"][0]["inputs"], [".mav/config.yaml"])

    def test_a_replayed_flow_passes_with_its_screenshots(self):
        self.req["checks"].append({"id": "c/plain[flow]", "rule": "c/plain", "files": ["flows/plain.yaml"]})
        self.cfg["network"] = "any"
        self.plan()
        self.scenario({"flows/checkout.yaml": {"requests": REPLAYED, "run": "r1"},
                       "flows/plain.yaml": {"run": "r2"}})
        results = self.invoke()["results"]
        self.assertEqual([r["passed"] for r in results], [True, True], results)
        self.assertEqual(results[0]["artifacts"],
                         [".probata/runs/media/mav/flows_checkout.yaml/r1/steps/01_checkout.png"])
        self.assertTrue((self.root / results[0]["artifacts"][0]).is_file())
        runs = [c for c in self.calls() if c["args"][0] == "run"]
        self.assertEqual([c["args"][1] for c in runs], ["flows/checkout.yaml", "flows/plain.yaml"])
        for call in runs:
            self.assertIn("--record-mocks=none", call["args"])
            self.assertEqual(call["record"], "none")
        self.assertNotIn("--skip-build", runs[0]["args"], "the first flow builds the app")
        self.assertIn("--skip-build", runs[1]["args"], "later flows reuse that build")

    def test_a_build_command_builds_once_and_every_flow_skips_the_build(self):
        (self.root / "build.py").write_text("open('built', 'a').write('x')\n")
        self.cfg["build"] = [sys.executable, "build.py"]
        self.plan()
        self.scenario({"flows/checkout.yaml": {"requests": REPLAYED}})
        self.assertTrue(self.invoke()["results"][0]["passed"])
        self.assertEqual((self.root / "built").read_text(), "x")
        self.assertIn("--skip-build", [c for c in self.calls() if c["args"][0] == "run"][0]["args"])
        (self.root / "build.py").write_text("raise SystemExit(65)\n")
        self.invoke("exited 65: nothing recorded")

    def test_a_failed_step_a_skipped_step_or_an_unmocked_request_is_not_a_pass(self):
        self.plan()
        for name, scenario, why in (
            ("failed", {"code": "wait_timeout", "requests": REPLAYED}, "failed: wait_timeout"),
            ("unmatched", {"code": "network_mock_unmatched", "requests": REPLAYED}, "failed: network_mock_unmatched"),
            ("skipped", {"out": "ok cmd=run skipped=2 skipped_steps=3:tap,5:wait", "requests": REPLAYED}, "skipped 2 steps"),
            ("not strict", {"out": "ok cmd=run mock_unmatched=1", "requests": REPLAYED}, "1 requests without a mock"),
            ("reached", {"requests": REPLAYED + [{"event": "request", "type": "ignored", "method": "POST",
                                                  "url": "https://tracker.example.com/e", "reached_server": True}]},
             "reached a server: POST https://tracker.example.com/e"),
            ("no log", {}, "left no network log"),
        ):
            with self.subTest(name):
                self.scenario({"flows/checkout.yaml": scenario})
                result, = self.invoke()["results"]
                self.assertFalse(result["passed"])
                self.assertIn(why, result["detail"])

    def test_simulator_build_and_redirector_failures_record_nothing(self):
        self.plan()
        for code in ("open_failed", "sim_boot_failed", "network_mock_redirector_unavailable",
                     "target_command_failed", "flow_invalid"):
            with self.subTest(code):
                self.scenario({"flows/checkout.yaml": {"code": code}})
                self.invoke(f"mav could not run flows/checkout.yaml ({code})")
        self.scenario({"flows/checkout.yaml": {"exit": 2}})
        self.invoke("exited 2")

    def test_evidence_is_assessed_by_the_extension(self):
        task = self.plan()
        self.req["uses"] = "mav/flow"
        self.scenario({"flows/checkout.yaml": {"requests": REPLAYED}})
        evidence = self.invoke()["evidence"]
        self.req.update(request="evidence", evidence=evidence, task=task)
        self.assertTrue(self.invoke()["results"][0]["passed"])
        task["payload"]["command"] = ["other"]
        self.req.update(request="run")
        del self.req["evidence"]
        self.invoke("task differs")


if __name__ == "__main__":
    unittest.main()
