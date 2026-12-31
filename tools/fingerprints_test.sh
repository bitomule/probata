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
PROJECT = '''global = ["toolchain"]

[runner.unit]
path = "runner"

[runner.load]
path = "runner"
inputs = ["project.cfg"]
'''
SHOP = '''Feature: Shop

  Rule: Checkout

    @unit @agent
    Scenario: Total
      Crosses: pay/charging/charge
      Assets: design/total.png
      Criteria: the total is easy to find
      When a basket is checked out
      Then the total includes every item

    @unit
    Scenario: Shipping
      When a basket ships
      Then shipping costs 5

    @load
    Scenario: Many baskets
      When a thousand baskets are checked out
      Then each has its total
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

// spe''' + '''c: shop/checkout/total
#[test]
fn total() {
    assert_eq!(shop::total(), 3);
}

// spe''' + '''c: shop/checkout/shipping
#[test]
fn shipping() {
    assert_eq!(shop::shipping(), 5);
}
'''
LOAD = "// spe" + "c: shop/checkout/many-baskets\nfn many() {}\n"
RUNNER = '''#!/usr/bin/env python3
import json
import sys

req = json.load(sys.stdin)
reply = {"protocol": "probata.methods/1"}
ids = sorted(c["id"] for c in req["checks"])
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "batch", "satisfies": ids, "payload": {}}]
else:
    reply["results"] = [{"id": key, "passed": True, "detail": "fixture"} for key in ids]
print(json.dumps(reply))
'''
MARKED = "// " + "implements: shop\npub fn x() {}\n"
TOTAL = "shop/checkout/total"
COMPLETE, LOADED = ("run", "complete"), ("run", "load")
JUDGED = ("judgment", TOTAL)


def run(root, *args):
    return subprocess.run([PROBATA, *args], cwd=root, capture_output=True, text=True)


def ledger(root):
    """Every file of the ledger of a project outside git, by its path in it."""
    folder = root / ".probata/ledger"
    return {str(p.relative_to(folder)): p.read_text() for p in sorted(folder.rglob("*")) if p.is_file()}


def rested(root):
    """What the last results rested on, as this clone keeps it: the inputs by the subject or file they belong to."""
    folder = root / ".probata/runs/local/inputs"
    return {str(p.relative_to(folder)): json.loads(p.read_text())["inputs"] for p in folder.rglob("*.json")}


