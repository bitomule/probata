#!/usr/bin/env bash
# spec: ledger/a-target-keeps-the-last-fingerprints-it-passed-at
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reuse-unchanged-targets
# spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/list-the-targets-nobody-has-passed
# Two clones of one remote, at different paths, with the Bazel extension and a fake Bazel: a target one
# passed does not run in the other, until something it depends on changes.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
extensions="$(pwd)/extensions"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE PROBATA_OFFLINE PROBATA_NO_SHARE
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
REF = "refs/probata/ledger"
FEATURE = "Feature: Shop\n\n  Scenario: Pay\n    When A buyer pays\n    Then The order is paid\n"
# `//b:test` proves no rule, and nothing in the specs names `a/lib.txt`.
BAZEL = '''
import json, sys
from pathlib import Path
here = Path.cwd()
deps = {"//a:test": ["//a:test.txt", "//a:lib"], "//a:lib": ["//a:lib.txt"], "//b:test": ["//b:test.txt"]}
tests = ["//a:test", "//b:test"]
args = sys.argv[1:]
if args[0] == "query" and "--output=label" in args:
    assert args[-1] == "tests(//...)", args
    print("\\n".join(tests))
elif args[0] == "query":
    print('<query version="2">')
    for label, inputs in deps.items():
        print(f'<rule class="sh_test" name="{label}" location="{here}/BUILD:1:1">')
        print(f'<string name="generator_location" value="{here}/BUILD:1:1"/>')
        print("".join(f'<rule-input name="{i}"/>' for i in inputs) + "</rule>")
    print("</query>")
else:
    ran = [a for a in args if a.startswith("//")]
    with open(here.parent / (here.name + ".ran"), "a") as log:
        print(*ran, file=log)
    failed = [t for t in ran if "broken" in Path(t[2:].split(":")[0], "test.txt").read_text()]
    report, = [a.split("=", 1)[1] for a in args if a.startswith("--build_event_json_file=")]
    events = [{"id": {"testSummary": {"label": t}}, "testSummary": {"overallStatus": "FAILED" if t in failed else "PASSED"}} for t in ran]
    code = 3 if failed else 0
    events.append({"id": {"buildFinished": {}}, "finished": {"exitCode": {"code": code} if code else {}}})
    Path(report).write_text("".join(json.dumps(e) + "\\n" for e in events))
    sys.exit(code)
'''


