#!/usr/bin/env bash
# spec: library/a-synthetic-corpus-holds-the-hard-cases-of-a-migration/each-hard-case-gives-what-the-readme-says
# The parity corpus (corpus/parity): each hard case gives what its README says, through the CLI.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
here="$(pwd)"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
python3 -I - "$here/corpus/parity" "$here/extensions/bazel" "$probata" <<'PY'
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

PROBATA = sys.argv.pop()
BAZEL = Path(sys.argv.pop())
CORPUS = Path(sys.argv.pop())
WRONG = {
    "billing/refund-what-is-left": "Paying the whole amount again",
    "billing/refunds-are-recorded": "Recording the refund without its order",
    "shipping/refunds-are-recorded": "Recording the shipping refund without its parcel",
    "shipping/parcels-are-weighed": "One price for every parcel",
}
REASONING = ("--reasoning", "The test feeds the case and checks the outcome the rule names")


class Corpus(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "parity"
        # Runfiles are links: give the corpus and the extension the plain files a checkout has.
        shutil.copytree(CORPUS, self.root, symlinks=False)
        shutil.copytree(BAZEL, Path(tmp.name) / "bazel", symlinks=False)
        self.git("init", "-q")
        self.cli(0, "install", str(Path(tmp.name) / "bazel"))
        self.git("add", ".")
        self.git("-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-qm", "corpus")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, check=True, capture_output=True)

    def cli(self, expected, *args, env=None, stdout=False):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True, text=True, timeout=120,
                           env={**os.environ, **(env or {})})
        self.assertEqual(p.returncode, expected, (args, p.stdout, p.stderr))
        return p.stdout if stdout or "--json" in args else p.stdout + p.stderr

    def items(self):
        p = subprocess.run([PROBATA, "validate", "--list", "--json"], cwd=self.root, capture_output=True, text=True, timeout=60)
        self.assertIn(p.returncode, (0, 1), p.stderr)
        return sorted((i["kind"], i["subject"], i.get("method"), i["state"]) for i in json.loads(p.stdout)["items"])

    def runs(self):
        log = self.root / "bazel-runs.log"
        runs = log.read_text().splitlines() if log.exists() else []
        log.unlink(missing_ok=True)
        return sorted(runs)

    def unit_checks(self):
        return [(sub, s) for k, sub, m, s in self.items() if k == "test" and m == "bazel" and sub.startswith("billing/")]

    def test_titles_that_collide_across_files_are_two_rules(self):
        rows = {r["ref"]: (r["state"], r["by"]) for r in json.loads(self.cli(0, "status", "--json"))}
        for rule in ("billing/refunds-are-recorded", "shipping/refunds-are-recorded"):
            self.assertEqual(rows[rule], ("not-verified", ["bazel"]))

    def test_a_rule_on_a_superseded_adr_is_a_warning_naming_its_successor(self):
        out = self.cli(0, "check")
        self.assertIn("W110", out)
        self.assertIn("billing/refund-to-balance", out)
        self.assertNotIn("error[", out)
        self.assertEqual(out.count("warning["), 1, out)

    def test_shared_targets_run_once(self):
        # Every check passes, and nothing is left: adequacy is judged on demand.
        self.cli(0, "validate")
        self.assertEqual(self.runs(), ["//tests:billing_test", "//tests:refunds_test",
                                       "//tests:shipping_test"])
        self.assertEqual(self.items(), [])

    def test_a_root_given_as_a_relative_path_keeps_nothing_of_an_earlier_run(self):
        def validate(expected, env=None):
            p = subprocess.run([PROBATA, "validate", "--root", self.root.name], cwd=self.root.parent, capture_output=True, text=True,
                               timeout=120, env={**os.environ, **(env or {})})
            self.assertEqual(p.returncode, expected, (p.stdout, p.stderr))
            return p.stdout
        self.assertNotIn("inputs changed", validate(0))
        self.assertEqual(self.status(), "")
        (self.root / "README.md").write_text("Another content\n")
        self.assertIn("//tests:billing_test (FAILED)", validate(1, {"FAIL": "//tests:billing_test"}))

    def tree(self):
        return {str(p): p.read_bytes() for p in sorted((self.root / ".probata").rglob("*")) if p.is_file()}

    def test_an_adequate_review_is_on_demand_and_records_nothing(self):
        self.cli(0, "validate")
        before = self.tree()
        rule = "billing/refunds-are-recorded"
        out = self.cli(0, "judge", rule, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", WRONG[rule])
        self.assertIn(f"judged {rule} adequate met", out)
        self.assertEqual(self.tree(), before, "the review is printed, never recorded")
        self.assertEqual(self.items(), [])
        refunds = self.root / "tests" / "refunds_test.py"
        refunds.write_text(refunds.read_text().replace('"order-1", 20', '"order-2", 20'))
        self.assertEqual(self.items(), [("run", "complete", None, "missing")], "the tests run once more, all together")
        self.cli(0, "validate")
        self.assertEqual(self.items(), [])

    def test_an_open_proposal_reads_against_the_approved_specs(self):
        shutil.copy(self.root / "proposal" / "billing.feature", self.root / "specs" / "billing" / "billing.feature")
        graph = json.loads(self.cli(0, "graph", "--against", "HEAD", stdout=True))
        changes = {r["ref"]: r["change"] for r in graph["rules"]}
        self.assertEqual(changes["billing/refund-what-is-left"], "changed")
        self.assertEqual(changes["billing/refunds-name-their-reason"], "new")
        self.assertEqual(changes["shipping/refunds-are-recorded"], "unchanged")
        self.assertEqual(graph["against"]["reopens"], {"runs": [], "tests": [], "judgements": []})
        self.assertEqual(graph["against"]["untouched_tests"], [{"ref": "billing/refund-what-is-left", "files": ["tests/billing_test.py"]}])

    # spec: library/a-synthetic-corpus-holds-the-hard-cases-of-a-migration/walk-a-change-end-to-end
    def test_a_change_walks_from_proposal_to_delivery(self):

        def review(rule, verdict, wrong, reasoning=REASONING):
            before = self.tree()
            self.cli(0 if verdict == "met" else 1, "judge", rule, verdict, "--kind", "adequate", *reasoning, "--nearest-wrong", wrong)
            self.assertEqual(self.tree(), before, "an adequate review records nothing")

        refund = "billing/refund-what-is-left"
        billing_test = self.root / "tests" / "billing_test.py"
        refunds = self.root / "src" / "billing" / "refunds.py"
        # The approved specs, validated: nothing is left.
        self.cli(0, "validate")
        self.cli(0, "validate", "--list")
        # The results are in refs/probata/ledger: the work tree has nothing to commit.
        self.assertEqual(self.status(), "")
        # Proposal: its difference with the approved specs and what it reopens.
        shutil.copy(self.root / "proposal" / "billing.feature", self.root / "specs" / "billing" / "billing.feature")
        graph = json.loads(self.cli(0, "graph", "--against", "HEAD", stdout=True))
        changed = sorted((r["ref"], r["change"]) for r in graph["rules"] if r["change"] != "unchanged")
        self.assertEqual(changed, [("billing/refund-what-is-left", "changed"), ("billing/refunds-name-their-reason", "new")])
        # Approval: the proposal is committed as the approved specs.
        self.git("add", "specs")
        self.commit("approve the proposal")
        # Delivery is blocked: the new rule has no test, and the tests have not run at this content.
        listed = sorted((s, k, st) for k, s, _, st in self.items())
        self.assertIn(("billing/refunds-name-their-reason", "untested", "missing"), listed)
        self.assertIn(("complete", "run", "missing"), listed)
        self.cli(1, "validate", "--list")
        # The work on the new rule: code and a marked test, then a run.
        with refunds.open("a") as f:
            f.write("\n\ndef record_with_reason(ledger, order, amount, reason):\n"
                    "    ledger.append((order, amount, reason))\n    return ledger\n")
        with billing_test.open("a") as f:
            f.write("\n\n# spe" "c: billing/refunds-name-their-reason\n"
                    "def test_a_refund_names_its_reason():\n"
                    "    from src.billing.refunds import record_with_reason\n"
                    "    assert record_with_reason([], 'order-1', 5, 'damaged') == [('order-1', 5, 'damaged')]\n")
        self.cli(0, "validate")
        self.assertEqual(self.items(), [])
        # A review on demand: the changed rule's test checks the amount, not where it goes, so a
        # refund paid back to the card would pass it. The review says unmet and records nothing.
        review("billing/refunds-name-their-reason", "met", "Recording the refund without why")
        card = "Paying what is left back to the card that paid instead of the shop balance"
        review(refund, "unmet", card, ("--reasoning", "The test checks only the amount: a refund to the card passes it"))
        # The destination, first paid to the card: a test that expects the shop balance fails it.
        with refunds.open("a") as f:
            f.write("\n\ndef refund_what_is_left(paid, refunded, card):\n"
                    "    return {'to': card, 'amount': what_is_left(paid, refunded)}\n")
        with billing_test.open("a") as f:
            f.write("\n\n# spe" "c: billing/refund-what-is-left\n"
                    "def test_what_is_left_goes_to_the_shop_balance_not_the_card():\n"
                    "    from src.billing.refunds import refund_what_is_left\n"
                    "    paid = refund_what_is_left(30, 10, card='card-1')\n"
                    "    assert paid['to'] != 'card-1'\n"
                    "    assert paid == {'to': 'shop balance', 'amount': 20}\n")
        out = self.cli(1, "validate", stdout=True)
        self.assertIn((refund, "unmet"), self.unit_checks())
        line = next(l for l in out.splitlines() if l.startswith(f"\u2717 {refund}[bazel]"))
        self.assertIn("//tests:billing_test", line)
        # Paid to the shop balance, the test passes, and the review names the card case it rules out.
        refunds.write_text(refunds.read_text().replace("'to': card", "'to': 'shop balance'"))
        self.cli(0, "validate")
        self.assertEqual(self.items(), [])
        review(refund, "met", card)
        self.cli(0, "validate", "--list")
        # A plain validate and --all agree: nothing is left to run, and running everything again
        # changes nothing.
        self.runs()
        self.cli(0, "validate")
        self.assertEqual(self.runs(), [])
        self.cli(0, "validate", "--all")
        self.assertEqual(self.runs(), ["//tests:billing_test", "//tests:refunds_test", "//tests:shipping_test"])
        self.assertEqual(self.items(), [])
        # Delivery is allowed: validate finds nothing left, and the work is committed without any
        # ledger file: the results stay valid in the commit.
        self.cli(0, "validate", "--list")
        self.git("add", ".")
        self.commit("deliver")
        self.assertNotIn(".probata", self.status())
        self.cli(0, "validate", "--list")

    def status(self):
        return subprocess.run(["git", "status", "--porcelain"], cwd=self.root, check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, message):
        self.git("-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-qm", message)


unittest.main(argv=["corpus"], verbosity=2)
PY