class Fingerprints(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        files = {
            "specs/probata.toml": PROJECT, "specs/shop/shop.feature": SHOP, "specs/shop/shop.toml": SHOP_TOML,
            "specs/pay/pay.feature": PAY, "specs/pay/pay.toml": PAY_TOML, "runner": RUNNER, "project.cfg": "fixture", "toolchain": "v1",
            "docs/pay.json": '{"charge": {}}\n', "design/total.png": "v1", "README.md": "Shop\n",
            "src/shop/total.rs": "// " + "implements: shop\npub fn total() -> u32 { 3 }\n", "src/pay/charge.rs": "// " + "implements: pay\npub fn charge() {}\n",
            "tests/shop_test.rs": TEST, "tests/load_test.rs": LOAD,
        }
        for path, text in files.items():
            p = self.root / path
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        (self.root / "runner").chmod(0o755)
        self.cli(1, "validate")
        self.record(self.root)
        self.cli(0, "validate", "--list")

    def record(self, root):
        done = run(root, "judge", TOTAL, "met", "--method", "agent", "--by", "agent", "--reasoning", "r")
        self.assertEqual(done.returncode, 0, done.stderr)

    def cli(self, expected, *args):
        p = run(self.root, *args)
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout + p.stderr

    def write(self, path, old, new):
        p = self.root / path
        text = p.read_text()
        self.assertIn(old, text)
        p.write_text(text.replace(old, new))

    def items(self):
        p = run(self.root, "validate", "--list", "--json")
        self.assertIn(p.returncode, (0, 1), p.stderr)
        return json.loads(p.stdout)["items"]

    def pending(self):
        return sorted((i["kind"], i["subject"]) for i in self.items())

    def after_run(self):
        """What a run of the tests leaves to judge."""
        self.assertIn(run(self.root, "validate").returncode, (0, 1))
        return self.pending()

    # spec: verification/results-say-what-they-rest-on/entries-keep-their-inputs
    def test_this_clone_keeps_what_a_result_rests_on_and_the_ledger_only_fingerprints(self):
        kept = [{(i["role"], i["id"]) for i in inputs} for inputs in rested(self.root).values()]
        self.assertTrue(all(set(i) == {"role", "id", "digest"} for inputs in rested(self.root).values() for i in inputs))
        for wanted in [{("test", "tests/load_test.rs"), ("runner", "runner"), ("global", "toolchain")},
                       {("code", "src/shop/total.rs"), ("meaning", "rule"), ("criteria", "rule")}]:
            self.assertTrue(any(wanted <= roles for roles in kept), (wanted, kept))
        for file, text in ledger(self.root).items():
            for never in ("inputs", "tests/", "src/", "project.cfg"):
                self.assertNotIn(never, text, file)

    # spec: verification/results-say-what-they-rest-on/validate-says-why
    def test_validate_says_what_changed(self):
        self.write("src/shop/total.rs", "3", "4")
        self.write("project.cfg", "fixture", "other")
        out = self.cli(1, "validate", "--list", "--why")
        self.assertIn("why: changed code src/shop/total.rs", out)
        changed = {(i["kind"], i["subject"]): i.get("changed") for i in self.items()}
        self.assertEqual(changed[JUDGED], ["changed code src/shop/total.rs"])
        self.assertEqual(len(changed[LOADED]), 1)
        self.assertRegex(changed[LOADED][0], "^changed .*project.cfg$")
        self.assertIsNone(changed[COMPLETE])

    # spec: verification/results-say-what-they-rest-on/validate-says-why
    def test_a_result_another_clone_recorded_says_so(self):
        # What a clone keeps to itself is not in one that only received the ledger.
        shutil.rmtree(self.root / ".probata/runs/local")
        self.write("src/shop/total.rs", "3", "4")
        changed = {(i["kind"], i["subject"]): i.get("changed") for i in self.items()}
        self.assertIn("another clone", " ".join(changed[JUDGED] or []))

    # spec: verification/results-say-what-they-rest-on/a-contract-that-cannot-be-read-stops-validation
    def test_a_contract_that_cannot_be_read_stops_validate(self):
        before = ledger(self.root)
        self.write("specs/pay/pay.toml", "docs/pay.json", "docs/protocol.md")
        self.assertIn("contract `docs/protocol.md` of boundary `pay/charging` is not a file that counts", self.cli(2, "validate"))
        self.write("specs/pay/pay.toml", "docs/protocol.md", "docs/pay.json")
        (self.root / "docs/pay.json").unlink()
        self.assertIn("contract `docs/pay.json` of boundary `pay/charging` is not a file that counts", self.cli(2, "validate"))
        self.assertEqual(ledger(self.root), before)
        (self.root / "docs/pay.json").write_text('{"charge": {"amount": 1}}\n')
        self.assertEqual([i for i in self.pending() if i[0] in ("run", "test", "untested")], [COMPLETE])

    # spec: verification/results-say-what-they-rest-on/no-change-expires-a-rule-with-a-test
    def test_code_a_test_or_the_text_of_a_rule_leave_one_run_and_no_rule(self):
        for path, old, new in [("src/shop/total.rs", "3", "4"), ("tests/shop_test.rs", "assert_eq!(shop::shipping(), 5)", "assert!(true)"),
                               ("specs/shop/shop.feature", "shipping costs 5", "shipping costs 6")]:
            self.write(path, old, new)
            self.assertEqual([i for i in self.pending() if i[0] != "judgment"], [COMPLETE], path)
            states = {row["ref"]: row["state"] for row in json.loads(run(self.root, "status", "--json").stdout)}
            self.assertEqual(states["shop/checkout/shipping"], "not-verified", path)
            self.assertNotIn(COMPLETE, self.after_run(), path)
        self.record(self.root)
        self.cli(0, "validate", "--list")

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches
    def test_a_controlled_change_reopens_only_what_it_touches(self):
        # Production only: the judgment that read it.
        self.write("src/shop/total.rs", "3", "4")
        self.assertEqual(self.after_run(), [JUDGED])
        self.record(self.root)
        self.cli(0, "validate", "--list")
        # A rule of a group: nobody is asked to judge the group.
        self.write("specs/shop/shop.feature", "shipping costs 5", "shipping costs 6")
        self.assertEqual(self.after_run(), [])
        # A local explanation: nothing.
        self.write("specs/shop/shop.feature", "  Rule: Checkout", "  # Totals come first.\n  Rule: Checkout")
        self.write("README.md", "Shop", "Shop and totals")
        self.assertEqual(self.after_run(), [])
        # A normative image: what judges the rule that names it.
        (self.root / "design/total.png").write_text("v2")
        self.assertIn(JUDGED, self.after_run())
        self.record(self.root)
        self.cli(0, "validate", "--list")
        self.cli(0, "validate", "--list")
        # A lost mark: a gap, never a reuse.
        self.write("tests/shop_test.rs", "spe" + "c: shop/checkout/shipping", "shipping")
        self.assertIn(("untested", "shop/checkout/shipping"), self.pending())

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches
    def test_line_endings_of_text_files_do_not_reopen_anything(self):
        for p in self.root.rglob("*"):
            if p.is_file() and ".probata" not in p.parts:
                p.write_bytes(p.read_bytes().replace(b"\n", b"\r\n"))
        self.cli(0, "validate", "--list")

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches
    def test_a_binary_file_is_read_as_it_is(self):
        png = self.root / "design/total.png"
        for content in (b"\0a\r\nb", b"\0a\nb"):
            png.write_bytes(content)
            self.assertTrue({COMPLETE, JUDGED} <= set(self.pending()))
            self.assertNotIn(COMPLETE, self.after_run())
            self.record(self.root)
            self.cli(0, "validate", "--list")

    # spec: verification/results-say-what-they-rest-on/a-controlled-change-reopens-only-what-it-touches
    def test_what_gitignore_and_probataignore_ignore_does_not_count(self):
        (self.root / ".gitignore").write_text("src/shop/generated.rs\n")
        (self.root / ".probataignore").write_text("src/shop/scratch.rs\n")
        self.assertEqual(self.after_run(), [])
        for ignored in ["generated.rs", "scratch.rs"]:
            (self.root / "src/shop" / ignored).write_text(MARKED)
            self.assertEqual(self.after_run(), [], ignored)
        (self.root / "src/shop/counted.rs").write_text(MARKED)
        self.assertEqual(self.after_run(), [JUDGED])

    # spec: verification/results-say-what-they-rest-on/a-file-nobody-claims-reopens-no-judgment
    def test_a_file_nobody_claims_reopens_no_judgment_and_no_run_apart(self):
        free = self.root / "src/free.rs"
        for change in (lambda: free.write_text("pub fn free() {}\n"), lambda: free.write_text("pub fn free() -> u8 { 1 }\n"), free.unlink):
            change()
            self.assertLessEqual(set(self.pending()), {COMPLETE})
            self.assertEqual(self.after_run(), [])
        self.assertFalse([f for f, inputs in rested(self.root).items() for i in inputs if i["id"] in ("README.md", "src/free.rs")])

    # spec: verification/results-say-what-they-rest-on/entries-keep-their-inputs
    def test_a_repository_makes_no_difference_to_what_is_judged(self):
        # The same project in a git repository records the same judgments, byte for byte, in its ref
        # refs/probata/ledger that this one records in .probata/ledger, and one line for each run.
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        other = Path(tmp.name) / "repo"
        shutil.copytree(self.root, other, ignore=shutil.ignore_patterns(".probata"))
        subprocess.run(["git", "init", "-q"], cwd=other, check=True)
        subprocess.run(["git", "add", "."], cwd=other, check=True)
        self.assertEqual(run(other, "validate").returncode, 1)
        self.record(other)
        self.assertEqual(self.cli(0, "validate", "--list"), run(other, "validate", "--list").stdout)
        git = lambda *args: subprocess.run(["git", *args], cwd=other, capture_output=True, text=True, check=True).stdout
        there = {k: git("show", f"refs/probata/ledger:{k}") for k in git("ls-tree", "-r", "--name-only", "refs/probata/ledger").split()}
        here = ledger(self.root)
        judged = lambda files: {k: v for k, v in files.items() if not k.startswith("_runs/")}
        self.assertEqual(judged(here), judged(there))
        self.assertEqual([sum(v.count("\n") for k, v in files.items() if k.startswith("_runs/")) for files in (here, there)], [2, 2])
        self.assertFalse((other / ".probata/ledger").exists())


unittest.main(argv=["fingerprints"], verbosity=2)
PY
