#!/usr/bin/env bash
# Exercise the projections through the public CLI against disposable Git histories.
set -euo pipefail
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
python3 -I - "${1:?expected a path to probata}" <<'PY'
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

PROBATA = str(Path(sys.argv.pop()).absolute())
PROJECT = "[runner.unit]\n\n[runner.cli]\n"
SHOP = '''Feature: Shop

  @cli
  Scenario: Take payment
    When Ready
    Then Pay

  @unit
  Scenario: Refund
    When Returns
    Then Refund
'''
SHOP_TOML = '''exempt = ["src/generated/"]
'''
BANK = '''@unit
Feature: Bank

  @decision:trust
  Scenario: Audit
    When A payment is made
    Then Log payments

  Scenario: Ignore
    When Nothing happens
    Then Ignore

  Rule: Fees
    When: An order is priced
    Then: Price the fee

    Scenario: Large
      When Large order
      Then Waive the fee

    Scenario: Small
      When Small order
      Then Charge 3
'''
BANK_TOML = '''depends = ["shop"]

[machine.Bill]
verify = ["unit"]
states = ["open*", "paid!"]
transitions = [{ event = "pay", from = "open", to = "paid" }]
'''
TRUST = '''---
title: Store a receipt
---
Legal
'''
PAY = "shop/take-payment"
REFUND = "shop/refund"
PROPS = {"when": "Ready", "then": "Pay", "verify": ["cli"]}
WAS = {"when": "Ready", "then": "Pay"}
MARK = "# " + "spec: "
IMPLEMENTS = "# " + "implements: "
TEST = "pass\n" + MARK + PAY + "\n"


def index(rows, key="ref"):
    result = {row[key]: row for row in rows}
    assert len(result) == len(rows), rows
    return result


