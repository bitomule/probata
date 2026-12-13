#!/usr/bin/env bash
# Exercise the projections through the public CLI against disposable Git histories.
set -euo pipefail
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
python3 -I - "${1:?expected a path to probata}" <<'PY'
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

PROBATA = str(Path(sys.argv.pop()).absolute())
SHOP = '''component shop {
  owns "src/"
  owns not "src/generated/"
  exempt "src/generated/" because "generated"
}
method unit;
method cli;

rule "Take payment" {
  when: "Ready"
  then: "Pay"
  verify: [unit, cli]
}
rule "Refund" {
  when: "Returns"
  then: "Refund"
  verify: [unit]
}
'''
BANK = '''component bank;
depends on shop;
rule audit {
  rests on trust;
  watches src/pay.rs;
  does "Log payments";
}
rule ignore {
  does "Ignore";
}
decision trust {
  status accepted;
  says "Store a receipt";
  because "Legal";
}
kind Action {
  charge;
  waive;
}
rule fees {
  does "Price the fee";
  decides Action;
  case large {
    when "Large order";
    waive;
  }
  case small {
    when "Small order";
    charge "3";
  }
  otherwise charge "5";
}
machine Bill {
  states open*, paid!;
  pay: open -> paid;
}
'''
PAY = "shop/take-payment"
PROPS = {"when": "Ready", "then": "Pay", "verify": ["unit", "cli"]}
MARK = "# " + "spec: "
TEST = "pass\n" + MARK + PAY + " [unit]\n"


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
        self.write("specs/shop.probata", SHOP)
        self.write("specs/bank.probata", BANK)
        self.write("src/generated/api", "generated\n")
        self.write("src/pay.rs", "one\ntwo\n")
        self.write("test.py", TEST)
        self.write("other", "orphan")
        (self.root / "binary").write_bytes(b"\0" + TEST.encode())
        self.git("add", ".")
        self.git("commit", "-qm", "base")
        self.write("untracked", TEST)

    def write(self, name, text):
        file = self.root / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def git(self, *args):
        return subprocess.check_output(["git", "-c", "user.name=Test", "-c",
                                        "user.email=t@example.org", *args], cwd=self.root)

    def cli(self, *args, exit=0, output=True):
        p = subprocess.run([PROBATA, *args], cwd=self.root, capture_output=True,
                           text=True, timeout=15)
        self.assertEqual(p.returncode, exit, (args, p.stderr, p.stdout))
        return json.loads(p.stdout) if output and p.stdout else None

    def source(self, row, name, line):
        self.assertEqual(Path(row["source"]["file"]), Path("specs") / (name + ".probata"))
        self.assertEqual(row["source"]["line"], line)

    # spec: projections/account-for-tracked-text [cli]
    def test_inventory(self):
        report = self.cli("coverage", "--json")
        self.assertEqual(report["versioned_files"], 7)
        rows = index(report["files"], "file")
        self.assertEqual(set(rows), {"other", "src/generated/api", "src/pay.rs", "test.py"})
        self.assertEqual(rows["src/pay.rs"]["component"], "shop")
        self.assertEqual(rows["src/pay.rs"]["lines"], 2)
        self.assertEqual(rows["test.py"]["cites"], [PAY])
        self.assertIsNone(rows["other"]["component"])
        self.assertEqual(rows["other"]["cites"], [])
        self.assertIsNone(rows["src/generated/api"]["component"])
        self.assertEqual(rows["src/generated/api"]["exempt"], "generated")

    # spec: projections/trace-the-exact-citation [cli]
    def test_citations(self):
        extra = ["bank/fees", "bank/fees/large", "bank/Bill/pay"]
        self.write("test.py", TEST + "".join(MARK + ref + "\n" for ref in extra)
                   + 'text = "spec: shop/refund [unit]"\n')
        report = self.cli("coverage", "--json")
        rules = index(report["rules"])
        self.assertEqual(rules[PAY]["cited_by"],
                         [{"method": "unit", "file": "test.py", "line": 2, "ref": PAY}])
        self.assertEqual(rules["shop/refund"]["cited_by"], [])
        self.assertEqual(rules["bank/fees"]["cited_by"],
                         [{"file": "test.py", "line": i, "ref": ref}
                          for i, ref in enumerate(extra[:2], 3)])
        self.assertEqual(rules["bank/fees"]["parts"], [["large", 1], ["small", 0]])
        self.assertEqual(report["machines"], [{"ref": "bank/Bill", "events": [["pay", 1]]}])

    # spec: projections/diagnose-broken-citations [cli]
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

    # spec: projections/connect-the-graph [cli]
    def test_links(self):
        graph = self.cli("graph")
        self.assertEqual(graph["schema"], "probata.graph/0")
        rules = index(graph["rules"])
        self.assertEqual(rules[PAY]["tests"], ["test.py"])
        self.assertEqual(index(graph["tests"], "file")["test.py"]["cites"], [PAY])
        self.assertEqual(rules["bank/audit"]["rests_on"], ["bank/trust"])
        self.assertEqual(index(graph["decisions"])["bank/trust"]["rested_on_by"], ["bank/audit"])
        self.assertEqual(rules[PAY]["properties"], PROPS)
        self.source(rules[PAY], "shop", 9)
        status = index(self.cli("status", "--json"))
        for ref, row in rules.items():
            for field in ("state", "why"):
                self.assertEqual(row[field], status[ref][field])

    # spec: projections/zoom-in-on-a-rule [cli]
    def test_rule_view(self):
        view = self.cli("view", "--ref", PAY)
        self.assertEqual(view["schema"], "probata.views/0")
        self.assertEqual([(c["id"], c["rules"]) for c in view["components"]],
                         [("bank", 3), ("shop", 2)])
        [rule] = view["views"]
        self.assertEqual((rule["view"], rule["ref"], rule["properties"]), ("rule", PAY, PROPS))
        self.source(rule, "shop", 9)
        rule, table = self.cli("view", "--ref", "bank/fees")["views"]
        self.assertEqual([rule["view"], table["view"]], ["rule", "decision-table"])
        self.assertEqual(rule["ref"], table["ref"])
        self.assertEqual(rule["ref"], "bank/fees")
        self.assertEqual(table["order"], "first-match")
        self.assertEqual([r["ref"] for r in table["rows"]], ["bank/fees/large", "bank/fees/small"])
        self.assertEqual([r["outcome"]["verb"] for r in table["rows"]], ["waive", "charge"])
        self.assertEqual(table["otherwise"], {"verb": "charge", "exact": "5"})
        self.source(table, "bank", 20)
        self.source(table["rows"][0], "bank", 23)
        self.source(table["rows"][1], "bank", 27)

    # spec: projections/draw-machine-transitions [cli]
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
        self.source(edge, "bank", 35)

    # spec: projections/explain-the-scope-of-a-file [cli]
    def test_context(self):
        report = self.cli("context", "src/pay.rs", "other", "--json")
        self.assertEqual(report["schema"], "probata.context/0")
        self.assertEqual(report["uncovered"], ["other"])
        file = index(report["files"], "file")["src/pay.rs"]
        self.assertEqual((file["owner"], file["watched_by"]), ("shop", ["bank/audit"]))
        bank, shop = report["components"]
        self.assertEqual((shop["id"], shop["complete"]), ("shop", True))
        self.assertEqual(list(index(shop["rules"])), [PAY, "shop/refund"])
        self.assertEqual((bank["id"], bank["complete"]), ("bank", False))
        self.assertEqual(list(index(bank["rules"])), ["bank/audit"])
        self.assertEqual(bank["decisions"], [{"ref": "bank/trust", "status": "accepted",
                                              "says": "Store a receipt"}])
        [dependency] = bank["depends_on"]
        self.assertEqual(dependency["component"], "shop")
        self.assertEqual(list(index(dependency["rules"])), [PAY, "shop/refund"])

    # spec: projections/find-the-proof-from-a-test [cli]
    def test_proof(self):
        [shop] = self.cli("context", "test.py", "--json")["components"]
        self.assertFalse(shop["complete"])
        [rule] = shop["rules"]
        self.assertEqual(rule["ref"], PAY)
        self.assertEqual(rule["proof"], {"by": ["unit", "cli"], "evidence": ["test.py"]})
        status = index(self.cli("status", "--json"))[PAY]
        self.assertEqual((rule["state"], rule["why"]), (status["state"], status["why"]))
        [complete] = self.cli("context", "--component", "shop", "--json")["components"]
        self.assertTrue(complete["complete"])
        self.assertEqual(list(index(complete["rules"])), [PAY, "shop/refund"])

    # spec: projections/scope-changes-from-the-merge-base [cli]
    def test_changed(self):
        self.git("checkout", "-qb", "other-side")
        self.write("other", "theirs")
        self.git("commit", "-qam", "other side")
        self.git("checkout", "-qb", "current-side", "HEAD~1")
        self.write("src/pay.rs", "ours")
        self.git("commit", "-qam", "current side")
        self.write("test.py", TEST + "pass\n")
        self.git("add", "test.py")
        self.write("specs/shop.probata", "\n" + SHOP)
        report = self.cli("context", "--changed", "other-side", "--json")
        self.assertEqual(report["scope"], {
            "by": "changed", "base": "other-side", "component": None,
            "files": ["specs/shop.probata", "src/pay.rs", "test.py"]})
        self.assertEqual(index(report["files"], "file")["specs/shop.probata"]["spec_of"], ["shop"])
        self.cli("context", "--changed", "unknown-revision", "--json", exit=2)

    # spec: projections/compare-rule-meanings [cli]
    def test_rule_diff(self):
        self.write("specs/bank.probata", "# heading\n\n" + BANK)
        self.git("add", "specs/bank.probata")
        self.write("specs/shop.probata", SHOP.replace('"Pay"', '"Wait"').replace("Refund", "Cancel"))
        def snapshot():
            return (self.git("rev-parse", "HEAD"), self.git("ls-files", "-s"),
                    self.git("diff"), self.git("status", "--porcelain"))
        before = snapshot()
        for cmd in ("view", "graph"):
            data = self.cli(cmd, "--against", "HEAD")
            self.assertEqual(data["against"]["rev"], "HEAD")
            self.assertEqual(data["against"]["counts"]["rules"],
                             {"changed": 1, "removed": 1, "new": 1, "unchanged": 3})
            rows = index(data["rules"] if cmd == "graph" else
                         [r for r in data["views"] if r["view"] == "rule"])
            self.assertEqual({ref: r["change"] for ref, r in rows.items()}, {
                PAY: "changed", "shop/refund": "removed", "shop/cancel": "new",
                "bank/audit": "unchanged", "bank/fees": "unchanged", "bank/ignore": "unchanged"})
            self.assertEqual(rows[PAY]["was"], {"props": [{"name": k, "value": v}
                                                          for k, v in PROPS.items()]})
            self.assertEqual(rows[PAY]["properties"]["then"], "Wait")
            self.assertEqual(rows["shop/refund"]["properties"]["then"], "Refund")
            self.assertTrue(all("was" not in r for ref, r in rows.items() if ref != PAY))
            self.cli(cmd, "--against", "unknown-revision", exit=2)
            self.assertEqual(snapshot(), before)

    # spec: projections/compare-parts-and-decisions [cli]
    def test_detail_diff(self):
        self.write("specs/bank.probata", BANK.replace("Large order", "Huge order")
                   .replace("Store a receipt", "Keep a payment ID"))
        graph = self.cli("graph", "--against", "HEAD")
        view = self.cli("view", "--against", "HEAD")
        self.assertEqual(graph["against"], view["against"])
        counts = graph["against"]["counts"]
        for key in ("parts", "decisions"):
            self.assertEqual(counts[key]["changed"], 1)
        self.assertEqual(counts["events"]["unchanged"], 1)
        views = {
            v["view"]: v for v in view["views"] if v["view"] != "rule"}
        for row in (graph["decisions"][0], views["decision"]):
            self.assertEqual(row["change"], "changed")
            self.assertEqual(row["was"], {"says": "Store a receipt"})
        for rows in (index(graph["rules"])["bank/fees"]["parts"], views["decision-table"]["rows"]):
            large, small = rows
            self.assertEqual(large["ref"], "bank/fees/large")
            self.assertEqual(large["change"], "changed")
            self.assertEqual(large["was"], {"trigger": {"kind": "when", "text": "Large order"}})
            self.assertEqual(small["change"], "unchanged")
        for event in (graph["events"][0], views["state-machine"]["edges"][0]):
            self.assertEqual(event["change"], "unchanged")

    def configure(self):
        runners = """runner unit "runner" {
  inputs: ["settings"]
}
runner cli "other-runner" {}
"""
        self.write("specs/shop.probata", SHOP + runners)
        self.write("settings", "config")
        self.write("test.py", TEST + MARK + PAY + " [cli]\n")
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
        self.git("commit", "-qm", "configured methods")

    # spec: projections/compare-runner-configuration [cli]
    def test_compare_configuration(self):
        self.configure()
        spec = self.root / "specs/shop.probata"
        old = spec.read_text()
        for setting, review in [('timeout: "2min"', False), ('selector: "new"', True)]:
            spec.write_text(old.replace('inputs: ["settings"]', 'inputs: ["settings"] '+setting))
            for command in ("graph", "view"):
                changes = self.cli(command, "--against", "HEAD")["against"]
                self.assertEqual(changes["reopens"], {"tests":["test.py"], "judgements":
                    [{"kind":"adequate", "ref":PAY}] if review else []})

    # spec: projections/inspect-shared-method-evidence [cli]
    def test_graph_methods(self):
        self.configure()
        self.write("fail", "unit")
        self.cli("verify", exit=1, output=False)
        graph = self.cli("graph")
        [test] = graph["tests"]
        self.assertEqual(test["file"], "test.py")
        self.assertEqual(test["methods"], [
            {"rule": PAY, "method": "cli", "lines": [3], "runner": "other-runner", "state": "valid"},
            {"rule": PAY, "method": "unit", "lines": [2], "runner": "runner", "state": "unmet"}])
        spec = self.root / "specs/shop.probata"
        spec.write_text(spec.read_text().replace('"Pay"', '"Wait"'))
        for command in ("graph", "view"):
            changes = self.cli(command, "--against", "HEAD")["against"]
            self.assertEqual(changes["reopens"], {"tests": ["test.py"], "judgements": [
                {"kind": "adequate", "ref": PAY}]})

    # spec: projections/explain-method-invalidation [cli]
    def test_reopens(self):
        self.configure()
        self.cli("verify", exit=1, output=False)
        self.cli("judge", PAY, "met", "--kind", "adequate", "--reasoning", "Synthetic review",
                 "--nearest-wrong", "Repeated payments may charge twice", output=False)
        for file, expected in [
            ("settings", [("run", PAY + "[unit]")]),
            ("runner", [("run", PAY + "[unit]"), ("adequate", PAY)]),
            ("test.py", [("run", PAY + "[unit]"), ("run", PAY + "[cli]"), ("adequate", PAY)]),
        ]:
            with self.subTest(file=file):
                [shop] = self.cli("context", file, "--json")["components"]
                self.assertEqual(shop["id"], "shop")
                self.assertCountEqual([(r["kind"], r["subject"]) for r in shop["reopens"]], expected)
                for row in shop["reopens"]:
                    self.assertEqual((row["rules"], row["state"], row["because"]), ([PAY], "passed", [file]))


unittest.main()
PY
