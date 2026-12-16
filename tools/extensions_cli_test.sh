#!/usr/bin/env bash
# Installing, listing and configuring extensions, and validate running what it can, through the CLI.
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

PROJECT = '''[method.surface]
uses = "contract/snapshot"

[method.cli]

[runner.surface]
path = "extensions/contract/probata-contract"
contracts = [["contracts/surface.txt", ["python3", "src/surface.py"]]]
inputs = ["src/surface.py"]

[runner.cli]
path = "tools/run-tests"
command = ["python3", "run_tests.py"]
'''
FEATURE = '''Feature: Billing

  @surface
  Scenario: The surface is the contract
    When A program uses the billing library
    Then It finds the functions the contract lists, with their signatures

  @cli
  Scenario: Refunds are paid
    When A buyer asks for a refund
    Then The refund is paid
'''
SURFACE = "fn refund(order: OrderId) -> Refund\nstruct Refund { amount: Money }\n"
CONTRACT = "# " + "spec: billing/the-surface-is-the-contract [surface]\n" + SURFACE
# A runner of the project's own, outside any extension: it runs the command once per batch.
RUNNER = """#!/usr/bin/env python3
import json, subprocess, sys
req = json.load(sys.stdin)
ids = [c["id"] for c in req["checks"]]
reply = {"protocol": "probata.methods/1"}
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "batch", "satisfies": ids, "payload": {}}]
else:
    code = subprocess.run(req["config"]["command"], stdout=sys.stderr).returncode
    reply["results"] = [{"id": i, "passed": code == 0, "detail": f"exit {code}"} for i in ids]
print(json.dumps(reply))
"""