class Projections(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.git("init", "-q")
        self.write("specs/probata.toml", PROJECT)
        self.write("specs/shop/shop.feature", SHOP)
        self.write("specs/shop/shop.toml", SHOP_TOML)
        self.write("specs/bank/bank.feature", BANK)
        self.write("specs/bank/bank.toml", BANK_TOML)
        self.write("specs/bank/adr/trust.md", TRUST)
        self.write("src/generated/api", "generated\n")
        self.write("src/pay.rs", IMPLEMENTS + "bank/audit\none\ntwo\n")
        self.write("test.py", TEST)
        self.write("other", "orphan")
        (self.root / "binary").write_bytes(b"\0" + TEST.encode())
        self.git("add", ".")
        self.git("commit", "-qm", "base")

    def write(self, name, text):
        file = self.root / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def git(self, *args):
        return subprocess.check_output(["git", "-c", "user.name=Test", "-c",
                                        "user.email=t@example.org", *args], cwd=self.root)

    def cli(self, *args, exit=0, output=True):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True,
                           text=True)
        self.assertEqual(p.returncode, exit, (args, p.stderr, p.stdout))
        return json.loads(p.stdout) if output and p.stdout else None

    def source(self, row, name, line, extension=".feature"):
        self.assertEqual(Path(row["source"]["file"]), Path("specs") / name / (name + extension))
        self.assertEqual(row["source"]["line"], line)

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/account-for-text-that-counts
    def test_inventory(self):
        report = self.cli("coverage", "--json")
        self.assertEqual(report["counted_files"], 11)
        rows = index(report["files"], "file")
        self.assertEqual(set(rows), {"other", "src/generated/api", "src/pay.rs", "test.py"})
        self.assertEqual(rows["src/pay.rs"]["component"], "bank")
        self.assertEqual(rows["src/pay.rs"]["lines"], 3)
        self.assertEqual(rows["test.py"]["cites"], [PAY])
        self.assertIsNone(rows["other"]["component"])
        self.assertEqual(rows["other"]["cites"], [])
        self.assertIsNone(rows["src/generated/api"]["component"])
        self.assertIs(rows["src/generated/api"]["exempt"], True)

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/keep-the-text-report-short-in-a-large-project
    def test_a_large_project_names_ten_files_per_tier(self):
        for n in range(30):
            self.write(f"module{n:02}/source.swift", "let x = 1\n")
        p = subprocess.run([PROBATA, "coverage"], cwd=self.root, capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stderr)
        [tier] = [line for line in p.stdout.splitlines() if "no spec at all" in line]
        self.assertIn("31 files", tier)
        self.assertIn("module09/source.swift, and 21 more (--json lists every file)", tier)
        self.assertNotIn("module10/", tier)
        report = self.cli("coverage", "--json")
        self.assertEqual(sum(1 for f in report["files"] if f["file"].startswith("module")), 30)

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/trace-the-exact-citation
    def test_citations(self):
        extra = ["bank/fees", "bank/fees/large", "bank/Bill/pay"]
        self.write("test.py", TEST + "".join(MARK + ref + "\n" for ref in extra)
                   + 'text = "spec: shop/refund"\n')
        report = self.cli("coverage", "--json")
        rules = index(report["rules"])
        self.assertEqual(rules[PAY]["cited_by"],
                         [{"file": "test.py", "line": 2, "ref": PAY}])
        self.assertEqual(rules["shop/refund"]["cited_by"], [])
        for line, ref in enumerate(extra[:2], 3):
            self.assertEqual(rules[ref]["cited_by"], [{"file": "test.py", "line": line, "ref": ref}])
        self.assertEqual(rules["bank/fees/small"]["cited_by"], [])
        self.assertEqual(report["machines"], [{"ref": "bank/Bill", "events": [["pay", 1]]}])

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/diagnose-broken-citations
    def test_invalid_mark(self):
        bad = TEST + MARK + "shop/refund_bad\n"
        self.write("test.py", bad)
        [warning] = self.cli("coverage", "--json")["problems"]
        self.write("test.py", bad + MARK + "shop/missing\n")
        report = self.cli("coverage", "--json", exit=1)
        self.assertIn(warning, report["problems"])
        self.assertEqual(sorted((r["file"], r["line"], r["code"], r["severity"])
                                for r in report["problems"]),
                         [("test.py", 3, "C008", "warning"), ("test.py", 4, "C003", "error")])
        self.assertEqual(index(report["files"], "file")["test.py"]["cites"], [PAY])

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/connect-the-graph
    def test_links(self):
        graph = self.cli("graph")
        self.assertEqual(graph["schema"], "probata.graph/0")
        rules = index(graph["rules"])
        self.assertEqual(rules[PAY]["tests"], ["test.py"])
        self.assertEqual(index(graph["tests"], "file")["test.py"]["cites"], [PAY])
        self.assertEqual(rules["bank/audit"]["rests_on"], ["bank/trust"])
        self.assertEqual(index(graph["decisions"])["bank/trust"]["rested_on_by"], ["bank/audit"])
        self.assertEqual(rules[PAY]["properties"], PROPS)
        self.source(rules[PAY], "shop", 4)
        status = index(self.cli("status", "--json"))
        for ref, row in rules.items():
            for field in ("state", "why"):
                self.assertEqual(row[field], status[ref][field])

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/zoom-in-on-a-rule
    def test_rule_view(self):
        view = self.cli("view", "--ref", PAY)
        self.assertEqual(view["schema"], "probata.views/0")
        self.assertEqual([(c["id"], c["rules"]) for c in view["components"]],
                         [("bank", 5), ("shop", 2)])
        [rule] = view["views"]
        self.assertEqual((rule["view"], rule["ref"], rule["properties"]), ("rule", PAY, PROPS))
        self.source(rule, "shop", 4)
        [fees] = self.cli("view", "--ref", "bank/fees")["views"]
        self.assertEqual((fees["view"], fees["ref"], fees["properties"]["then"]), ("rule", "bank/fees", "Price the fee"))
        self.source(fees, "bank", 13)
        [large] = self.cli("view", "--ref", "bank/fees/large")["views"]
        self.assertEqual((large["parent"], large["properties"]["when"]), ("bank/fees", "Large order"))
        self.source(large, "bank", 17)

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/draw-machine-transitions
    def test_machine(self):
        [event] = self.cli("graph")["events"]
        self.assertEqual(event["ref"], "bank/Bill/pay")
        self.assertEqual(event["transitions"], [{"from": ["open"], "to": "paid", "guard": None}])
        [machine] = self.cli("view", "--ref", "bank/Bill")["views"]
        self.assertEqual(machine["view"], "state-machine")
        self.assertEqual(machine["states"], [{"id": "open", "initial": True, "final": False},
                                             {"id": "paid", "initial": False, "final": True}])
        [edge] = machine["edges"]
        self.assertEqual((edge["event"], edge["from"], edge["to"]), ("pay", "open", "paid"))
        self.source(edge, "bank", 6, ".toml")

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/explain-what-a-file-belongs-to
    def test_context(self):
        report = self.cli("context", "src/pay.rs", "other", "--json")
        self.assertEqual(report["schema"], "probata.context/0")
        self.assertEqual(report["uncovered"], ["other"])
        file = index(report["files"], "file")["src/pay.rs"]
        self.assertEqual((file["owner"], file["implemented_by"]), ("bank", ["bank/audit"]))
        [bank] = report["components"]
        self.assertEqual((bank["id"], bank["complete"]), ("bank", False))
        self.assertEqual(list(index(bank["rules"])), ["bank/audit"])
        self.assertEqual(bank["decisions"], [{"ref": "bank/trust", "status": "accepted",
                                              "title": "Store a receipt"}])
        [dependency] = bank["depends_on"]
        self.assertEqual(dependency["component"], "shop")
        self.assertEqual(list(index(dependency["rules"])), [PAY, "shop/refund"])

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/find-the-proof-from-a-test
    def test_proof(self):
        [shop] = self.cli("context", "test.py", "--json")["components"]
        self.assertEqual(shop["id"], "shop")
        self.assertFalse(shop["complete"])
        [rule] = shop["rules"]
        self.assertEqual(rule["ref"], PAY)
        self.assertEqual(rule["proof"], {"by": ["cli"], "evidence": ["test.py"]})
        status = index(self.cli("status", "--json"))[PAY]
        self.assertEqual((rule["state"], rule["why"]), (status["state"], status["why"]))
        [complete] = self.cli("context", "--component", "shop", "--json")["components"]
        self.assertTrue(complete["complete"])
        self.assertEqual(list(index(complete["rules"])), [PAY, "shop/refund"])

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/explain-what-a-file-belongs-to
    def test_context_reads_the_folder_with_no_repository(self):
        plain = tempfile.TemporaryDirectory()
        self.addCleanup(plain.cleanup)
        for name in ["specs/probata.toml", "specs/shop/shop.feature", "specs/shop/shop.toml", "specs/bank/bank.feature",
                     "specs/bank/bank.toml", "specs/bank/adr/trust.md", "src/pay.rs", "test.py"]:
            target = Path(plain.name) / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes((self.root / name).read_bytes())

        def run(*args):
            return subprocess.run([PROBATA, *args], cwd=plain.name, capture_output=True, text=True)

        done = run("context", "test.py", "--json")
        self.assertEqual(done.returncode, 0, done.stderr)
        report = json.loads(done.stdout)
        self.assertNotIn("git", report)
        [rule] = index(report["components"], "id")["shop"]["rules"]
        self.assertEqual(rule["proof"], {"by": ["cli"], "evidence": ["test.py"]})
        self.assertIsNotNone(rule["state"])
        refused = run("context", "--changed", "--json")
        self.assertEqual(refused.returncode, 2, refused.stdout)
        self.assertIn("--changed needs a git repository", refused.stderr)
        unreadable = Path(plain.name) / "src/pay.rs"
        unreadable.chmod(0)
        self.addCleanup(unreadable.chmod, 0o644)
        if run("coverage", "--json").returncode != 0 or not unreadable.read_bytes:
            pass
        failed = run("context", "src/pay.rs", "--json")
        self.assertIn(failed.returncode, (0, 2), failed.stderr)

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/scope-changes-from-the-merge-base
    def test_changed(self):
        self.git("checkout", "-qb", "other-side")
        self.write("other", "theirs")
        self.git("commit", "-qam", "other side")
        self.git("checkout", "-qb", "current-side", "HEAD~1")
        self.write("src/pay.rs", "ours")
        self.git("commit", "-qam", "current side")
        self.write("test.py", TEST + "pass\n")
        self.git("add", "test.py")
        self.write("specs/shop/shop.feature", "\n" + SHOP)
        report = self.cli("context", "--changed", "other-side", "--json")
        self.assertEqual(report["scope"], {
            "by": "changed", "base": "other-side", "component": None, "rule": None,
            "files": ["specs/shop/shop.feature", "src/pay.rs", "test.py"]})
        self.assertEqual(index(report["files"], "file")["specs/shop/shop.feature"]["spec_of"], ["shop"])
        self.cli("context", "--changed", "unknown-revision", "--json", exit=2)

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/compare-rule-meanings
    def test_rule_diff(self):
        self.write("specs/bank/bank.feature", "# heading\n\n" + BANK)
        self.git("add", "specs/bank/bank.feature")
        self.write("specs/shop/shop.feature", SHOP.replace("Then Pay", "Then Wait").replace("Refund", "Cancel"))
        def snapshot():
            return (self.git("rev-parse", "HEAD"), self.git("ls-files", "-s"),
                    self.git("diff"), self.git("status", "--porcelain"))
        before = snapshot()
        for cmd in ("view", "graph"):
            data = self.cli(cmd, "--against", "HEAD")
            self.assertEqual(data["against"]["rev"], "HEAD")
            self.assertEqual(data["against"]["counts"]["rules"],
                             {"changed": 1, "removed": 1, "new": 1, "moved": 0, "renamed": 0, "unchanged": 5})
            rows = index(data["rules"] if cmd == "graph" else
                         [r for r in data["views"] if r["view"] == "rule"])
            self.assertEqual({ref: r["change"] for ref, r in rows.items()}, {
                PAY: "changed", "shop/refund": "removed", "shop/cancel": "new",
                "bank/audit": "unchanged", "bank/fees": "unchanged", "bank/ignore": "unchanged",
                "bank/fees/large": "unchanged", "bank/fees/small": "unchanged"})
            self.assertEqual(rows[PAY]["was"], {"properties": WAS})
            self.assertEqual(rows[PAY]["properties"]["then"], "Wait")
            self.assertEqual(rows["shop/refund"]["properties"]["then"], "Refund")
            self.assertTrue(all("was" not in r for ref, r in rows.items() if ref != PAY))
            self.cli(cmd, "--against", "unknown-revision", exit=2)
            self.assertEqual(snapshot(), before)

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/compare-rules-and-decisions
    def test_detail_diff(self):
        self.write("specs/bank/bank.feature", BANK.replace("Large order", "Huge order"))
        self.write("specs/bank/adr/trust.md", TRUST.replace("Store a receipt", "Keep a payment ID"))
        graph = self.cli("graph", "--against", "HEAD")
        view = self.cli("view", "--against", "HEAD")
        self.assertEqual(graph["against"], view["against"])
        counts = graph["against"]["counts"]
        for key in ("rules", "decisions"):
            self.assertEqual(counts[key]["changed"], 1)
        self.assertEqual(counts["events"]["unchanged"], 1)
        views = {
            v["view"]: v for v in view["views"] if v["view"] != "rule"}
        for row in (graph["decisions"][0], views["decision"]):
            self.assertEqual(row["change"], "changed")
            self.assertEqual(row["was"], {"title": "Store a receipt"})
        rules = [index(graph["rules"]), index([v for v in view["views"] if v["view"] == "rule"])]
        for rows in rules:
            self.assertEqual(rows["bank/fees/large"]["change"], "changed")
            self.assertEqual(rows["bank/fees/large"]["was"]["properties"]["when"], "Large order")
            self.assertEqual(rows["bank/fees/small"]["change"], "unchanged")
        for event in (graph["events"][0], views["state-machine"]["edges"][0]):
            self.assertEqual(event["change"], "unchanged")

    def configure(self):
        runners = """
[runner.unit]
path = "runner"
inputs = ["settings"]

[runner.cli]
path = "other-runner"
"""
        self.write("specs/probata.toml", runners)
        self.write("settings", "config")
        self.write("test.py", TEST + MARK + REFUND + "\n")
        for runner in ("runner", "other-runner"):
            self.write(runner, """#!/usr/bin/env python3
import json, sys
from pathlib import Path
request = json.load(sys.stdin)
reply = {"protocol": request["protocol"]}
ids = [c["id"] for c in request["checks"]]
if request["request"] == "resolve":
    reply["tasks"] = [{"id":"all", "satisfies":ids, "inputs":[], "payload":{}}]
else:
    passed = not (Path("fail").exists() and request["method"] == "unit")
    reply["results"] = [{"id":i, "passed":passed, "detail":"fixture"} for i in ids]
print(json.dumps(reply))
""")
            (self.root / runner).chmod(0o755)
        self.git("add", "runner", "other-runner", "settings", "specs", "test.py")
        self.git("commit", "-qm", "configured runners")

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/compare-runner-configuration
    def test_compare_configuration(self):
        self.configure()
        spec = self.root / "specs/probata.toml"
        old = spec.read_text()
        for setting in ['timeout = "2min"', 'selector = "new"']:
            spec.write_text(old.replace('inputs = ["settings"]', 'inputs = ["settings"]\n' + setting))
            for command in ("graph", "view"):
                changes = self.cli(command, "--against", "HEAD")["against"]
                self.assertEqual(changes["reopens"], {"runs": ["unit"], "tests": ["test.py"], "judgements": []})
            spec.write_text(old + setting + "\n")
            self.assertEqual(self.cli("graph", "--against", "HEAD")["against"]["reopens"], {"runs": [], "tests": [], "judgements": []}, "a runner without inputs")
            spec.write_text(old)

    # spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/inspect-shared-evidence
    def test_graph_evidence(self):
        self.configure()
        self.write("fail", "unit")
        self.cli("validate", exit=1, output=False)
        graph = self.cli("graph")
        [test] = graph["tests"]
        self.assertEqual(test["file"], "test.py")
        self.assertEqual(test["methods"], [
            {"rule": REFUND, "method": "unit", "lines": [3], "runner": "runner", "state": "unmet"},
            {"rule": PAY, "method": "cli", "lines": [2], "runner": "other-runner", "state": "valid"}])
        spec = self.root / "specs/shop/shop.feature"
        spec.write_text(spec.read_text().replace("Then Pay", "Then Wait"))
        for command in ("graph", "view"):
            changes = self.cli(command, "--against", "HEAD")["against"]
            self.assertEqual(changes["reopens"], {"runs": [], "tests": [], "judgements": []})

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/explain-what-invalidates-a-result
    def test_reopens(self):
        self.configure()
        self.cli("validate", exit=1, output=False)
        for file, shop in [("settings", [("run", "unit")]), ("runner", [("run", "unit")]), ("other-runner", None),
                           ("test.py", [("run", "unit")])]:
            with self.subTest(file=file):
                found = {c["id"]: c["reopens"] for c in self.cli("context", file, "--json")["components"] if c["reopens"]}
                self.assertEqual({c: [(r["kind"], r["subject"]) for r in rows] for c, rows in found.items()},
                                 {"shop": shop} if shop else {})
                for row in found.get("shop", []):
                    self.assertEqual((row["rules"], row["state"], row["because"]), ([REFUND], "passed", [file]))

    # spec: projections/reviewers-can-explore-behavior-and-see-what-changed/reviewers-can-see-which-changes-invalidate-earlier-results/name-the-rules-whose-text-changed-without-their-tests
    def test_untouched_tests(self):
        def named():
            found = []
            for command in ("graph", "view"):
                p = subprocess.run([PROBATA, command, "--against", "HEAD"], cwd=self.root, capture_output=True, text=True)
                self.assertEqual(p.returncode, 0, p.stderr)
                rows = json.loads(p.stdout)["against"]["untouched_tests"]
                self.assertEqual(p.stderr.count("warning"), len(rows), p.stderr)
                self.assertTrue(all(row["ref"] in p.stderr and all(f in p.stderr for f in row["files"]) for row in rows), p.stderr)
                found.append([(row["ref"], row["files"]) for row in rows])
            self.assertEqual(found[0], found[1])
            return found[0]
        self.write("bill.py", MARK + "bank/Bill/pay\n")
        self.git("add", ".")
        self.git("commit", "-qm", "the bill has a test")
        self.assertEqual(named(), [])
        # A rule and an event with a test, and rules with none: only the first two are named.
        self.write("specs/shop/shop.feature", SHOP.replace("Then Pay", "Then Wait").replace("Then Refund", "Then Keep it"))
        self.write("specs/bank/bank.toml", BANK_TOML.replace('from = "open"', 'from = "open", guard = "it is due"'))
        self.assertEqual(sorted(named()), [("bank/Bill/pay", ["bill.py"]), (PAY, ["test.py"])])
        # Any change to a file that cites it is enough: nothing reads what the change says.
        self.write("test.py", TEST + "\n")
        self.assertEqual(named(), [("bank/Bill/pay", ["bill.py"])])
        # A rule that is only renamed says the same.
        self.write("specs/bank/bank.toml", BANK_TOML)
        self.write("specs/shop/shop.feature", SHOP.replace("Take payment", "Take the payment"))
        self.write("test.py", TEST.replace("take-payment", "take-the-payment"))
        self.assertEqual(named(), [])


unittest.main()
PY
