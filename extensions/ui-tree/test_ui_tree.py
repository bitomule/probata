"""The ui-tree extension against a fake capture program in a throwaway git repository."""

import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest

EXE = Path(__file__).absolute().with_name("probata-ui-tree")
PROTOCOL = "probata.methods/1"
# The app of the fixture is a JSON file: what each screen shows, and how the capture behaves.
FAKE = """
import json, os, sys, time
from pathlib import Path
app = json.loads(Path("app.json").read_text())
with open(os.environ["FAKE_LOG"], "a") as log:
    print(json.dumps({"side": os.environ["PROBATA_UI_TREE_SIDE"], "commit": os.environ["PROBATA_UI_TREE_COMMIT"],
                      "screens": os.environ["PROBATA_UI_TREE_SCREENS"]}), file=log)
if app.get("sleep"):
    Path(os.environ["FAKE_LOG"] + ".sleeping").write_text("")
    time.sleep(app["sleep"])
out = Path(os.environ["PROBATA_UI_TREE_OUT"])
for screen in os.environ["PROBATA_UI_TREE_SCREENS"].split():
    if screen in app["screens"]:
        (out / f"{screen}.tree").write_text(app["screens"][screen])
        (out / f"{screen}.png").write_bytes(b"png " + screen.encode())
print("capture failed" if app.get("exit") else "", file=sys.stderr)
sys.exit(app.get("exit", 0))
"""
BEFORE = 'screen "Checkout"\n  heading "Checkout"\n  text "Loading" [busy]\n  button "Pay" #pay [disabled] -> receipt\n'
AFTER = 'screen "Checkout"\n  heading "Checkout"\n  button "Pay" #pay -> receipt\n  button "Use a coupon" #coupon\n'
EXPECT = """# spec: shop/pay [ui]
screen: checkout
+ button "Use a coupon" #coupon
- text "Loading"
= heading "Checkout"
+ button "Pay" #pay []
- button "Pay" [disabled]
"""


def git(root, *args):
    return subprocess.run(["git", *args], cwd=root, check=True, capture_output=True, text=True).stdout.strip()


