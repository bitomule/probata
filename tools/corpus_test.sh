#!/usr/bin/env bash
# spec: library/a-synthetic-corpus-holds-the-hard-cases-of-a-migration/each-hard-case-gives-what-the-readme-says [cli]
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

    def checks_of(self, subject):
        return [(m, s) for k, sub, m, s in self.items() if k == "test" and sub == subject]

    def unit_checks(self):
        return [(sub, s) for k, sub, m, s in self.items() if k == "test" and m == "unit"]

    def test_titles_that_collide_across_files_are_two_rules(self):
        self.assertEqual(self.checks_of("billing/refunds-are-recorded"), [("unit", "missing")])
        self.assertEqual(self.checks_of("shipping/refunds-are-recorded"), [("integration", "missing")])

    def test_a_rule_on_a_superseded_adr_is_a_warning_naming_its_successor(self):
        out = self.cli(0, "check")
        self.assertIn("W110", out)
        self.assertIn("billing/refund-to-balance", out)
        self.assertNotIn("error[", out)
        self.assertEqual(out.count("warning["), 1, out)

    def test_the_global_suite_runs_with_the_marks_and_shared_targets_run_once(self):
        # Every check passes; the adequate reviews are left, so validate still exits 1.
        self.cli(1, "validate")
        self.assertEqual(self.runs(), ["//tests:billing_test", "//tests:refunds_test",
                                       "//tests:shipping_test", "//tests:smoke_test"])
        self.assertEqual([i for i in self.items() if i[0] == "test"], [])

    def test_a_failing_test_of_the_suite_alone_credits_no_check_of_its_method(self):
        self.cli(1, "validate", env={"FAIL": "//tests:smoke_test"})
        open_tests = sorted((s, m) for k, s, m, _ in self.items() if k == "test")
        self.assertEqual(open_tests, [("billing/refund-what-is-left", "unit"), ("billing/refunds-are-recorded", "unit")])

    def test_a_judgment_stays_valid_until_what_it_read_changes(self):
        self.cli(1, "validate")
        for rule, wrong in [("billing/refund-what-is-left", "Paying the whole amount again"),
                            ("billing/refunds-are-recorded", "Recording the refund without its order")]:
            self.cli(0, "judge", rule, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", wrong)
        refunds = self.root / "tests" / "refunds_test.py"
        refunds.write_text(refunds.read_text().replace('"order-1", 20', '"order-2", 20'))
        self.cli(1, "validate")
        adequate = sorted((s, st) for k, s, _, st in self.items() if k == "adequate")
        self.assertEqual(adequate, [("billing/refunds-are-recorded", "stale"),
                                    ("shipping/parcels-are-weighed", "missing"),
                                    ("shipping/refunds-are-recorded", "missing")])

    def test_an_open_proposal_reads_against_the_approved_specs(self):
        shutil.copy(self.root / "proposal" / "billing.probata", self.root / "specs" / "billing.probata")
        graph = json.loads(self.cli(0, "graph", "--against", "HEAD", stdout=True))
        changes = {r["ref"]: r["change"] for r in graph["rules"]}
        self.assertEqual(changes["billing/refund-what-is-left"], "changed")
        self.assertEqual(changes["billing/refunds-name-their-reason"], "new")
        self.assertEqual(changes["shipping/refunds-are-recorded"], "unchanged")
        self.assertIn("tests/billing_test.py", graph["against"]["reopens"]["tests"])

    # spec: library/a-synthetic-corpus-holds-the-hard-cases-of-a-migration/walk-a-change-end-to-end [cli]
    def test_a_change_walks_from_proposal_to_delivery(self):
        wrongs = dict(WRONG)

        def judge_all():
            for rule, wrong in wrongs.items():
                self.cli(0, "judge", rule, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", wrong)

        def adequate(rule):
            return [st for k, s, _, st in self.items() if k == "adequate" and s == rule]

        refund = "billing/refund-what-is-left"
        billing_test = self.root / "tests" / "billing_test.py"
        refunds = self.root / "src" / "billing" / "refunds.py"
        # The approved specs, validated: nothing is left.
        self.cli(1, "validate")
        judge_all()
        self.cli(0, "validate", "--list")
        self.git("add", ".")
        self.commit("validated")
        # Proposal: its difference with the approved specs and what it reopens.
        shutil.copy(self.root / "proposal" / "billing.probata", self.root / "specs" / "billing.probata")
        graph = json.loads(self.cli(0, "graph", "--against", "HEAD", stdout=True))
        changed = sorted((r["ref"], r["change"]) for r in graph["rules"] if r["change"] != "unchanged")
        self.assertEqual(changed, [("billing/refund-what-is-left", "changed"), ("billing/refunds-name-their-reason", "new")])
        # Approval: the proposal is committed as the approved specs.
        self.git("add", "specs")
        self.commit("approve the proposal")
        # Delivery is blocked: the new rule has no test and the changed one is open again.
        listed = sorted((s, k, st) for k, s, _, st in self.items())
        self.assertIn(("billing/refunds-name-their-reason", "untested", "missing"), listed)
        self.assertIn(("billing/refund-what-is-left", "test", "stale"), listed)
        self.cli(1, "validate", "--list")
        # The work on the new rule: code and a marked test, then a run.
        with refunds.open("a") as f:
            f.write("\n\ndef record_with_reason(ledger, order, amount, reason):\n"
                    "    ledger.append((order, amount, reason))\n    return ledger\n")
        with billing_test.open("a") as f:
            f.write("\n\n# spe" "c: billing/refunds-name-their-reason [unit]\n"
                    "def test_a_refund_names_its_reason():\n"
                    "    from src.billing.refunds import record_with_reason\n"
                    "    assert record_with_reason([], 'order-1', 5, 'damaged') == [('order-1', 5, 'damaged')]\n")
        self.cli(1, "validate")
        self.assertEqual([i for i in self.items() if i[0] in ("test", "untested")], [])
        # The review: the changed rule's test checks the amount, not where it goes, so a refund
        # paid back to the card would pass it. It is unmet and delivery stays blocked.
        wrongs["billing/refunds-name-their-reason"] = "Recording the refund without why"
        for rule, wrong in wrongs.items():
            if rule != refund:
                self.cli(0, "judge", rule, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", wrong)
        card = "Paying what is left back to the card that paid instead of the shop balance"
        self.cli(0, "judge", refund, "unmet", "--kind", "adequate", "--nearest-wrong", card,
                 "--reasoning", "The test checks only the amount: a refund to the card passes it")
        self.assertEqual(adequate(refund), ["unmet"])
        self.cli(1, "validate", "--list")
        # The destination, first paid to the card: a test that expects the shop balance fails it.
        with refunds.open("a") as f:
            f.write("\n\ndef refund_what_is_left(paid, refunded, card):\n"
                    "    return {'to': card, 'amount': what_is_left(paid, refunded)}\n")
        with billing_test.open("a") as f:
            f.write("\n\n# spe" "c: billing/refund-what-is-left [unit]\n"
                    "def test_what_is_left_goes_to_the_shop_balance_not_the_card():\n"
                    "    from src.billing.refunds import refund_what_is_left\n"
                    "    paid = refund_what_is_left(30, 10, card='card-1')\n"
                    "    assert paid['to'] != 'card-1'\n"
                    "    assert paid == {'to': 'shop balance', 'amount': 20}\n")
        out = self.cli(1, "validate", stdout=True)
        self.assertIn((refund, "unmet"), self.unit_checks())
        line = next(l for l in out.splitlines() if l.startswith(f"\u2717 {refund}[unit]"))
        self.assertIn("//tests:billing_test", line)
        # Paid to the shop balance, the test passes, and the review names the card case it rules out.
        refunds.write_text(refunds.read_text().replace("'to': card", "'to': 'shop balance'"))
        self.cli(1, "validate")
        self.assertEqual([i for i in self.items() if i[0] in ("test", "untested")], [])
        self.assertEqual(adequate(refund), ["stale"])
        wrongs[refund] = card
        judge_all()
        self.cli(0, "validate", "--list")
        # A plain validate and --all agree: nothing is left to run, and running everything again
        # changes nothing.
        self.runs()
        self.cli(0, "validate")
        self.assertEqual(self.runs(), [])
        self.cli(0, "validate", "--all")
        self.assertEqual(self.runs(), ["//tests:billing_test", "//tests:refunds_test",
                                       "//tests:shipping_test", "//tests:smoke_test"])
        # Delivery is allowed: validate finds nothing left and the ledger is committed with the work.
        self.cli(0, "validate", "--list")
        self.git("add", ".")
        self.commit("deliver")
        self.cli(0, "validate", "--list")

    # spec: library/a-synthetic-corpus-holds-the-hard-cases-of-a-migration/a-change-only-the-suite-reads-is-found-incrementally [cli]
    def test_a_change_only_the_suite_reads_fails_its_checks_incrementally(self):
        self.cli(1, "validate")
        for rule, wrong in WRONG.items():
            self.cli(0, "judge", rule, "met", "--kind", "adequate", *REASONING, "--nearest-wrong", wrong)
        self.cli(0, "validate", "--list")
        self.runs()
        parcels = self.root / "src" / "shipping" / "parcels.py"
        parcels.write_text(parcels.read_text().replace("return 4 if", "return 5 if"))
        shipping = self.root / "tests" / "shipping_test.py"
        shipping.write_text(shipping.read_text().replace("price(1) == 4", "price(1) == 5"))
        both = ["billing/refund-what-is-left", "billing/refunds-are-recorded"]
        self.assertEqual(self.unit_checks(), [(rule, "stale") for rule in both])
        self.assertIn("changed suite src/shipping/parcels.py", self.cli(1, "validate", "--list", "--why"))
        out = self.cli(1, "validate", stdout=True)
        self.assertIn("//tests:smoke_test", self.runs(), "a plain validate runs the suite again")
        self.assertEqual(self.unit_checks(), [(rule, "unmet") for rule in both])
        for rule in both:
            line = next(l for l in out.splitlines() if l.startswith(f"\u2717 {rule}[unit]"))
            self.assertIn("//tests:smoke_test", line)
        self.cli(1, "validate", "--all")
        self.assertEqual(self.unit_checks(), [(rule, "unmet") for rule in both], "--all agrees")

    def commit(self, message):
        self.git("-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-qm", message)


unittest.main(argv=["corpus"], verbosity=2)
PY
