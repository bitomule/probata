# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/require-a-complete-mapping [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reject-uncertain-builds [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/batch-overlapping-targets [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/run-shared-targets-once [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets [cli]
"""Public protocol and Bazel Build Event Protocol fixtures. No Bazel needed."""

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

EXE = Path(__file__).absolute().with_name("probata-bazel")
PROTOCOL = "probata.methods/1"
QUERY = """<query version="2">
  <rule class="sh_test" name="//:ui">
    <list name="srcs"><label value="//:app.swift"/></list>
  </rule>
  <rule class="py_test" name="//tests:one">
    <list name="srcs"><label value="//tests:x"/></list>
  </rule>
  <rule class="sh_test" name="//tests:two">
    <list name="srcs"><label value="//:nested"/></list>
  </rule>
  <rule class="sh_test" name="//:wrapper">
    <list name="data"><label value="//:fixture"/><label value="//:app.swift"/></list>
  </rule>
  <rule class="rust_test" name="//:unrelated">
    <list name="data"><label value="//:fixture"/></list>
  </rule>
  <rule class="filegroup" name="//:fixture">
    <list name="srcs"><label value="//:inner"/></list>
  </rule>
  <rule class="filegroup" name="//:inner">
    <list name="srcs"><label value="//:nested"/><label value="//tests:y"/></list>
  </rule>
  <rule class="filegroup" name="//:nested">
    <list name="srcs"><label value="//:leaf"/></list>
  </rule>
  <rule class="filegroup" name="//:leaf">
    <list name="srcs"><label value="//tests:x"/></list>
  </rule>
</query>"""
FAKE = """
import json
from pathlib import Path
import sys
args = sys.argv[1:]
if args[0] == "query" and args[-1].startswith("deps("):
    import re
    with open("deps-queries", "a") as log:
        print(json.dumps(args), file=log)
    chosen = re.fullmatch("deps[(]set[(](.*)[)][)]", args[-1])
    wanted = chosen[1].split() if chosen else []
    graph = json.loads(Path("deps.json").read_text()) if Path("deps.json").exists() else {}
    rules = dict.fromkeys(wanted, []) | graph
    out = ['<query version="2">']
    for label, inputs in rules.items():
        out.append(f'<rule class="sh_test" name="{label}" location="BUILD:1:1">')
        out.append(f'<string name="generator_location" value="{Path.cwd()}/BUILD:1:1"/>')
        out += [f'<rule-input name="{i}"/>' for i in inputs]
        out.append("</rule>")
    out.append("</query>")
    print("".join(out))
    sys.exit(0)
if args[0] == "query" and "--output=label" in args:
    print("\\n".join(json.loads(Path("tests.json").read_text())))
    sys.exit(0)
if args[0] == "query":
    with open("queries", "a") as log:
        print(json.dumps(args), file=log)
    assert "--output=xml" in args and "_test" in args[-1] and "filegroup" in args[-1]
    print(Path("query.xml").read_text())
    sys.exit(int(Path("query-code").read_text()) if Path("query-code").exists() else 0)
assert args[0] == "test"
with open("calls", "a") as log:
    print(json.dumps(args), file=log)
print("noise on stdout")
report, = [a.split("=", 1)[1] for a in args if a.startswith("--build_event_json_file=")]
if Path("edit").exists():
    Path(Path("edit").read_text()).write_text("edited while the tests ran")
if Path("events").exists():
    Path(report).write_bytes(Path("events").read_bytes())
sys.exit(int(Path("code").read_text()))
"""


class BazelTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "fake bazel.py").write_text(FAKE)
        (self.root / "tests").mkdir()
        for file in ("tests/x", "tests/y", "app.swift"):
            (self.root / file).touch()
        self.calls = self.root / "calls"
        self.cfg = {"targets": [["tests/", "//:unit"], ["app.swift", "//app:ui"]],
                    "command": [sys.executable, "fake bazel.py"], "test": ["--config=testing"]}
        self.req = {"protocol": PROTOCOL, "request": "resolve", "method": "test", "config": self.cfg,
                    "checks": [{"id": "c/ui[test]", "rule": "c/ui", "files": ["app.swift"]},
                               {"id": "c/all[test]", "rule": "c/all", "files": ["tests/x", "app.swift"]},
                               {"id": "c/api[test]", "rule": "c/api", "files": ["tests/x", "tests/y"]}]}

    def invoke(self, error=None):
        p = subprocess.run([EXE], input=json.dumps(self.req), cwd=self.root, capture_output=True, text=True)
        data = json.loads(p.stdout)
        self.assertEqual(data["protocol"], PROTOCOL)
        if error is None:
            self.assertEqual(p.returncode, 0, (data, p.stderr))
            self.assertNotIn("error", data)
        else:
            self.assertNotEqual(p.returncode, 0)
            self.assertIn(error, data["error"])
        return data

    def plan(self):
        task, = self.invoke()["tasks"]
        self.assertFalse(self.calls.exists())
        self.req.update(request="run", task=task)
        return task

    def report(self, statuses, code=0, finish=True):
        events = [{"id": {"testSummary": {"label": label}}, "testSummary": {"overallStatus": status}}
                  for label, status in statuses]
        if finish:
            events.append({"id": {"buildFinished": {}}, "finished": {"exitCode": {"code": code} if code else {}}})
        (self.root / "events").write_text("".join(json.dumps(e) + "\n" for e in events))
        (self.root / "code").write_text(str(code))

    def test_one_invocation_for_overlapping_checks(self):
        task = self.plan()
        self.assertEqual(task["satisfies"], ["c/all[test]", "c/api[test]", "c/ui[test]"])
        self.report([("//:unit", "PASSED"), ("//app:ui", "PASSED")])
        self.assertEqual([x["passed"] for x in self.invoke()["results"]], [True] * 3)
        call = json.loads(self.calls.read_text())  # would reject two invocations
        self.assertEqual(call[:2], ["test", "--config=testing"])
        self.assertEqual(call[3:], ["//:unit", "//app:ui"])

    def test_partial_acceptance_needs_every_target_of_a_check(self):
        self.plan()
        self.report([("//:unit", "PASSED"), ("//app:ui", "FAILED")], code=3)
        passed = {x["id"] for x in self.invoke()["results"] if x["passed"]}
        self.assertEqual(passed, {"c/api[test]"})

    def test_missing_summary_never_passes_even_on_success(self):
        self.plan()
        self.report([("//:unit", "PASSED"), ("//:elsewhere", "PASSED")])
        results = self.invoke()["results"]
        self.assertIn("missing testSummary", results[0]["detail"])
        self.assertEqual([x["passed"] for x in results], [False, True, False])

    def test_shared_targets_are_all_required_for_each_check(self):
        self.cfg["targets"] = ["//:unit", "//app:ui", "//:unit"]
        self.plan()
        self.report([("//:unit", "PASSED"), ("//app:ui", "FLAKY"), ("//app:ui", "PASSED")])
        self.assertFalse(any(x["passed"] for x in self.invoke()["results"]))

    def test_uncertain_reports_cannot_record_a_pass(self):
        self.plan()
        (self.root / "code").write_text("0")
        self.invoke("without usable test results")
        (self.root / "events").write_text("not JSON")
        self.invoke("Expecting value")
        self.report([("//:unit", "PASSED")], finish=False)
        self.invoke("incomplete")
        self.report([("//:unit", "PASSED")], code=3)
        self.invoke("without a failing requested target")
        self.report([("//:unit", "PASSED")], code=1)
        self.invoke("without usable test results")

    def test_finished_event_must_match_process_exit_even_with_a_failed_target(self):
        self.plan()
        for reported, actual in ((0, 3), (3, 0)):
            with self.subTest(reported=reported, actual=actual):
                self.report([("//:unit", "PASSED"), ("//app:ui", "FAILED")], code=reported)
                (self.root / "code").write_text(str(actual))
                self.invoke("inconsistent Bazel report")

    def test_wrong_protocol_and_stale_task_are_refused(self):
        task = self.plan()
        self.req["protocol"] = "probata.other/1"
        self.invoke("expected probata.methods/1")
        self.req["protocol"] = PROTOCOL
        task["payload"]["command"] = ["wrong"]
        self.invoke("task differs")
        self.assertFalse(self.calls.exists())

    def test_no_checks_no_tasks(self):
        self.req["checks"] = []
        self.assertEqual(self.invoke()["tasks"], [])

    def discover(self):
        del self.cfg["targets"]
        self.cfg["data"] = ["//:wrapper"]
        self.xml = self.root / "query.xml"
        self.xml.write_text(QUERY)
        self.queries = self.root / "queries"

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/discover-test-sources [cli]
    def test_auto_routes_sources_and_explicit_data_across_packages(self):
        self.discover()
        task = self.plan()
        self.assertEqual(len(self.queries.read_text().splitlines()), 1)
        self.assertEqual(task["payload"]["targets"], {
            "c/ui[test]": ["//:ui"],
            "c/all[test]": ["//:ui", "//tests:one", "//tests:two"],
            "c/api[test]": ["//:wrapper", "//tests:one", "//tests:two"],
        })
        self.report([(t, "PASSED") for t in ("//:ui", "//tests:one", "//tests:two", "//:wrapper")])
        self.assertEqual([x["passed"] for x in self.invoke()["results"]], [True] * 3)
        self.assertEqual(len(self.queries.read_text().splitlines()), 2)
        self.assertEqual(json.loads(self.calls.read_text())[3:],
                         ["//:ui", "//:wrapper", "//tests:one", "//tests:two"])

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reject-incomplete-discovery [cli]
    def test_data_is_never_an_implicit_test_and_query_errors_do_not_build(self):
        self.discover()
        del self.cfg["data"]
        self.invoke("no Bazel test source for tests/y")
        self.cfg["data"] = ["//:absent"]
        self.invoke("unknown data test targets")
        self.xml.write_text("<broken")
        self.invoke("invalid Bazel query XML")
        self.xml.write_text(QUERY)
        (self.root / "query-code").write_text("1")
        self.invoke("Bazel query exited 1")
        self.assertFalse(self.calls.exists())

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reject-incomplete-discovery [cli]
    def test_changed_discovery_is_refused_before_test_execution(self):
        self.discover()
        self.plan()
        self.xml.write_text(QUERY.replace("//:ui", "//:replacement"))
        self.invoke("task differs")
        self.assertFalse(self.calls.exists())

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reject-incomplete-discovery [cli]
    def test_explicit_mappings_do_not_query(self):
        self.plan()
        self.report([("//:unit", "PASSED"), ("//app:ui", "PASSED")])
        self.assertEqual([r["passed"] for r in self.invoke()["results"]], [True] * 3)
        self.assertFalse((self.root / "queries").exists())
        self.assertEqual(len((self.root / "deps-queries").read_text().splitlines()), 1)
        self.cfg["data"] = ["//:wrapper"]
        self.invoke("omit targets")

    def test_configuration_must_match_each_file(self):
        self.cfg["targets"] = [["tests/", "//:unit"]]
        self.invoke("no Bazel target configured for app.swift")
        for bad in [[], ["//..."], ["//:all"], ["--nobuild"], ["//demo:unit", []]]:
            self.cfg["targets"] = bad
            self.invoke("target" if bad == [] or [] in bad else "concrete Bazel")
        self.assertFalse(self.calls.exists())


