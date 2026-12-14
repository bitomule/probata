#!/usr/bin/env bash
# A runner's suite through the public CLI and the Bazel extension, on a fake Bazel.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
extension="$(pwd)/extensions/bazel/probata-bazel"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
python3 -I - "$probata" "$extension" <<'PY'
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

EXTENSION = sys.argv.pop()
PROBATA = sys.argv.pop()
SHOP = '''component shop {
  owns "src/shop/"
}

method unit;

runner unit "extensions/bazel/probata-bazel" {
  command: ["tools/bazel"]
  targets: ["//shop:total_test"]
  suite: ["//..."]
}

rule "Total" {
  when: "a basket is checked out"
  then: "the total includes every item"
  verify: [unit]
}
'''
PAY = '''component pay {
  owns "src/pay/"
}
'''
BAZEL = '''#!/usr/bin/env python3
import json, sys
from pathlib import Path

args = sys.argv[1:]
report = Path(next(a.split("=", 1)[1] for a in args if a.startswith("--build_event_json_file=")))
tests = {"//shop:total_test": ("src/shop/total.txt", "3"), "//pay:smoke_test": ("src/pay/rate.txt", "5")}
labels = []
for pattern in (a for a in args[1:] if not a.startswith("--")):
    labels += [t for t in (sorted(tests) if pattern == "//..." else [pattern]) if t not in labels]
code, events = 0, []
with open("bazel-runs.log", "a") as runs:
    for label in labels:
        runs.write(label + "\\n")
        path, want = tests[label]
        ok = Path(path).read_text().strip() == want
        code = code or (0 if ok else 3)
        events.append({"id": {"testSummary": {"label": label}}, "testSummary": {"overallStatus": "PASSED" if ok else "FAILED"}})
events.append({"id": {"buildFinished": {}}, "finished": {"exitCode": {"code": code} if code else {}}})
report.write_text("".join(json.dumps(e) + "\\n" for e in events))
sys.exit(code)
'''
TOTAL = "shop/total"


class SuiteReverify(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        files = {
            "specs/shop.probata": SHOP, "specs/pay.probata": PAY, "tools/bazel": BAZEL,
            "src/shop/total.txt": "3\n", "src/pay/rate.txt": "5\n", ".gitignore": "bazel-runs.log\n",
            "tests/total_test.py": "# spe" + "c: shop/total [unit]\ndef test_total():\n    pass\n",
        }
        for path, text in files.items():
            p = self.root / path
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        (self.root / "tools/bazel").chmod(0o755)
        (self.root / "extensions/bazel").mkdir(parents=True)
        shutil.copy(EXTENSION, self.root / "extensions/bazel/probata-bazel")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)

    def cli(self, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True, timeout=60)
        self.assertIn(p.returncode, (0, 1), (args, p.stdout, p.stderr))
        return p.stdout + p.stderr

    def check(self):
        items = json.loads(self.cli("validate", "--list", "--json"))["items"]
        return [i["state"] for i in items if i["kind"] == "test" and i["subject"] == TOTAL]

    def runs(self):
        return (self.root / "bazel-runs.log").read_text().split()

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reverify-a-suite-when-a-file-it-covers-changes [cli]
    # spec: verification/results-say-what-they-rest-on/other-components-count-through-their-contracts [cli]
    def test_a_change_only_the_suite_reads_reopens_and_fails_the_check(self):
        self.cli("validate")
        self.assertEqual(self.check(), [], "the first verification credits the check")
        self.assertEqual(self.runs(), ["//shop:total_test", "//pay:smoke_test"])
        (self.root / "src/pay/rate.txt").write_text("6\n")
        self.assertEqual(self.check(), ["stale"], "another component's file the suite reads reopens the check")
        self.assertIn("why: changed suite src/pay/rate.txt", self.cli("validate", "--list", "--why"))
        self.cli("validate")
        self.assertEqual(self.runs()[2:], ["//shop:total_test", "//pay:smoke_test"], "a plain validate runs the suite again")
        self.assertEqual(self.check(), ["unmet"])
        self.cli("validate", "--all")
        self.assertEqual(self.check(), ["unmet"], "--all agrees")

    # spec: adapters/projects-can-choose-how-to-run-each-kind-of-check/a-shared-bazel-run-credits-only-checks-whose-targets-passed/reverify-a-suite-when-a-file-it-covers-changes [cli]
    def test_without_a_suite_another_components_file_reopens_nothing(self):
        spec = self.root / "specs/shop.probata"
        spec.write_text(spec.read_text().replace('  suite: ["//..."]\n', ""))
        self.cli("validate")
        self.assertEqual(self.check(), [])
        (self.root / "src/pay/rate.txt").write_text("6\n")
        self.assertEqual(self.check(), [])


unittest.main(argv=["suite_reverify"], verbosity=2)
PY
