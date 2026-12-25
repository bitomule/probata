#!/usr/bin/env bash
# What a recorded result rests on and what a controlled change reopens, through the public CLI only.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
python3 -I - "$probata" <<'PY'
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

PROBATA = sys.argv.pop()
PROJECT = '''[method.unit]

[runner.unit]
path = "runner"
inputs = ["project.cfg"]
'''
SHOP = '''@unit
Feature: Shop

  Rule: Checkout

    Scenario: Total
      Crosses: pay/charging/charge
      Assets: design/total.png
      When a basket is checked out
      Then the total includes every item

    Scenario: Shipping
      When a basket ships
      Then shipping costs 5
'''
SHOP_TOML = '''depends = ["pay"]
'''
PAY = '''Feature: Pay
'''
PAY_TOML = '''[boundary.charging]
title = "Charging"
consumers = ["shop"]
operations = ["charge"]
contract = "docs/pay.json"
compatibility = "Fields are only added"
'''
TEST = '''use shop;

fn assert_total(t: u32) {
    assert_eq!(t, 3);
}

// spe''' + '''c: shop/checkout/total [unit]
#[test]
fn total() {
    assert_total(shop::total());
}

// spe''' + '''c: shop/checkout/shipping [unit]
#[test]
fn shipping() {
    assert_eq!(shop::shipping(), 5);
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
MARKED = "// " + "implements: shop\npub fn x() {}\n"
TOTAL = "shop/checkout/total"
SHIPPING = "shop/checkout/shipping"


def states(root, component):
    """The states a component passed at, newest first, as its line in the ledger says."""
    lines = [l.split() for f in (root / ".probata/ledger/_components-2").glob("*.txt") for l in f.read_text().splitlines()]
    return next((line[1:] for line in lines if line[0] == component), [])


def rested(root, key):
    """What the last result of a component or a ledger file rested on, as this clone keeps it."""
    return json.loads((root / f".probata/runs/local/inputs/{key}.json").read_text())


class Fingerprints(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        files = {
            "specs/probata.toml": PROJECT, "specs/shop/shop.feature": SHOP, "specs/shop/shop.toml": SHOP_TOML,
            "specs/pay/pay.feature": PAY, "specs/pay/pay.toml": PAY_TOML, "runner": RUNNER, "project.cfg": "fixture",
            "docs/pay.json": '{"charge": {}}\n', "design/total.png": "v1", "README.md": "Shop\n",
            "src/shop/total.rs": "// " + "implements: shop\npub fn total() -> u32 { 3 }\n", "src/pay/charge.rs": "// " + "implements: pay\npub fn charge() {}\n",
            "tests/shop_test.rs": TEST,
        }
        for path, text in files.items():
            p = self.root / path
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        (self.root / "runner").chmod(0o755)
        self.cli(1, "validate")
        self.cli(0, "judge", "shop/checkout", "met", "--kind", "composition", "--reasoning", "r", "--nearest-wrong", "w")
        self.cli(0, "validate", "--list")

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout + p.stderr

    def write(self, path, old, new):
        p = self.root / path
        text = p.read_text()
        self.assertIn(old, text)
        p.write_text(text.replace(old, new))

    def pending(self):
        p = subprocess.run([PROBATA, "validate", "--list", "--json"], cwd=self.root, capture_output=True, text=True)
        self.assertIn(p.returncode, (0, 1), p.stderr)
        return sorted((i["kind"], i["subject"]) for i in json.loads(p.stdout)["items"])

    def reverified(self):
        p = subprocess.run([PROBATA, "validate"], cwd=self.root, capture_output=True, text=True)
        self.assertIn(p.returncode, (0, 1), p.stderr)
        return self.pending()

    # spec: verification/results-say-what-they-rest-on/entries-keep-their-inputs [cli]
    def test_this_clone_keeps_what_the_last_state_rests_on_and_the_ledger_only_the_states(self):
        last = rested(self.root, "shop")
        self.assertEqual(states(self.root, "shop"), [last["fingerprint"]])
        roles = {(i["role"], i["id"]) for i in last["inputs"]}
        self.assertTrue({("meaning", TOTAL), ("test", "tests/shop_test.rs"), ("implementation", "src/shop/total.rs"),
                         ("contract", "docs/pay.json"), ("runner", "runner")} <= roles, roles)
        self.assertTrue(all(set(i) == {"role", "id", "digest"} for i in last["inputs"]))
        self.assertFalse((self.root / ".probata/ledger/shop/methods").exists(), "a test has no file of its own")
        self.assertNotIn("inputs", (self.root / ".probata/ledger/shop/composition/checkout.json").read_text())
        self.assertFalse((self.root / ".probata/ledger/shop/adequate").exists(), "an adequate review is never recorded")
        self.write("src/shop/total.rs", "3", "4")
        self.cli(0, "validate")
        self.assertEqual(states(self.root, "shop"), [rested(self.root, "shop")["fingerprint"], last["fingerprint"]])

    # spec: verification/results-say-what-they-rest-on/validate-says-why [cli]
    def test_validate_says_what_changed(self):
        self.write("src/shop/total.rs", "3", "4")
        out = self.cli(1, "validate", "--list", "--why")
        self.assertIn("why: changed implementation src/shop/total.rs", out)
        items = json.loads(self.cli(1, "validate", "--list", "--json"))["items"]
        self.assertEqual({tuple(i["changed"]) for i in items}, {("changed implementation src/shop/total.rs",)})

    # spec: verification/results-say-what-they-rest-on/other-components-count-through-their-contracts [cli]
    def test_another_component_counts_through_its_contract(self):
        self.write("src/pay/charge.rs", "{}", "{ }")
        self.assertEqual(self.pending(), [("composition", "shop/checkout")], "its code reopens no test, only the review of a component that depends on it")
        self.assertIn("why: changed dependency pay", self.cli(1, "validate", "--list", "--why"))
        self.cli(0, "judge", "shop/checkout", "met", "--kind", "composition", "--reasoning", "r", "--nearest-wrong", "w")
        self.write("docs/pay.json", "{}", '{"amount": 1}')
        self.assertIn("why: changed contract docs/pay.json", self.cli(1, "validate", "--list", "--why"))
        self.assertEqual(self.pending(), [("test", SHIPPING), ("test", TOTAL)])

    # spec: verification/results-say-what-they-rest-on/other-components-count-through-their-contracts [cli]
    def test_a_contract_that_cannot_be_read_stops_validate(self):
        before = states(self.root, "shop")
        self.write("specs/pay/pay.toml", "docs/pay.json", "docs/protocol.md")
        self.assertIn("contract `docs/protocol.md` of boundary `pay/charging` is not a file that counts", self.cli(2, "validate"))
        self.assertEqual(states(self.root, "shop"), before)
        self.write("specs/pay/pay.toml", "docs/protocol.md", "docs/pay.json")
        (self.root / "docs/pay.json").unlink()
        self.assertIn("contract `docs/pay.json` of boundary `pay/charging` is not a file that counts", self.cli(2, "validate"))
        self.assertEqual(states(self.root, "shop"), before)

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches [cli]
    def test_an_edit_to_a_test_file_reopens_every_check_that_rests_on_it(self):
        self.write("tests/shop_test.rs", "assert_eq!(t, 3);", "assert!(t > 0);")
        self.assertEqual(self.pending(), [("test", SHIPPING), ("test", TOTAL)])
        self.assertIn("why: changed test tests/shop_test.rs", self.cli(1, "validate", "--list", "--why"))
        self.assertEqual(self.reverified(), [])

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches [cli]
    def test_a_controlled_change_reopens_only_what_it_touches(self):
        # Production only: the checks of its component run again.
        self.write("src/shop/total.rs", "3", "4")
        self.assertEqual(self.reverified(), [])
        # A child: the checks of its component and its parent's review.
        self.write("specs/shop/shop.feature", "shipping costs 5", "shipping costs 6")
        self.assertEqual(self.reverified(), [("composition", "shop/checkout")])
        self.cli(0, "judge", "shop/checkout", "met", "--kind", "composition", "--reasoning", "r", "--nearest-wrong", "w")
        # A local explanation: nothing.
        self.write("specs/shop/shop.feature", "  Rule: Checkout", "  # Totals come first.\n  Rule: Checkout")
        self.write("README.md", "Shop", "Shop and totals")
        self.cli(0, "validate", "--list")
        self.cli(0, "validate", "--list")
        # A normative image: the component of the rule that names it.
        (self.root / "design/total.png").write_text("v2")
        self.assertEqual(self.pending(), [("test", SHIPPING), ("test", TOTAL)])
        self.assertEqual(self.reverified(), [])
        # A lost mark: a gap, never a reuse.
        self.write("tests/shop_test.rs", "spe" + "c: shop/checkout/shipping [unit]", "shipping")
        self.assertIn(("untested", SHIPPING), self.pending())

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches [cli]
    def test_line_endings_of_text_files_do_not_reopen_anything(self):
        for p in self.root.rglob("*"):
            if p.is_file() and ".probata" not in p.parts:
                p.write_bytes(p.read_bytes().replace(b"\n", b"\r\n"))
        self.cli(0, "validate", "--list")

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches [cli]
    def test_a_binary_file_is_read_as_it_is(self):
        png = self.root / "design/total.png"
        png.write_bytes(b"\0a\r\nb")
        self.assertEqual(self.pending(), [("test", SHIPPING), ("test", TOTAL)])
        self.assertEqual(self.reverified(), [])
        self.cli(0, "validate", "--list")
        png.write_bytes(b"\0a\nb")
        self.assertEqual(self.pending(), [("test", SHIPPING), ("test", TOTAL)])

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches [cli]
    def test_what_gitignore_and_probataignore_ignore_does_not_count(self):
        (self.root / ".gitignore").write_text("src/shop/generated.rs\n")
        (self.root / ".probataignore").write_text("src/shop/scratch.rs\n")
        self.cli(0, "validate", "--list")
        for ignored in ["generated.rs", "scratch.rs"]:
            (self.root / "src/shop" / ignored).write_text(MARKED)
            self.cli(0, "validate", "--list")
        (self.root / "src/shop/counted.rs").write_text(MARKED)
        self.assertEqual(self.pending(), [("test", SHIPPING), ("test", TOTAL)])

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches [cli]
    def test_a_repository_makes_no_difference(self):
        # The same project in a git repository records the same entries, byte for byte, in its
        # ref refs/probata/ledger that this one records in .probata/ledger.
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        other = Path(tmp.name) / "repo"
        shutil.copytree(self.root, other, ignore=shutil.ignore_patterns(".probata"))
        run = lambda expected, *args: self.assertEqual(
            subprocess.run([PROBATA, *args], cwd=other, capture_output=True, text=True).returncode, expected, args)
        subprocess.run(["git", "init", "-q"], cwd=other, check=True)
        subprocess.run(["git", "add", "."], cwd=other, check=True)
        run(1, "validate")
        run(0, "judge", "shop/checkout", "met", "--kind", "composition", "--reasoning", "r", "--nearest-wrong", "w")
        self.assertEqual(self.cli(0, "validate", "--list"),
                         subprocess.run([PROBATA, "validate", "--list"], cwd=other, capture_output=True, text=True).stdout)
        folder = self.root / ".probata/ledger"
        here = {str(p.relative_to(folder)): p.read_text() for p in sorted(folder.rglob("*")) if p.is_file()}
        keys = subprocess.run(["git", "ls-tree", "-r", "--name-only", "refs/probata/ledger"], cwd=other,
                              capture_output=True, text=True, check=True).stdout.split()
        there = {k: subprocess.run(["git", "show", f"refs/probata/ledger:{k}"], cwd=other, capture_output=True,
                                   text=True, check=True).stdout for k in keys}
        self.assertEqual(here, there)
        self.assertFalse((other / ".probata/ledger").exists())


PACKAGED_PROJECT = '''[method.unit]
uses = "pk/test"
'''
PACKAGED = '''@unit
Feature: Shop

  Scenario: Total
    When a basket is checked out
    Then the total includes every item
