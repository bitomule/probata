# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/count-execution-not-the-queue [cli]
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/cut-a-hung-build [cli]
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
    """Writes `events` (time, event) to the report as the clock passes them, or empties it where
    the event is `None`, and exits with `code` at `exit_at`; `None` never exits by itself. An interrupt stops it unless `stubborn`."""

    def __init__(self, clock, argv, events, exit_at, code=0, stubborn=False):
        self.clock, self.argv, self.events, self.exit_at, self.code = clock, argv, list(events), exit_at, code
        self.stubborn, self.signals, self.returncode = stubborn, [], None
        self.report = Path(next(a.split("=", 1)[1] for a in argv if a.startswith("--build_event_json_file=")))
        self.pid = -1

    def poll(self):
        while self.events and self.events[0][0] <= self.clock.now:
            _, event = self.events.pop(0)
            with self.report.open("w" if event is None else "a") as f:
                f.write("" if event is None else json.dumps(event) + "\n")
        if self.returncode is None and self.exit_at is not None and self.clock.now >= self.exit_at:
            self.returncode = self.code
        return self.returncode

    def killpg(self, sig):
        self.signals.append(sig)
        if sig == signal.SIGKILL or not self.stubborn:
            self.returncode = -sig


def task(targets):
    payload = {"command": ["bazel"], "test": [], "targets": targets}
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
        return bazel.run(t, popen=popen, clock=self.clock, sleep=self.clock.sleep, **kw)["results"]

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

    def test_the_first_event_listing_the_end_among_its_children_is_not_the_end(self):
        started = {"id": {"started": {}}, "children": [{"buildFinished": {}}]}
        events = [(100, started), (400, summary("//:a")), (401, finished())]
        results = self.run_with(task({"c/r[unit]": ["//:a"]}), events, exit_at=401)
        self.assertEqual([r["passed"] for r in results], [True])
        self.assertEqual(self.bazel.signals, [])

    def test_a_bazel_slow_to_exit_after_its_end_is_waited_for(self):
        events = [(1, summary("//:a")), (2, finished())]
        results = self.run_with(task({"c/r[unit]": ["//:a"]}), events, exit_at=200)
        self.assertEqual([r["passed"] for r in results], [True])
        self.assertEqual(self.bazel.signals, [])

    def test_a_run_sent_back_to_the_queue_is_waited_for_and_only_its_second_report_counts(self):
        # Stopped at 12 s of a 20 s limit, queued longer than the wait for an exit, then run again.
        first = [(0, {"id": {"started": {}}}), (5, summary("//:a", "FAILED")), (12, finished(8)), (13, None)]
        again = [(500, {"id": {"started": {}}}), (510, summary("//:a")), (515, finished())]
        results = self.run_with(task({"c/r[unit]": ["//:a"]}), first + again, exit_at=515, limit=20)
        self.assertEqual([r["passed"] for r in results], [True])
        self.assertEqual(self.bazel.signals, [])

    def test_a_run_sent_back_has_its_whole_limit_again_and_no_more(self):
        events = [(0, {"id": {"started": {}}}), (12, finished(8)), (13, None), (500, {"id": {"started": {}}})]
        with self.assertRaisesRegex(ValueError, "ran more than 20s.*nothing recorded"):
            self.run_with(task({"c/r[unit]": ["//:a"]}), events, exit_at=None, limit=20)
        self.assertGreater(self.clock.now, 520)
        self.assertLess(self.clock.now, 521)

    def test_an_end_without_exit_is_stopped_and_its_report_counts(self):
        events = [(1, summary("//:a")), (1, summary("//:b", "FAILED")), (2, finished(3))]
        results = self.run_with(task({"c/a[unit]": ["//:a"], "c/b[unit]": ["//:b"]}), events, exit_at=None)
        self.assertEqual({r["id"]: r["passed"] for r in results}, {"c/a[unit]": True, "c/b[unit]": False})
        self.assertEqual(self.bazel.signals, [signal.SIGINT])
        self.assertLess(self.clock.now, 310)

    def test_an_end_without_exit_proves_nothing_its_report_does_not_say(self):
        results = self.run_with(task({"c/a[unit]": ["//:a"], "c/b[unit]": ["//:b"]}), [(1, summary("//:a")), (2, finished())], exit_at=None)
        self.assertEqual({r["id"]: r["passed"] for r in results}, {"c/a[unit]": True, "c/b[unit]": False})
        with self.assertRaisesRegex(ValueError, "exited 8 .*nothing recorded"):
            self.run_with(task({"c/a[unit]": ["//:a"]}), [(1000, summary("//:a")), (1000, finished(8))], exit_at=None)

    def test_a_last_line_cut_in_half_leaves_the_rest_of_the_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            report = Path(tmp) / "events.jsonl"
            report.write_text(json.dumps(summary("//:a")) + "\n" + json.dumps(finished()) + "\n" + '{"id": {"buildMet')
            self.assertEqual(bazel.summaries(report, 0), ({"//:a": ["PASSED"]}, []))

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


if __name__ == "__main__":
    unittest.main()
