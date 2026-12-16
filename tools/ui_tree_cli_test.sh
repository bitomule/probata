#!/usr/bin/env bash
# The ui-tree extension through the CLI: a screen change proven by its tree, reopened by a rebase.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
extensions="$(pwd)/extensions"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
python3 -I - "$extensions" "$probata" <<'PY'
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

PROBATA = sys.argv.pop()
EXTENSIONS = Path(sys.argv.pop())
PROJECT = '''[method.ui]
uses = "ui-tree/diff"

[runner.ui]
path = "extensions/ui-tree/probata-ui-tree"
command = ["python3", "capture.py"]
base = "main"
inputs = ["app.json", "capture.py"]
'''
FEATURE = '''Feature: Shop

  @ui
  Scenario: Pay with a coupon
    When A buyer opens checkout
    Then A coupon button sits beside the pay button
'''
CAPTURE = '''import json, os
from pathlib import Path
out = Path(os.environ["PROBATA_UI_TREE_OUT"])
for screen, tree in json.loads(Path("app.json").read_text()).items():
    (out / f"{screen}.tree").write_text(tree)
'''
EXPECT = "# " + "spec: shop/pay-with-a-coupon [ui]\nscreen: checkout\n+ button \"Use a coupon\"\n= button \"Pay\"\n"
CHECKOUT = 'screen "Checkout"\n  button "Pay" #pay\n'
CHECK = "shop/pay-with-a-coupon[ui]"


class UiTreeCli(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "project"
        (self.root / "specs" / "shop").mkdir(parents=True)
        self.env = {**os.environ, "GIT_AUTHOR_NAME": "Ana", "GIT_AUTHOR_EMAIL": "ana@example.com",
                    "GIT_COMMITTER_NAME": "Ana", "GIT_COMMITTER_EMAIL": "ana@example.com", "PROBATA_NO_SHARE": "1"}
        self.git("init", "-q", "-b", "main")
        # Runfiles are links: give install the plain folder a developer has.
        shutil.copytree(EXTENSIONS / "ui-tree", Path(tmp.name) / "ui-tree", symlinks=False)
        self.cli(0, "install", str(Path(tmp.name) / "ui-tree"))
        (self.root / "specs" / "probata.toml").write_text(PROJECT)
        (self.root / "specs" / "shop" / "shop.feature").write_text(FEATURE)
        (self.root / "capture.py").write_text(CAPTURE)
        self.app({"checkout": CHECKOUT, "home": 'screen "Home"\n'})
        self.commit("base")
        self.git("checkout", "-q", "-b", "coupon")
        self.app({"checkout": CHECKOUT + '  button "Use a coupon" #coupon\n', "home": 'screen "Home"\n'})
        (self.root / "pay.uitree").write_text(EXPECT)
        self.commit("coupon")

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.root, env=self.env, check=True, capture_output=True, text=True).stdout.strip()

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, env=self.env, capture_output=True, text=True, timeout=120)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout

    def app(self, screens):
        (self.root / "app.json").write_text(json.dumps(screens))

    def commit(self, message):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)

    def ran(self, expected=0):
        return {r["check"]: r for r in json.loads(self.cli(expected, "validate", "--json"))["ran"]}

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/decide-from-the-trees-alone-again-on-a-new-base [cli]
    def test_a_screen_change_passes_and_a_rebase_reopens_it(self):
        first = self.ran()[CHECK]
        base = self.git("rev-parse", "main")
        self.assertTrue(first["passed"], first)
        self.assertTrue(first["detail"].startswith(f"base {base[:7]}"), first["detail"])
        self.assertEqual(self.ran(), {}, "a check that holds is not asked again")
        self.git("checkout", "-q", "main")
        self.app({"checkout": CHECKOUT, "home": 'screen "Home"\n  text "Welcome"\n'})
        self.commit("the base changes the app")
        self.git("checkout", "-q", "coupon")
        self.git("rebase", "-q", "-X", "theirs", "main")
        self.app({"checkout": CHECKOUT + '  button "Use a coupon" #coupon\n', "home": 'screen "Home"\n  text "Welcome"\n'})
        self.commit("keep the base's home")
        again = self.ran()[CHECK]
        new_base = self.git("rev-parse", "main")
        self.assertTrue(again["passed"], again)
        self.assertTrue(again["detail"].startswith(f"base {new_base[:7]}"), "the new base was captured")
        self.assertEqual(self.git("symbolic-ref", "--short", "HEAD"), "coupon")

    # spec: extensions/extensions-check-more-than-bazel-tests/prove-a-screen-change-with-its-accessibility-tree/decide-from-the-trees-alone-again-on-a-new-base [cli]
    def test_a_line_that_does_not_hold_fails_the_check(self):
        (self.root / "pay.uitree").write_text(EXPECT.replace('= button "Pay"', '- button "Pay"'))
        self.commit("wrong line")
        failed = self.ran(1)[CHECK]
        self.assertFalse(failed["passed"])
        self.assertIn('checkout: `- button "Pay"` is at base, at the branch', failed["detail"])


unittest.main(argv=["ui_tree_cli_test"])
PY