class TargetPasses(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.env = dict(os.environ, HOME=str(self.tmp), GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="Ana", GIT_AUTHOR_EMAIL="ana@example.com",
                        GIT_COMMITTER_NAME="Ana", GIT_COMMITTER_EMAIL="ana@example.com")
        self.ours, self.theirs = self.tmp / "ours", self.tmp / "elsewhere" / "theirs"
        self.theirs.parent.mkdir()
        files = {
            "specs/shop/shop.feature": FEATURE,
            "specs/probata.toml": f'[runner.bazel]\ncommand = ["{sys.executable}", "bazel.py"]\ntargets = ["//a:test"]\n',
            "bazel.py": BAZEL,
            "BUILD": "", "a/lib.txt": "v1", "b/test.txt": "v1",
            "a/test.txt": "# " + "spec: shop/pay\n",
            ".gitignore": ".probata/\n",
        }
        for path, text in files.items():
            (self.ours / path).parent.mkdir(parents=True, exist_ok=True)
            (self.ours / path).write_text(text)
        shutil.copytree(EXTENSIONS / "bazel", self.ours / "extensions/bazel", symlinks=False, ignore=shutil.ignore_patterns("test_*", "__pycache__"))
        self.git(self.tmp, "init", "-q", "--bare", "-b", "main", "remote.git")
        self.git(self.ours, "init", "-q", "-b", "main")
        self.git(self.ours, "add", "-A")
        self.git(self.ours, "commit", "-q", "-m", "shop")
        self.git(self.ours, "remote", "add", "origin", str(self.tmp / "remote.git"))
        self.git(self.ours, "push", "-q", "origin", "main")
        self.git(self.tmp, "clone", "-q", "remote.git", str(self.theirs))

    def git(self, cwd, *args):
        return subprocess.run(["git", *args], cwd=cwd, env=self.env, check=True, capture_output=True, text=True).stdout

    def cli(self, cwd, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=cwd, env=self.env, capture_output=True, text=True, timeout=60)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout

    def unpassed(self, cwd, *args):
        """The listed targets, once it is sure that listing ran no test and wrote nothing."""
        def seen():
            # What the clone keeps to go faster holds no result.
            files = {str(p): p.read_bytes() for p in cwd.rglob("*") if p.is_file() and "/.git/probata/cache/" not in str(p)}
            return files, self.git(cwd, "for-each-ref"), self.ran(cwd)
        before = seen()
        p = subprocess.run([PROBATA, "validate", "--list", "--targets", "//...", *args], cwd=cwd, env=self.env, capture_output=True, text=True, timeout=60)
        self.assertTrue(seen() == before, "listing wrote something or ran a test")
        listed = p.stdout.split()
        self.assertEqual(p.returncode, 1 if listed else 0, p.stderr)
        return listed

    def ran(self, cwd):
        log = cwd.parent / (cwd.name + ".ran")
        return log.read_text().split() if log.exists() else []

    def fetch(self, cwd):
        self.git(cwd, "fetch", "-q", "origin", f"+{REF}:refs/probata/remotes/origin/ledger")

    def test_a_pass_of_one_clone_counts_in_another_until_a_dependency_changes(self):
        self.assertEqual(self.unpassed(self.ours), ["//a:test", "//b:test"])
        self.cli(self.ours, 0, "validate")
        self.assertEqual(self.ran(self.ours), ["//a:test"])
        self.fetch(self.theirs)
        self.assertEqual(self.unpassed(self.theirs), ["//b:test"], "no rule cites it, and nobody passed it")

        (self.theirs / "a/lib.txt").write_text("v2")
        self.assertEqual(self.unpassed(self.theirs), ["//a:test", "//b:test"])
        self.cli(self.theirs, 0, "validate", "--list")
        (self.theirs / "a/lib.txt").write_text("v1")

        with (self.theirs / "specs/shop/shop.feature").open("a") as f:
            f.write("    And A receipt is sent\n")
        self.cli(self.theirs, 0, "validate")
        self.assertEqual(self.ran(self.theirs), [], "the rule changed and its test did not")

    def test_a_target_that_fails_leaves_no_pass(self):
        def line():
            file, = [f for f in self.git(self.ours, "ls-tree", "-r", "--name-only", REF).split() if f.startswith("_targets/bazel/")]
            return self.git(self.ours, "show", f"{REF}:{file}")
        self.cli(self.ours, 0, "validate")
        passed = line()
        self.assertRegex(passed, "^//a:test [0-9a-f]{24}\n$")
        with (self.ours / "a/test.txt").open("a") as f:
            f.write("broken\n")
        self.cli(self.ours, 1, "validate")
        self.assertEqual(self.ran(self.ours), ["//a:test", "//a:test"])
        self.assertEqual(line(), passed)
        self.assertEqual(self.unpassed(self.ours), ["//a:test", "//b:test"])

    def test_runners_of_one_extension_share_what_passed(self):
        feature, settings = self.ours / "specs/shop/shop.feature", self.ours / "specs/probata.toml"
        feature.write_text("@bazel\n" + FEATURE)
        one = settings.read_text()
        settings.write_text(one + one.replace("[runner.bazel]", '[runner.slow]\npath = "extensions/bazel/probata-bazel"'))
        self.cli(self.ours, 0, "validate")
        self.assertEqual(self.unpassed(self.ours, "--runner", "slow"), ["//b:test"])
        self.cli(self.ours, 2, "validate", "--list", "--targets", "//...")

    def test_the_list_as_json_and_what_is_refused(self):
        rows = json.loads(self.cli(self.ours, 1, "validate", "--list", "--targets", "//...", "--runner", "bazel", "--json"))
        self.assertEqual([r["target"] for r in rows], ["//a:test", "//b:test"])
        self.assertTrue(all(len(r["fingerprint"]) == 24 for r in rows))
        for wrong in (["--targets", "//..."], ["--list", "--targets"], ["--list", "--runner", "bazel"],
                      ["--list", "--targets", "//...", "--runner", "none"], ["--list", "--targets", " "]):
            self.cli(self.ours, 2, "validate", *wrong)


unittest.main(argv=["target_passes_test"])
PY