class TargetFingerprintTests(unittest.TestCase):
    """Per-target records: a rebase repeats only the targets whose fingerprint changed."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "fake bazel.py").write_text(FAKE)
        for package in ("a", "b"):
            (self.root / package).mkdir()
            (self.root / package / "lib.rs").write_text("v1")
            (self.root / package / "test.rs").write_text("v1")
        (self.root / "MODULE.bazel.lock").write_text("lock")
        (self.root / "deps.json").write_text(json.dumps({
            "//a:lib": ["//a:lib.rs"],
            "//a:test": ["//a:test.rs", "//a:lib"],
            "//b:lib": ["//b:lib.rs"],
            "//b:test": ["//b:test.rs", "//b:lib"],
            "//c:test": ["//a:lib"],
        }))
        for package in ("a", "b", "c"):
            (self.root / package).mkdir(exist_ok=True)
        (self.root / "c" / "test.rs").write_text("v1")
        self.calls = self.root / "calls"
        self.cfg = {"targets": ["//a:test", "//b:test", "//c:test"],
                    "command": [sys.executable, "fake bazel.py"]}
        self.checks = [{"id": "x/rule[test]", "rule": "x/rule", "files": ["a/test.rs"]}]
        self.exit = 0

    def execute(self, checks=None, **more):
        req = {"protocol": PROTOCOL, "request": "resolve", "method": "test", "config": self.cfg,
               "checks": checks or self.checks}
        def call(request):
            done = subprocess.run([EXE], input=json.dumps(request), cwd=self.root, capture_output=True, text=True)
            data = json.loads(done.stdout)
            self.assertNotIn("error", data, done.stderr)
            return data
        task, = call(req)["tasks"]
        before = len(self.calls.read_text().splitlines()) if self.calls.exists() else 0
        statuses = getattr(self, "statuses", None)
        requested = sorted({t for labels in task["payload"]["targets"].values() for t in labels})
        self.report(statuses or {t: "PASSED" for t in requested})
        answer = call({**req, **more, "request": "run", "task": task})
        results, self.targets = answer["results"], answer["targets"]
        calls = self.calls.read_text().splitlines()[before:] if self.calls.exists() else []
        return results, [json.loads(c) for c in calls]

    def report(self, statuses):
        events = [{"id": {"testSummary": {"label": label}}, "testSummary": {"overallStatus": status}}
                  for label, status in statuses.items()]
        code = 3 if any(s != "PASSED" for s in statuses.values()) else 0
        events.append({"id": {"buildFinished": {}}, "finished": {"exitCode": {"code": code} if code else {}}})
        (self.root / "events").write_text("".join(json.dumps(e) + "\n" for e in events))
        (self.root / "code").write_text(str(code))

    def ran(self, calls):
        return sorted({a for call in calls for a in call if a.startswith("//")})

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets [cli]
    def test_rebase_repeats_only_changed_packages_and_their_dependents(self):
        results, calls = self.execute()
        self.assertEqual(self.ran(calls), ["//a:test", "//b:test", "//c:test"])
        self.assertTrue(results[0]["passed"])
        results, calls = self.execute()
        self.assertEqual(calls, [])
        self.assertTrue(results[0]["passed"])
        (self.root / "a" / "lib.rs").write_text("v2")
        results, calls = self.execute()
        self.assertEqual(self.ran(calls), ["//a:test", "//c:test"])
        self.assertTrue(results[0]["passed"])
        (self.root / "b" / "test.rs").write_text("v2")
        results, calls = self.execute()
        self.assertEqual(self.ran(calls), ["//b:test"])
        self.assertTrue(all(r["passed"] for r in results))

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets [cli]
    def test_global_inputs_and_flags_reopen_every_target(self):
        self.execute()
        (self.root / "MODULE.bazel.lock").write_text("new lock")
        _, calls = self.execute()
        self.assertEqual(self.ran(calls), ["//a:test", "//b:test", "//c:test"])
        self.cfg["test"] = ["--config=testing"]
        _, calls = self.execute()
        self.assertEqual(self.ran(calls), ["//a:test", "//b:test", "//c:test"])

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets [cli]
    def test_a_failed_target_is_never_reused(self):
        self.statuses = {"//a:test": "FAILED", "//b:test": "PASSED", "//c:test": "PASSED"}
        results, _ = self.execute()
        self.assertFalse(results[0]["passed"])
        self.statuses = None
        results, calls = self.execute()
        self.assertEqual(self.ran(calls), ["//a:test"])
        self.assertTrue(results[0]["passed"])

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/run-shared-targets-once [cli]
    def test_a_target_shared_by_several_requests_runs_once(self):
        self.execute()
        other = [{"id": "y/other[test]", "rule": "y/other", "files": ["a/test.rs", "b/test.rs"]}]
        results, calls = self.execute(other)
        self.assertEqual(calls, [])
        self.assertTrue(results[0]["passed"])

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets [cli]
    def test_a_pass_another_clone_shared_does_not_run_here(self):
        self.execute()
        shared = {t["id"]: ["0" * 24, t["fingerprint"]] for t in self.targets}
        self.assertEqual({t["passed"] for t in self.targets}, {True})
        elsewhere = self.root / "elsewhere"
        shutil.copytree(self.root, elsewhere, ignore=shutil.ignore_patterns(".probata", "calls"))
        self.root, self.calls = elsewhere, elsewhere / "calls"
        results, calls = self.execute(passed=shared)
        self.assertEqual(calls, [])
        self.assertTrue(results[0]["passed"])
        (self.root / "a" / "lib.rs").write_text("v2")
        _, calls = self.execute(passed=shared)
        self.assertEqual(self.ran(calls), ["//a:test", "//c:test"])

    def test_the_answer_says_which_targets_passed_and_failed(self):
        self.statuses = {"//a:test": "FAILED", "//b:test": "PASSED", "//c:test": "FLAKY"}
        self.execute()
        self.assertEqual({t["id"]: t["passed"] for t in self.targets}, {"//a:test": False, "//b:test": True, "//c:test": False})

    def test_a_target_whose_files_changed_while_it_ran_has_no_pass(self):
        (self.root / "edit").write_text("a/lib.rs")
        self.execute()
        self.assertEqual([t["id"] for t in self.targets], ["//b:test"])
        (self.root / "edit").write_text("BUILD")
        (self.root / "b" / "lib.rs").write_text("v2")
        self.execute()
        self.assertEqual([t["id"] for t in self.targets], [])

    def test_the_tests_a_query_chooses_come_with_their_fingerprint(self):
        self.execute()
        ran = {t["id"]: t["fingerprint"] for t in self.targets}
        (self.root / "tests.json").write_text('["//b:test", "//a:test"]')
        def listed(select):
            req = {"protocol": PROTOCOL, "request": "targets", "method": "test", "config": self.cfg, "checks": [], "select": select}
            return json.loads(subprocess.run([EXE], input=json.dumps(req), cwd=self.root, capture_output=True, text=True).stdout)
        calls = self.calls.read_text()
        self.assertEqual(listed("//...")["targets"], [{"id": t, "fingerprint": ran[t]} for t in ("//a:test", "//b:test")])
        self.assertIn("Bazel query expression", listed(" ")["error"])
        (self.root / "tests.json").write_text("[]")
        self.assertEqual(listed("//none/...")["targets"], [])
        self.assertEqual(self.calls.read_text(), calls, "listing runs no test")

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets [cli]
    def test_a_refused_report_records_nothing(self):
        req = {"protocol": PROTOCOL, "request": "resolve", "method": "test", "config": self.cfg, "checks": self.checks}
        resolved = subprocess.run([EXE], input=json.dumps(req), cwd=self.root, capture_output=True, text=True)
        self.report({t: "PASSED" for t in self.cfg["targets"]})
        events = (self.root / "events").read_text().replace('"exitCode": {}', '"exitCode": {"code": 3}')
        (self.root / "events").write_text(events)
        (self.root / "code").write_text("3")
        req.update(request="run", task=json.loads(resolved.stdout)["tasks"][0])
        done = subprocess.run([EXE], input=json.dumps(req), cwd=self.root, capture_output=True, text=True)
        self.assertIn("without a failing requested target", json.loads(done.stdout)["error"])
        self.assertFalse((self.root / ".probata/runs/bazel-targets.json").exists())


if __name__ == "__main__":
    unittest.main()