'''
DESCRIPTOR = {"name": "pk", "version": "1.0.0", "description": "A package", "protocol": "probata.methods/1",
              "capabilities": {"test": {"description": "Runs tests", "resolve": "resolve", "run": "run",
                                        "evidence": "evidence", "selectors": ["build/"]}}}
OPERATION = '''#!/usr/bin/env python3
import json, sys
q = json.load(sys.stdin)
ids = sorted(c["id"] for c in q["checks"])
reply = {"protocol": q["protocol"]}
if q["request"] == "resolve":
    reply["tasks"] = [{"id": "job", "satisfies": ids, "payload": {}}]
elif q["request"] == "run":
    reply["evidence"] = {}
else:
    reply["results"] = [{"id": i, "passed": True, "detail": "fixture"} for i in ids]
print(json.dumps(reply))
'''


class Unclaimed(unittest.TestCase):
    """An extension method in a project where most files belong to nobody."""

    package = "pk"

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        files = {
            "specs/probata.toml": PACKAGED_PROJECT.replace("pk", self.package), "specs/shop/shop.feature": PACKAGED,
            f"extensions/{self.package}/extension.json": json.dumps({**DESCRIPTOR, "name": self.package}),
            "build/BUILD": "targets\n", "tests/shop_test.rs": "// spe" + "c: shop/total [unit]\nfn total() {}\n",
            "src/total.rs": "// " + "implements: shop/total\npub fn total() {}\n",
            "README.md": "Shop\n", "src/free.rs": "pub fn free() {}\n",
        }
        files.update({f"vendor/lib{n}.rs": f"pub fn f{n}() {{}}\n" for n in range(50)})
        for op in ("resolve", "run", "evidence"):
            files[f"extensions/{self.package}/{op}"] = OPERATION
        for path, text in files.items():
            p = self.root / path
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
            if path.startswith(f"extensions/{self.package}/") and not path.endswith(".json"):
                p.chmod(0o755)
        Fingerprints.cli(self, 0, "validate")
        Fingerprints.cli(self, 0, "validate", "--list")

    def pending(self):
        return Fingerprints.pending(self)

    # spec: verification/results-say-what-they-rest-on/a-file-nobody-claims-changes-no-check [cli]
    def test_a_file_nobody_claims_is_in_no_state(self):
        for f in (self.root / ".probata/runs/local/inputs").rglob("*.json"):
            ids = {i["id"] for i in json.loads(f.read_text())["inputs"]}
            self.assertFalse({"README.md", "src/free.rs", "vendor/lib0.rs"} & ids, (f, ids))
        check = rested(self.root, "shop")["inputs"]
        self.assertEqual({(i["role"], i["id"]) for i in check if i["role"] in ("test", "implementation", "selector")},
                         {("test", "tests/shop_test.rs"), ("implementation", "src/total.rs"), ("selector", "build/BUILD")})

    # spec: verification/results-say-what-they-rest-on/a-file-nobody-claims-changes-no-check [cli]
    def test_editing_adding_or_removing_a_file_nobody_claims_reopens_nothing(self):
        (self.root / "src/free.rs").write_text("pub fn free() -> u8 { 1 }\n")
        (self.root / "vendor/new.rs").write_text("pub fn new() {}\n")
        (self.root / "vendor/lib1.rs").unlink()
        self.assertEqual(self.pending(), [])
        (self.root / "build/BUILD").write_text("targets and more\n")
        self.assertEqual(self.pending(), [("test", "shop/total")])


class BazelChecked(Unclaimed):
    """A rule checked with Bazel rests on its own files, test and command, not on the build files."""

    package = "bazel"

    # spec: verification/results-say-what-they-rest-on/a-rule-checked-with-bazel-rests-on-its-own [cli]
    def test_a_file_nobody_claims_is_in_no_state(self):
        check = rested(self.root, "shop")["inputs"]
        self.assertEqual({(i["role"], i["id"]) for i in check if i["role"] in ("test", "implementation", "selector", "package")},
                         {("test", "tests/shop_test.rs"), ("implementation", "src/total.rs")})

    # spec: verification/results-say-what-they-rest-on/a-rule-checked-with-bazel-rests-on-its-own [cli]
    def test_editing_adding_or_removing_a_file_nobody_claims_reopens_nothing(self):
        (self.root / "build/BUILD").write_text("targets and more\n")
        (self.root / "extensions/bazel/resolve").write_text(OPERATION + "# changed\n")
        self.assertEqual(self.pending(), [])
        (self.root / "src/total.rs").write_text("// " + "implements: shop/total\npub fn total() -> u8 { 1 }\n")
        self.assertEqual(self.pending(), [("test", "shop/total")])


unittest.main(argv=["fingerprints"], verbosity=2)
PY
