#!/usr/bin/env bash
# Boundaries, the component that owns the rest and regenerated files, through the public CLI only.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
python3 -I - "$probata" <<'PY'
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

PROBATA = sys.argv.pop()
HOST = '''component host {
  owns "src/host/"
  regenerates "src/host/gen/"
}

method unit;

runner unit "runner" {
  inputs: ["project.cfg"]
}

boundary method-execution {
  title: "Method execution"
  consumers: [runners, "any compatible runner"]
  operations: [resolve]
  data: [ledger]
  contract: "docs/protocol.md"
  compatibility: "Fields are only added"
}

rule "Resolve" {
  when: "the host asks a runner to resolve checks"
  then: "each check is assigned once"
  verify: [unit]
  crosses: ["method-execution/resolve"]
}
'''
RUNNERS = '''component runners {
  owns rest
  depends on host
}

rule "Keep the ledger" {
  when: "a runner reports"
  then: "the ledger keeps the result"
  verify: [unit]
  crosses: ["host/method-execution/ledger"]
}
'''
RUNNER = '''#!/usr/bin/env python3
import json
import sys

req = json.load(sys.stdin)
reply = {"protocol": "probata.methods/1"}
ids = sorted(c["id"] for c in req["checks"])
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "batch", "satisfies": ids, "inputs": ["project.cfg"], "payload": {}}]
else:
    reply["results"] = [{"id": key, "passed": True, "detail": "fixture"} for key in ids]
print(json.dumps(reply))
'''


