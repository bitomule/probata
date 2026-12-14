# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/count-execution-not-the-queue [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/cut-a-hung-build [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/run-the-whole-suite-next-to-the-marks [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/run-shared-targets-once-per-pass [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/say-why-a-marked-test-did-not-pass [cli]
"""How the Bazel extension waits for Bazel: a fake Bazel on a fake clock. No Bazel, no sleeping."""

import importlib.util
import json
from importlib.machinery import SourceFileLoader
from pathlib import Path
import signal
import tempfile
import unittest

EXE = Path(__file__).absolute().with_name("probata-bazel")
loader = SourceFileLoader("probata_bazel", str(EXE))
spec = importlib.util.spec_from_loader("probata_bazel", loader)
bazel = importlib.util.module_from_spec(spec)
loader.exec_module(bazel)


class Clock:
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


def summary(label, status="PASSED"):
    return {"id": {"testSummary": {"label": label}}, "testSummary": {"overallStatus": status}}


def finished(code=0):
    return {"id": {"buildFinished": {}}, "finished": {"exitCode": {"code": code} if code else {}}}


class FakeBazel:
    """Writes `events` (time, event) to the report as the clock passes them and exits with `code`
    at `exit_at`; `None` never exits by itself. An interrupt stops it unless `stubborn`."""

    def __init__(self, clock, argv, events, exit_at, code=0, stubborn=False):
        self.clock, self.argv, self.events, self.exit_at, self.code = clock, argv, list(events), exit_at, code
        self.stubborn, self.signals, self.returncode = stubborn, [], None
        self.report = Path(next(a.split("=", 1)[1] for a in argv if a.startswith("--build_event_json_file=")))
        self.pid = -1

    def poll(self):
        while self.events and self.events[0][0] <= self.clock.now:
            _, event = self.events.pop(0)
            with self.report.open("a") as f:
                f.write(json.dumps(event) + "\n")
        if self.returncode is None and self.exit_at is not None and self.clock.now >= self.exit_at:
            self.returncode = self.code
        return self.returncode

    def killpg(self, sig):
        self.signals.append(sig)
        if sig == signal.SIGKILL or not self.stubborn:
            self.returncode = -sig


def task(targets, suite=None):
    payload = {"command": ["bazel"], "test": [], "targets": targets}
    if suite:
        payload["suite"] = suite
    return {"id": "bazel-unit", "satisfies": sorted(targets), "payload": payload}