class UiTree(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "project"
        self.root.mkdir()
        self.log = Path(tmp.name) / "calls.jsonl"
        self.env = {**os.environ, "FAKE_LOG": str(self.log), "GIT_AUTHOR_NAME": "Ana", "GIT_AUTHOR_EMAIL": "ana@example.com",
                    "GIT_COMMITTER_NAME": "Ana", "GIT_COMMITTER_EMAIL": "ana@example.com"}
        for k in ("GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"):
            self.env.pop(k, None)
        os.environ.update({k: v for k, v in self.env.items() if k.startswith(("GIT_AUTHOR", "GIT_COMMITTER"))})
        git(self.root, "init", "-q", "-b", "main")
        (self.root / "capture.py").write_text(FAKE)
        self.app({"checkout": BEFORE})
        self.commit("base")
        git(self.root, "checkout", "-q", "-b", "coupon")
        self.app({"checkout": AFTER})
        (self.root / "pay.uitree").write_text(EXPECT)
        self.commit("coupon")
        self.config = {"command": [sys.executable, "capture.py"], "base": "main"}

    def app(self, screens, **behaviour):
        (self.root / "app.json").write_text(json.dumps({"screens": screens, **behaviour}))

    def commit(self, message):
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", message)

    def call(self, req, expected=0):
        p = subprocess.run([sys.executable, str(EXE)], cwd=self.root, input=json.dumps({"protocol": PROTOCOL, **req}),
                           capture_output=True, text=True, env=self.env, timeout=60)
        out = json.loads(p.stdout)
        self.assertEqual(p.returncode, expected, (out, p.stderr))
        return out

    def checks(self, files=("pay.uitree",), rule="shop/pay"):
        return [{"id": f"{rule}[ui]", "rule": rule, "files": list(files), "links": [{"file": f, "line": 1} for f in files]}]

    def resolve(self, files=("pay.uitree",), config=None, expected=0):
        return self.call({"request": "resolve", "method": "ui", "config": config or self.config, "checks": self.checks(files)}, expected)

    def validate(self, files=("pay.uitree",)):
        """resolve, run and evidence, as the host calls them for an installed capability."""
        checks = self.checks(files)
        task, = self.resolve(files)["tasks"]
        base = {"method": "ui", "config": self.config, "checks": checks, "task": task, "uses": "ui-tree/diff"}
        evidence = self.call({"request": "run", **base})["evidence"]
        result, = self.call({"request": "evidence", **base, "evidence": evidence})["results"]
        return result

    def calls(self):
        return [json.loads(line) for line in self.log.read_text().splitlines()] if self.log.exists() else []

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/read-the-tree-and-the-lines-a-rule-expects [cli]
    def test_resolve_reads_the_expected_lines_and_refuses_a_bad_one(self):
        task, = self.resolve()["tasks"]
        self.assertEqual(task["satisfies"], ["shop/pay[ui]"])
        self.assertEqual(task["payload"]["screens"], ["checkout"])
        self.assertEqual(self.calls(), [], "resolve captures nothing")
        bad = {
            "+ button \"Pay\"\n": "name the screen first",
            "screen: Checkout\n+ button\n": "is not a screen id",
            "screen: checkout\n* button\n": "starts with `+ `",
            "screen: checkout\n+ buton \"Pay\"\n": "unknown role `buton`",
            "screen: checkout\n+ button \"Pay\" [pressed]\n": "unknown state `pressed`",
            "screen: checkout\n+ button \"P\\ay\"\n": "unknown escape",
            "screen: checkout\n+ button \"Pay\" -> Receipt\n": "is not a screen id",
            "screen: checkout\n+ button \"Pay\"\n= button \"Pay\"\n": "already expected",
            "screen: checkout\n": "expects nothing",
            "screen: a\n+ text\nscreen: a\n": "listed twice",
            "# only a comment\n": "no screen",
            "screen: checkout\n+ button \"Pay\" at 10,20\n": "expected `<role>",
        }
        for text, message in bad.items():
            (self.root / "bad.uitree").write_text("# spec: shop/pay [ui]\n" + text)
            error = self.resolve(["bad.uitree"], expected=1)["error"]
            self.assertIn(message, error, text)
            self.assertIn("bad.uitree:", error, "the error names the file and line")
        (self.root / "pay.txt").write_text(EXPECT)
        self.assertIn("is not a `.uitree`", self.resolve(["pay.txt"], expected=1)["error"])
        self.assertIn("settings are `command`", self.resolve(config={"command": ["x"], "screens": []}, expected=1)["error"])

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/read-the-tree-and-the-lines-a-rule-expects [cli]
    def test_an_unreadable_tree_is_unmet_with_the_line_at_fault(self):
        for tree, message in [("screen\n    button\n", "line 2: a node is indented more than one level"),
                              ("screen\n button\n", "line 2: indent with spaces"),
                              ("screen\n  slider \"Volume\" #v [on]\n", "line 2: unknown state `on`"),
                              ("screen \"A\" 12px\n", "line 1: expected `<role>"),
                              ("\n", "the tree is empty")]:
            self.app({"checkout": tree})
            self.commit("broken tree")
            result = self.validate()
            self.assertFalse(result["passed"])
            self.assertIn(f"checkout: `checkout.tree` at {git(self.root, 'rev-parse', '--short=7', 'HEAD')} cannot be read: {message}",
                          result["detail"])

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/capture-the-base-and-the-branch-in-one-work-tree [cli]
    def test_capture_at_the_base_and_the_branch_and_come_back(self):
        head, base = git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "main")
        result = self.validate()
        self.assertTrue(result["passed"], result["detail"])
        self.assertEqual([(c["side"], c["commit"], c["screens"]) for c in self.calls()],
                         [("head", head, "checkout"), ("base", base, "checkout")])
        self.assertEqual((git(self.root, "rev-parse", "HEAD"), git(self.root, "symbolic-ref", "--short", "HEAD")), (head, "coupon"))
        self.assertEqual(git(self.root, "status", "--porcelain"), "", "the work tree is as it was")
        self.validate()
        self.assertEqual([c["side"] for c in self.calls()], ["head", "base", "head"], "the base capture is kept per commit")
        self.config["command"] = [sys.executable, "capture.py", "--other"]
        self.validate()
        self.assertEqual([c["side"] for c in self.calls()][-2:], ["head", "base"], "and per command")

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/capture-the-base-and-the-branch-in-one-work-tree [cli]
    def test_uncommitted_changes_are_refused_before_anything_runs(self):
        task, = self.resolve()["tasks"]
        run = {"request": "run", "method": "ui", "config": self.config, "checks": self.checks(), "task": task, "uses": "ui-tree/diff"}
        (self.root / "app.json").write_text("{}")
        self.assertIn("not committed", self.call(run, expected=1)["error"])
        git(self.root, "checkout", "-q", "--", "app.json")
        (self.root / "new.txt").write_text("x")
        self.assertIn("not committed", self.call(run, expected=1)["error"])
        (self.root / "new.txt").unlink()
        self.assertEqual(self.calls(), [], "nothing was captured")
        (self.root / ".probata" / "runs").mkdir(parents=True)
        (self.root / ".probata" / "runs" / "results.json").write_text("{}")
        self.assertIn("evidence", self.call(run), "Probata's own state does not count as a change")

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/capture-the-base-and-the-branch-in-one-work-tree [cli]
    def test_a_failure_at_the_base_still_returns_to_the_branch(self):
        head = git(self.root, "rev-parse", "HEAD")
        git(self.root, "checkout", "-q", "main")
        self.app({"checkout": BEFORE}, exit=3)
        self.commit("base that cannot capture")
        git(self.root, "checkout", "-q", "coupon")
        git(self.root, "rebase", "-q", "-X", "theirs", "main")
        head = git(self.root, "rev-parse", "HEAD")
        result = self.validate()
        self.assertFalse(result["passed"])
        self.assertIn("the capture command exited 3 at", result["detail"])
        self.assertIn("capture failed", result["detail"])
        self.assertEqual((git(self.root, "rev-parse", "HEAD"), git(self.root, "symbolic-ref", "--short", "HEAD")), (head, "coupon"))
        self.assertEqual([c["side"] for c in self.calls()], ["head", "base"])
        self.validate()
        self.assertEqual([c["side"] for c in self.calls()], ["head", "base", "head", "base"], "a failed capture is not kept")

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/capture-the-base-and-the-branch-in-one-work-tree [cli]
    def test_a_stop_during_the_base_capture_returns_to_the_branch(self):
        git(self.root, "checkout", "-q", "main")
        self.app({"checkout": BEFORE}, sleep=30)
        self.commit("slow base")
        git(self.root, "checkout", "-q", "coupon")
        git(self.root, "rebase", "-q", "-X", "theirs", "main")
        head = git(self.root, "rev-parse", "HEAD")
        task, = self.resolve()["tasks"]
        req = {"protocol": PROTOCOL, "request": "run", "method": "ui", "config": self.config, "checks": self.checks(),
               "task": task, "uses": "ui-tree/diff"}
        p = subprocess.Popen([sys.executable, str(EXE)], cwd=self.root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE, text=True, env=self.env)
        p.stdin.write(json.dumps(req))
        p.stdin.close()
        sleeping = Path(str(self.log) + ".sleeping")
        deadline = time.monotonic() + 30
        while not sleeping.exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertTrue(sleeping.exists(), "the base capture started")
        self.assertNotEqual(git(self.root, "rev-parse", "HEAD"), head, "the base is checked out while it captures")
        p.send_signal(signal.SIGTERM)
        out = json.loads(p.stdout.read())
        p.wait(timeout=30)
        p.stderr.close()
        p.stdout.close()
        self.assertIn("stopped by signal", out["error"])
        self.assertEqual((git(self.root, "rev-parse", "HEAD"), git(self.root, "symbolic-ref", "--short", "HEAD")), (head, "coupon"))

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/capture-the-base-and-the-branch-in-one-work-tree [cli]
    def test_at_most_twenty_base_commits_are_kept(self):
        media = self.root / ".probata" / "runs" / "media" / "ui-tree" / "base"
        for n in range(25):
            old = media / f"{n:040x}-000000000000"
            old.mkdir(parents=True)
            os.utime(old, (n, n))
        self.validate()
        kept = sorted(p.name.split("-")[0] for p in media.iterdir())
        self.assertEqual(len(kept), 20)
        self.assertIn(git(self.root, "rev-parse", "main"), kept, "the newest base is kept")
        self.assertNotIn(f"{5:040x}", kept, "the oldest go first")
        self.assertIn(f"{6:040x}", kept)

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/decide-from-the-trees-alone-again-on-a-new-base [cli]
    def test_met_only_when_every_line_holds_with_both_trees_as_artifacts(self):
        result = self.validate()
        self.assertTrue(result["passed"], result["detail"])
        base, head = git(self.root, "rev-parse", "--short=7", "main"), git(self.root, "rev-parse", "--short=7", "HEAD")
        self.assertTrue(result["detail"].startswith(f"base {base}, branch {head}: every expected line holds on checkout"))
        self.assertEqual([Path(a).name for a in result["artifacts"]], ["checkout.png", "checkout.tree"] * 2)
        for a in result["artifacts"]:
            self.assertTrue((self.root / a).is_file() and a.startswith(".probata/runs/media/ui-tree/"))
        self.assertEqual(self.validate(), result, "the same trees give the same verdict")
        (self.root / "pay.uitree").write_text(EXPECT + '= button "Use a coupon"\n- heading "Checkout" []\n+ text "Loading" [busy]\n+ button "Pay" #pay -> receipt\n')
        self.commit("wrong expectations")
        result = self.validate()
        self.assertFalse(result["passed"])
        self.assertIn('checkout: `= button "Use a coupon"` is not at base, at the branch', result["detail"])
        self.assertIn('checkout: `- heading "Checkout" []` is at base, at the branch', result["detail"])
        self.assertIn('checkout: `+ text "Loading" [busy]` is at base, not at the branch', result["detail"])
        self.assertIn('checkout: `+ button "Pay" #pay -> receipt` is at base, at the branch', result["detail"])

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/decide-from-the-trees-alone-again-on-a-new-base [cli]
    def test_a_missing_screen_or_failed_command_is_unmet_with_the_reason(self):
        self.app({})
        self.commit("no screen")
        self.assertIn("checkout: no `checkout.tree` at", self.validate()["detail"])
        self.app({"checkout": AFTER}, exit=2)
        self.commit("capture fails")
        result = self.validate()
        self.assertFalse(result["passed"])
        self.assertIn("checkout: the capture command exited 2 at", result["detail"])
        self.app({"checkout": AFTER, "receipt": 'screen "Receipt"\n  text "Paid"\n'})
        (self.root / "receipt.uitree").write_text("# spec: shop/pay [ui]\nscreen: receipt\n+ text \"Paid\"\n")
        self.commit("a new screen")
        self.assertTrue(self.validate(["pay.uitree", "receipt.uitree"])["passed"], "a screen the base lacks is new")
        (self.root / "receipt.uitree").write_text("# spec: shop/pay [ui]\nscreen: receipt\n= text \"Paid\"\n")
        self.commit("a new screen that should be old")
        self.assertIn("receipt: no `receipt.tree` at", self.validate(["pay.uitree", "receipt.uitree"])["detail"])

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/decide-from-the-trees-alone-again-on-a-new-base [cli]
    def test_a_new_base_is_captured_again_and_named(self):
        self.assertTrue(self.validate()["passed"])
        git(self.root, "checkout", "-q", "main")
        self.app({"checkout": BEFORE.replace('  text "Loading" [busy]\n', '')})
        self.commit("the base drops the spinner")
        git(self.root, "checkout", "-q", "coupon")
        git(self.root, "rebase", "-q", "-X", "theirs", "main")
        result = self.validate()
        new_base = git(self.root, "rev-parse", "main")
        self.assertEqual(self.calls()[-1], {"side": "base", "commit": new_base, "screens": "checkout"})
        self.assertFalse(result["passed"], "the spinner no longer disappears on this branch")
        self.assertTrue(result["detail"].startswith(f"base {new_base[:7]}"))
        self.assertIn('`- text "Loading"` is not at base, not at the branch', result["detail"])

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/decide-from-the-trees-alone-again-on-a-new-base [cli]
    def test_evidence_that_changed_after_the_capture_is_refused(self):
        checks = self.checks()
        task, = self.resolve()["tasks"]
        base = {"method": "ui", "config": self.config, "checks": checks, "task": task, "uses": "ui-tree/diff"}
        evidence = self.call({"request": "run", **base})["evidence"]
        tree = self.root / evidence["sides"]["head"]["screens"]["checkout"]["tree"]
        tree.write_text(BEFORE)
        self.assertIn("changed after the capture", self.call({"request": "evidence", **base, "evidence": evidence}, expected=1)["error"])
        evidence["sides"]["head"]["screens"]["checkout"]["tree"] = "../outside.tree"
        self.assertIn("invalid ui-tree evidence", self.call({"request": "evidence", **base, "evidence": evidence}, expected=1)["error"])


if __name__ == "__main__":
    unittest.main()