class Boundaries(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        files = {
            "specs/host.probata": HOST,
            "specs/runners.probata": RUNNERS,
            "runner": RUNNER,
            "project.cfg": "fixture",
            "docs/protocol.md": "# Protocol\n",
            "src/host/plan.rs": "fn plan() {}\n",
            "src/host/gen/api.rs": "fn api() {}\n",
            "tools/report.py": "print('report')\n",
            "tests/resolve_test.py": "# " + "spec: host/resolve [unit]\n",
            "tests/ledger_test.py": "# " + "spec: runners/keep-the-ledger [unit]\n",
        }
        for path, text in files.items():
            p = self.root / path
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        (self.root / "runner").chmod(0o755)
        self.git("init", "-q")
        self.git("add", ".")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True, timeout=15)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout + p.stderr

    def edit(self, spec, old, new):
        path = self.root / "specs" / spec
        text = path.read_text()
        self.assertIn(old, text)
        path.write_text(text.replace(old, new))

    # spec: boundaries/components-say-what-crosses-their-boundaries/declare-a-boundary [cli]
    def test_a_boundary_is_declared_and_checked(self):
        self.cli(0, "check")
        self.cli(0, "fmt", "--check")
        self.edit("host.probata", '  compatibility: "Fields are only added"\n', "")
        self.assertIn("error[P140]", self.cli(1, "check"))
        self.edit("host.probata", '[runners, "any compatible runner"]', "[nobody]")
        self.assertIn("error[P141]", self.cli(1, "check"))

    # spec: boundaries/components-say-what-crosses-their-boundaries/rules-say-which-crossings-they-promise [cli]
    def test_rules_cross_what_a_boundary_declares(self):
        self.edit("runners.probata", "method-execution/ledger", "method-execution/archive")
        self.assertIn("error[P142]", self.cli(1, "check"))
        self.edit("runners.probata", "method-execution/archive", "method-execution/ledger")
        self.edit("runners.probata", "  depends on host\n", "")
        self.assertIn("error[P091]", self.cli(1, "check"))

    # spec: boundaries/components-say-what-crosses-their-boundaries/a-crossing-without-a-rule-is-a-warning [cli]
    def test_a_crossing_without_a_rule_is_a_warning(self):
        self.edit("runners.probata", '  crosses: ["host/method-execution/ledger"]\n', "")
        self.edit("runners.probata", "  depends on host\n", "")
        out = self.cli(0, "check")
        self.assertIn("warning[W111]", out)
        self.assertIn("data `ledger`", out)

    # spec: boundaries/components-say-what-crosses-their-boundaries/views-and-the-graph-show-boundaries [cli]
    def test_views_and_the_graph_show_boundaries(self):
        want = {
            "id": "method-execution", "title": "Method execution", "provider": "host",
            "consumers": [{"component": "runners"}, {"outside": "any compatible runner"}],
            "operations": [{"name": "resolve", "crossed_by": ["host/resolve"]}],
            "events": [],
            "data": [{"name": "ledger", "crossed_by": ["runners/keep-the-ledger"]}],
            "writers": ["host"], "contract": "docs/protocol.md", "compatibility": "Fields are only added",
            "source": {"file": "./specs/host.probata", "line": 12},
        }
        components = json.loads(self.cli(0, "view"))["components"]
        host = next(c for c in components if c["id"] == "host")
        runners = next(c for c in components if c["id"] == "runners")
        self.assertEqual(host["boundaries"], [want])
        self.assertEqual((host["regenerates"], runners["owns_rest"]), (["src/host/gen/"], True))
        graph = json.loads(self.cli(0, "graph"))
        self.assertEqual(next(c for c in graph["components"] if c["id"] == "host")["boundaries"], [want])

    # spec: boundaries/components-own-what-is-left-and-say-what-they-regenerate/own-the-rest [cli]
    def test_the_rest_belongs_to_one_component(self):
        report = json.loads(self.cli(0, "coverage", "--json"))
        owners = {f["file"]: f["component"] for f in report["files"]}
        self.assertEqual(owners["tools/report.py"], "runners")
        self.assertEqual(owners["src/host/plan.rs"], "host")
        self.assertNotIn("specs/host.probata", {f for f, c in owners.items() if c})
        self.cli(1, "validate")
        self.cli(0, "judge", "host/resolve", "met", "--kind", "adequate", "--reasoning", "r", "--nearest-wrong", "w")
        self.cli(0, "judge", "runners/keep-the-ledger", "met", "--kind", "adequate", "--reasoning", "r", "--nearest-wrong", "w")
        self.cli(0, "validate", "--list")
        (self.root / "tools/report.py").write_text("print('changed')\n")
        stale = {i["subject"] for i in json.loads(self.cli(1, "validate", "--list", "--json"))["items"]}
        self.assertEqual(stale, {"runners/keep-the-ledger"})
        (self.root / "specs/other.probata").write_text("component other {\n  owns rest\n}\n")
        self.assertIn("error[P143]", self.cli(1, "check"))

    # spec: boundaries/components-own-what-is-left-and-say-what-they-regenerate/declare-regenerated-files [cli]
    def test_regenerated_files_are_owned(self):
        self.edit("host.probata", '"src/host/gen/"', '"tools/"')
        self.assertIn("error[C013]", self.cli(1, "coverage"))
        self.edit("host.probata", '"tools/"', '"src/host/none/"')
        self.assertIn("error[C013]", self.cli(1, "coverage"))
        self.edit("host.probata", '"src/host/none/"', '"../gen/"')
        self.assertIn("error[P010]", self.cli(1, "check"))

    # spec: boundaries/components-own-what-is-left-and-say-what-they-regenerate/paths-are-checked-against-real-files [cli]
    def test_paths_are_checked_against_real_files(self):
        self.edit("host.probata", '  regenerates "src/host/gen/"\n', '  regenerates "src/host/gen/"\n  scope "config/missing.toml"\n')
        self.assertIn("error[C012]", self.cli(1, "coverage"))
        self.edit("host.probata", '  scope "config/missing.toml"\n', "")
        self.edit("host.probata", '"docs/protocol.md"', '"docs/missing.md"')
        self.assertIn("error[C014]", self.cli(1, "coverage"))


unittest.main(argv=["boundaries"], verbosity=2)
PY