class Extensions(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        # Runfiles are links: give install the plain folders a developer has.
        self.sources = self.tmp / "sources"
        for name in ("contract", "mav"):
            shutil.copytree(EXTENSIONS / name, self.sources / name, symlinks=False)
        self.root = self.tmp / "project"
        (self.root / "src").mkdir(parents=True)
        (self.root / "specs").mkdir()
        (self.root / "contracts").mkdir()
        (self.root / "specs" / "billing").mkdir()
        (self.root / "specs" / "extensions").mkdir()
        (self.root / "specs" / "probata.toml").write_text(PROJECT)
        (self.root / "specs" / "billing" / "billing.feature").write_text(FEATURE)
        (self.root / "specs" / "extensions" / "extensions.feature").write_text("Feature: Extensions\n")
        (self.root / "src" / "surface.py").write_text(f"print({SURFACE!r}, end='')\n")
        (self.root / "contracts" / "surface.txt").write_text(CONTRACT)
        (self.root / "tools").mkdir()
        (self.root / "tools" / "run-tests").write_text(RUNNER)
        (self.root / "tools" / "run-tests").chmod(0o755)
        (self.root / "run_tests.py").write_text("# " + "spec: billing/refunds-are-paid [cli]\nraise SystemExit(0)\n")
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True, timeout=60)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        # JSON is stdout alone: progress goes to stderr.
        return p.stdout if "--json" in args else p.stdout + p.stderr

    def install_all(self):
        for name in ("contract", "mav"):
            self.cli(0, "install", str(self.sources / name))
        subprocess.run(["git", "add", "-A"], cwd=self.root, check=True)

    # spec: extensions/projects-install-extensions-and-see-what-each-offers/install-an-extension [cli]
    def test_install_checks_the_descriptor_copies_and_runs_nothing(self):
        out = self.cli(0, "install", str(self.sources / "contract"))
        self.assertIn("installed contract 1.0.0 in extensions/contract", out)
        self.assertIn("method <name> uses contract/snapshot;", out)
        command = self.root / "extensions" / "contract" / "probata-contract"
        self.assertTrue(os.access(command, os.X_OK))
        self.assertIn("pass --replace", self.cli(1, "install", str(self.sources / "contract")))
        self.cli(0, "install", str(self.sources / "contract"), "--replace")
        broken = self.tmp / "broken"
        shutil.copytree(self.sources / "mav", broken)
        (broken / "probata-mav").unlink()
        self.assertIn("missing command probata-mav", self.cli(1, "install", str(broken)))
        limited = self.tmp / "limited"
        shutil.copytree(self.sources / "mav", limited)
        descriptor = json.loads((limited / "extension.json").read_text())
        descriptor["capabilities"]["flow"]["limits"] = ["wall"]
        (limited / "extension.json").write_text(json.dumps(descriptor))
        self.assertIn("unknown limit `wall`", self.cli(1, "install", str(limited)))
        self.assertFalse((self.root / "extensions" / "mav").exists(), "a refused extension installs nothing")

    def tree(self, folder):
        return {str(p.relative_to(folder)): (p.read_bytes(), p.stat().st_mode) for p in sorted(folder.rglob("*")) if p.is_file()}

    def variant(self, name, version, command=None):
        folder = self.tmp / name
        shutil.copytree(self.sources / "mav", folder)
        descriptor = json.loads((folder / "extension.json").read_text())
        descriptor["version"] = version
        if command:
            for cap in descriptor["capabilities"].values():
                cap.update(resolve=command, run=command, evidence=command)
            (folder / "probata-mav").rename(folder / command)
        (folder / "extension.json").write_text(json.dumps(descriptor))
        return folder

    # spec: extensions/projects-install-extensions-and-see-what-each-offers/install-only-a-complete-copy [cli]
    def test_install_refuses_a_copy_that_would_leave_a_command_out(self):
        extensions = self.root / "extensions"
        linked = self.variant("linked", "2.0.0")
        (linked / "probata-mav").unlink()
        (linked / "probata-mav").symlink_to(self.sources / "mav" / "probata-mav")
        self.assertIn("probata-mav is a link", self.cli(1, "install", str(linked)))
        self.assertFalse(extensions.exists(), "a refused first install leaves nothing behind")

        self.cli(0, "install", str(self.sources / "mav"))
        before = self.tree(extensions / "mav")
        self.assertIn("probata-mav is a link", self.cli(1, "install", str(linked), "--replace"))
        hidden = self.variant("hidden", "2.0.0", command=".probata-mav")
        self.assertIn("missing command .probata-mav", self.cli(1, "install", str(hidden), "--replace"))
        self.assertEqual(self.tree(extensions / "mav"), before, "the previous installation is untouched")
        self.assertEqual(sorted(p.name for p in extensions.iterdir()), ["mav"], "no staging folder remains")
        mav, = json.loads(self.cli(0, "extensions", "--json"))["extensions"]
        self.assertEqual((mav["version"], mav["problem"]), ("1.0.0", None))

    # spec: extensions/projects-install-extensions-and-see-what-each-offers/install-only-a-complete-copy [cli]
    def test_a_complete_copy_replaces_the_installed_version(self):
        extensions = self.root / "extensions"
        self.cli(0, "install", str(self.sources / "mav"))
        newer = self.variant("newer", "2.0.0")
        self.assertIn("installed mav 2.0.0", self.cli(0, "install", str(newer), "--replace"))
        self.assertEqual(self.tree(extensions / "mav"), {k: v for k, v in self.tree(newer).items() if k != "test_mav.py"})
        self.assertTrue(os.access(extensions / "mav" / "probata-mav", os.X_OK))
        self.assertEqual(sorted(p.name for p in extensions.iterdir()), ["mav"])
        mav, = json.loads(self.cli(0, "extensions", "--json"))["extensions"]
        self.assertEqual((mav["version"], mav["problem"]), ("2.0.0", None))

    # spec: extensions/projects-install-extensions-and-see-what-each-offers/list-what-is-installed [cli]
    def test_extensions_lists_capabilities_and_the_methods_that_use_them(self):
        self.install_all()
        listed = {e["name"]: e for e in json.loads(self.cli(0, "extensions", "--json"))["extensions"]}
        self.assertEqual(sorted(listed), ["contract", "mav"])
        surface, = listed["contract"]["capabilities"]
        self.assertEqual((surface["uses"], surface["methods"]), ("contract/snapshot", ["surface"]))
        self.assertTrue(surface["description"])
        self.assertIn("contract/snapshot  used by surface", self.cli(0, "extensions"))
        shutil.copytree(self.sources / "mav", self.root / "extensions" / "misnamed")
        listed = {e["folder"]: e for e in json.loads(self.cli(1, "extensions", "--json"))["extensions"]}
        self.assertIn("named `mav`", listed["misnamed"]["problem"])

    # spec: extensions/projects-install-extensions-and-see-what-each-offers/leave-the-tests-of-the-package-out [cli]
    def test_install_leaves_the_packages_own_tests_out(self):
        cache = self.sources / "mav" / "__pycache__"
        cache.mkdir(exist_ok=True)
        (cache / "probata-mavcpython-314.pyc").write_bytes(b"\0cache")
        (self.sources / "mav" / "stray.pyc").write_bytes(b"\0cache")
        self.install_all()
        installed = self.root / "extensions" / "mav"
        self.assertFalse((installed / "__pycache__").exists() or (installed / "stray.pyc").exists(), "no Python cache is installed")
        for name in ("mav",):
            installed = sorted(p.name for p in (self.root / "extensions" / name).iterdir())
            self.assertNotIn(f"test_{name}.py", installed)
            self.assertIn(f"probata-{name}", installed)
            self.assertIn("README.md", installed)
        self.cli(0, "coverage")
        marked = self.variant("marked", "2.0.0")
        (marked / "probata-mav").write_text((marked / "probata-mav").read_text() + "# " + "spec: other/rule [cli]\n")
        self.cli(0, "install", str(marked), "--replace")
        self.assertTrue((self.root / "extensions" / "mav" / "probata-mav").is_file(), "a command is always copied")

    # spec: extensions/extensions-check-more-than-bazel-tests/run-a-mav-flow/resolve-a-flow-with-what-it-replays [cli]
    def test_the_mav_extension_installs_with_its_flow_capability(self):
        self.assertIn("installed mav 1.0.0 in extensions/mav", self.cli(0, "install", str(self.sources / "mav")))
        mav, = json.loads(self.cli(0, "extensions", "--json"))["extensions"]
        flow, = mav["capabilities"]
        self.assertEqual((mav["problem"], flow["uses"]), (None, "mav/flow"))
        self.assertTrue(os.access(self.root / "extensions" / "mav" / "probata-mav", os.X_OK))

    # spec: extensions/projects-install-extensions-and-see-what-each-offers/configure-an-installed-capability [cli]
    def test_a_runner_configures_the_capability_its_method_uses(self):
        self.install_all()
        self.cli(0, "check")
        spec = self.root / "specs" / "probata.toml"
        spec.write_text(PROJECT.replace('path = "extensions/contract/probata-contract"', 'path = "tools/other"'))
        self.assertIn("its runner must be \"extensions/contract/probata-contract\"", self.cli(1, "check"))

    # spec: extensions/validation-runs-what-a-runner-can-and-lists-the-rest [cli]
    def test_validate_runs_pending_checks_and_list_only_lists(self):
        self.install_all()
        listed = json.loads(self.cli(1, "validate", "--list", "--json"))
        self.assertEqual(listed["ran"], [])
        self.assertEqual(sorted((i["kind"], i["state"]) for i in listed["items"]), [("test", "missing"), ("test", "missing")])
        ran = json.loads(self.cli(0, "validate", "--json"))
        self.assertEqual(sorted((r["check"], r["passed"]) for r in ran["ran"]),
                         [("billing/refunds-are-paid[cli]", True), ("billing/the-surface-is-the-contract[surface]", True)])
        self.assertEqual((ran["status"], ran["items"]), ("clean", []), "passing checks leave nothing to judge: adequacy is on demand")
        self.assertEqual(json.loads(self.cli(0, "validate", "--json"))["ran"], [], "nothing pending, nothing runs")

    # spec: extensions/extensions-check-more-than-bazel-tests/check-a-structured-contract [cli]
    def test_a_contract_passes_only_when_the_code_prints_it(self):
        self.install_all()
        (self.root / "src" / "surface.py").write_text(f"print({SURFACE.replace('-> Refund', '-> Option<Refund>')!r}, end='')\n")
        ran = {r["check"]: r for r in json.loads(self.cli(1, "validate", "--json"))["ran"]}
        failed = ran["billing/the-surface-is-the-contract[surface]"]
        self.assertFalse(failed["passed"])
        self.assertIn("contracts/surface.txt:1: the contract says 'fn refund(order: OrderId) -> Refund'", failed["detail"])
        (self.root / "src" / "surface.py").write_text(f"print({SURFACE.replace(chr(10), '   ' + chr(10))!r}, end='')\n")
        (self.root / "contracts" / "surface.txt").write_text(CONTRACT.replace("struct", "# " + "spec: billing/the-surface-is-the-contract [surface]\nstruct"))
        ran = {r["check"]: r for r in json.loads(self.cli(0, "validate", "--json"))["ran"]}
        self.assertTrue(ran["billing/the-surface-is-the-contract[surface]"]["passed"], "marks and trailing spaces aside")
        (self.root / "src" / "surface.py").write_text("raise SystemExit(4)\n")
        ran = {r["check"]: r for r in json.loads(self.cli(1, "validate", "--json"))["ran"]}
        self.assertIn("the command exited 4", ran["billing/the-surface-is-the-contract[surface]"]["detail"])

    # spec: extensions/validation-runs-what-a-runner-can-and-lists-the-rest [cli]
    def test_a_report_of_another_command_is_not_imported(self):
        self.install_all()
        spec = self.root / "specs" / "probata.toml"
        spec.write_text(PROJECT.replace('["python3", "run_tests.py"]', '["python3", "run_tests.py", "pass"]'))
        (self.root / "run_tests.py").write_text("# " + "spec: billing/refunds-are-paid [cli]\nimport sys\nsys.exit(0 if sys.argv[1] == 'pass' else 1)\n")
        shutil.copytree(self.root, self.tmp / "other", symlinks=True)
        report = self.tmp / "result.json"
        self.cli(0, "validate", "--report", str(report))
        other = self.tmp / "other"
        (other / "specs" / "probata.toml").write_text(spec.read_text().replace('"pass"]', '"fail"]'))
        before = subprocess.run([PROBATA, "validate", "--list", "--json"], cwd=other, capture_output=True, text=True).stdout
        refused = subprocess.run([PROBATA, "validate", "--import", str(report)], cwd=other, capture_output=True, text=True)
        self.assertNotEqual(refused.returncode, 0, refused.stdout)
        after = subprocess.run([PROBATA, "validate", "--list", "--json"], cwd=other, capture_output=True, text=True).stdout
        self.assertEqual(before, after, "nothing was written")
        self.cli(0, "validate")
        spec.write_text(spec.read_text().replace('"pass"]', '"fail"]'))
        pending = json.loads(self.cli(1, "validate", "--list", "--json"))["items"]
        self.assertIn(("test", "stale"), [(i["kind"], i["state"]) for i in pending if i["subject"] == "billing/refunds-are-paid"])


unittest.main(argv=["extensions_cli_test"])
PY