class SuperviseTests(unittest.TestCase):
    def setUp(self):
        self.clock = Clock()
        self.started = []

    def run_with(self, t, events, exit_at, code=0, stubborn=False, **kw):
        def popen(argv, **_):
            self.started.append(argv)
            self.bazel = FakeBazel(self.clock, argv, events, exit_at, code, stubborn)
            return self.bazel
        return bazel.run(t, popen=popen, clock=self.clock, sleep=self.clock.sleep, **kw)

    def test_a_queue_wait_over_the_limit_still_records_a_pass(self):
        # Queued for 100 s, no event; then 5 s of tests under a 10 s limit.
        events = [(100, {"id": {"started": {}}}), (104, summary("//:a")), (105, finished())]
        results = self.run_with(task({"c/r[unit]": ["//:a"]}), events, exit_at=105, limit=10)
        self.assertEqual([r["passed"] for r in results], [True])
        self.assertEqual(self.bazel.signals, [])

    def test_tests_over_the_limit_are_cut_and_record_nothing(self):
        events = [(100, {"id": {"started": {}}})]
        with self.assertRaisesRegex(ValueError, "ran more than 10s.*queue wait not counted.*nothing recorded"):
            self.run_with(task({"c/r[unit]": ["//:a"]}), events, exit_at=None, limit=10)
        self.assertGreater(self.clock.now, 110)
        self.assertLess(self.clock.now, 111)
        self.assertEqual(self.bazel.signals, [signal.SIGINT])

    def test_a_bazel_that_ignores_the_interrupt_is_killed(self):
        with self.assertRaisesRegex(ValueError, "nothing recorded"):
            self.run_with(task({"c/r[unit]": ["//:a"]}), [(0, {"id": {"started": {}}})], exit_at=None, limit=5, stubborn=True)
        self.assertEqual(self.bazel.signals, [signal.SIGINT, signal.SIGKILL])

    def test_an_end_without_exit_is_cut(self):
        events = [(1, summary("//:a")), (2, finished())]
        with self.assertRaisesRegex(ValueError, "reported its end but did not exit"):
            self.run_with(task({"c/r[unit]": ["//:a"]}), events, exit_at=None)
        self.assertEqual(self.bazel.signals, [signal.SIGINT])

    def test_a_truncated_report_or_no_events_records_nothing(self):
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.run_with(task({"c/r[unit]": ["//:a"]}), [(1, summary("//:a"))], exit_at=2)
        with self.assertRaisesRegex(ValueError, "without usable test results"):
            self.run_with(task({"c/r[unit]": ["//:a"]}), [], exit_at=2)

    def test_an_infrastructure_failure_records_nothing(self):
        with self.assertRaisesRegex(ValueError, "exited 37 .*nothing recorded"):
            self.run_with(task({"c/r[unit]": ["//:a"]}), [(1, finished(37))], exit_at=1, code=37)

    def test_a_filtered_or_skipped_test_is_not_a_pass_and_says_why(self):
        skipped = {"id": {"targetCompleted": {"label": "//:b"}}, "aborted": {"reason": "SKIPPED"}}
        results = self.run_with(task({"c/a[unit]": ["//:a"], "c/b[unit]": ["//:b"], "c/c[unit]": ["//:c"]}),
                                [(1, summary("//:c")), (1, skipped), (2, finished())], exit_at=2)
        by_id = {r["id"]: r for r in results}
        self.assertFalse(by_id["c/a[unit]"]["passed"])
        self.assertIn("filtered out or not run", by_id["c/a[unit]"]["detail"])
        self.assertFalse(by_id["c/b[unit]"]["passed"])
        self.assertIn("SKIPPED", by_id["c/b[unit]"]["detail"])
        self.assertTrue(by_id["c/c[unit]"]["passed"])

    def test_a_cached_pass_is_a_pass(self):
        cached = {"id": {"testResult": {"label": "//:a", "run": 1}}, "testResult": {"cachedLocally": True}}
        results = self.run_with(task({"c/r[unit]": ["//:a"]}), [(1, cached), (1, summary("//:a")), (2, finished())], exit_at=2)
        self.assertTrue(results[0]["passed"])
        self.assertIn("cached", results[0]["detail"])

    def test_a_rule_with_two_targets_needs_both(self):
        t = task({"c/r[unit]": ["//:a", "//:b"]})
        results = self.run_with(t, [(1, summary("//:a")), (1, summary("//:b", "FAILED")), (2, finished(3))], exit_at=2, code=3)
        self.assertFalse(results[0]["passed"])
        self.assertIn("//:b (FAILED)", results[0]["detail"])
        results = self.run_with(t, [(3, summary("//:a")), (3, summary("//:b")), (4, finished())], exit_at=4)
        self.assertTrue(results[0]["passed"])

    def test_the_suite_runs_with_the_marks_and_every_check_needs_it(self):
        t = task({"c/r[unit]": ["//:a"]}, suite=["//..."])
        results = self.run_with(t, [(1, summary("//:a")), (1, summary("//other:x", "FAILED")), (2, finished(3))], exit_at=2, code=3)
        self.assertEqual(self.started[-1][-2:], ["//:a", "//..."])
        self.assertFalse(results[0]["passed"])
        self.assertIn("suite //...: //other:x (FAILED)", results[0]["detail"])
        results = self.run_with(t, [(3, summary("//:a")), (3, summary("//other:x")), (4, finished())], exit_at=4)
        self.assertTrue(results[0]["passed"])

    def test_a_suite_that_ran_no_test_credits_nothing(self):
        t = task({"c/r[unit]": ["//:a"]}, suite=["//empty/..."])
        results = self.run_with(t, [(1, finished())], exit_at=1)
        self.assertFalse(results[0]["passed"])
        self.assertIn("suite ran no test", results[0]["detail"])

    def test_shared_targets_run_once_per_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            pass_dir = str(Path(tmp) / "pass")
            first = self.run_with(task({"c/one[unit]": ["//:a", "//:b"]}), [(1, summary("//:a")), (1, summary("//:b")), (2, finished())], exit_at=2, pass_dir=pass_dir)
            self.assertTrue(first[0]["passed"])
            second = self.run_with(task({"c/two[cli]": ["//:a"]}), [], exit_at=0, pass_dir=pass_dir)
            self.assertTrue(second[0]["passed"])
            self.assertEqual(len(self.started), 1, "the second task reused //:a")
            third = self.run_with(task({"c/three[cli]": ["//:a", "//:c"]}), [(3, summary("//:c")), (4, finished())], exit_at=4, pass_dir=pass_dir)
            self.assertTrue(third[0]["passed"])
            self.assertEqual(self.started[-1][-1:], ["//:c"], "only the target the pass lacked ran")
            self.run_with(task({"c/one[unit]": ["//:a"]}), [(5, summary("//:a")), (6, finished())], exit_at=6, pass_dir=str(Path(tmp) / "next"))
            self.assertEqual(self.started[-1][-1:], ["//:a"], "a new pass runs it again")

    def test_the_suite_leaves_out_what_the_pass_already_ran(self):
        with tempfile.TemporaryDirectory() as tmp:
            pass_dir = str(Path(tmp) / "pass")
            self.run_with(task({"c/one[cli]": ["//:a"]}), [(1, summary("//:a")), (2, finished())], exit_at=2, pass_dir=pass_dir)
            t = task({"c/two[unit]": ["//:a"]}, suite=["//..."])
            results = self.run_with(t, [(3, summary("//other:x")), (4, finished())], exit_at=4, pass_dir=pass_dir)
            self.assertEqual(self.started[-1][-3:], ["--", "//...", "-//:a"])
            self.assertTrue(results[0]["passed"], results)


if __name__ == "__main__":
    unittest.main()
