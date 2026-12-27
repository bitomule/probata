#!/usr/bin/env bash
# Exercise the language solely through the public CLI and a fixture schema.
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
HEADER = "Feature: Shop\n\n"
PROJECT = "[runner.cli]\n"


def scenario(body, tags="@cli"):
    """One scenario of the shop, from the lines of its description and steps."""
    return f"  {tags}\n  Scenario: Sell\n" + "".join(f"    {line}\n" for line in body.splitlines())


SELL = "When Tap\nThen Pay"
SELL_ADR = HEADER + scenario(SELL)


class Language(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.file = self.root / "shop.feature"
        self.sidecar = self.root / "shop.toml"
        self.project = self.root / "probata.toml"

    def cli(self, command, status=0, *args):
        p = subprocess.run([PROBATA, command, *args], cwd=self.root, text=True, capture_output=True)
        self.assertEqual(p.returncode, status, (self.file.read_text(), p.stdout, p.stderr))
        return p

    def check(self, source, *codes, toml=None, project=PROJECT):
        """`source` is shop.feature, `toml` shop.toml; the codes are expected in the report."""
        self.file.write_text(source)
        self.project.write_text(project)
        if toml is None:
            self.sidecar.unlink(missing_ok=True)
        else:
            self.sidecar.write_text(toml)
        p = self.cli("check", int(any(not c.startswith("W") for c in codes)))
        message = p.stdout + p.stderr
        for code in codes:
            severity = "warning" if code.startswith("W") else "error"
            self.assertIn(f"{severity}[{code}]", message, (source, toml))
        return message

    def cases(self, table):
        for code, toml in table:
            with self.subTest(toml=toml):
                self.check(SELL_ADR, code, toml=toml)

    def view(self, source, kind="rule", toml=None):
        self.check(source, toml=toml)
        data = json.loads(self.cli("view").stdout)
        return [v for v in data["views"] if v["view"] == kind]

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/assemble-component-declarations
    def test_component(self):
        for bad, code in [("Feature: !!\n", "G002"), ("not gherkin\n", "G001")]:
            self.check(bad, code)
        self.cases([("P010", 'exempt = ["../lib"]'), ("G011", 'owns = ["lib/"]'), ("G011", "other = 1"),
                    ("G011", "[kind.Box]\na = 1"), ("G011", "[term.box]")])
        # Another file of the same component adds to it, in the order the files are read.
        (self.root / "a.feature").write_text("@cli\nFeature: Shop\n\n  Scenario: Early\n    When A\n    Then B\n")
        (self.root / "a.toml").write_text('exempt = ["lib/gen/"]\n')
        self.check(HEADER + scenario("When C\nThen D"), toml='exempt = ["tests/data/"]\n')
        [c] = json.loads(self.cli("view").stdout)["components"]
        self.assertEqual([e["path"] for e in c["exempt"]], ["lib/gen/", "tests/data/"])
        self.assertEqual([r["ref"] for r in json.loads(self.cli("view").stdout)["views"]],
                         ["shop/early", "shop/sell"])
        (self.root / "a.feature").unlink()
        (self.root / "a.toml").unlink()
        self.check(HEADER + scenario("When E\nThen F").replace("Sell", "Box"), "P070", toml='[term.box]\nsays = "Box"\n')

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/resolve-vocabulary-and-references
    def test_references(self):
        (self.root / "catalog").mkdir()
        (self.root / "catalog/catalog.feature").write_text("Feature: Catalog\n")
        (self.root / "catalog/catalog.toml").write_text('[term.item]\nsays = "An item"\n')
        read = HEADER + scenario("When [[catalog/item]] [[Cart/pay]]\nThen [[read]]").replace("Sell", "Read")
        cart = '[machine.Cart]\nverify = ["cli"]\nstates = ["open*", "done!"]\ntransitions = [{ event = "pay", from = "open", to = "done" }]\n'
        self.check(read, toml='depends = ["catalog"]\n' + cart)
        self.check(read, "P091", toml=cart)
        self.check(read.replace("[[read]]", "[[read/missing]]"), "P093", toml='depends = ["catalog"]\n' + cart)
        self.cases([("P090", 'depends = ["shop"]'), ("P092", 'depends = ["nowhere"]')])
        self.check(HEADER + scenario("When [[missing]]\nThen x"), "P093")
        self.check(HEADER, "W106", "W107", toml='depends = ["catalog"]\n')

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples
    def test_steps_and_examples(self):
        src = (HEADER + "  @cli\n  Scenario Outline: Ship\n    Given a basket\n      | item | kg |\n      | lamp | 31 |\n"
               "    When it weighs <kg>\n    Then pay\n\n    Examples:\n      | kg |\n      | 31 |\n")
        [rule] = self.view(src)
        steps = [{"text": "a basket", "table": [["item", "kg"], ["lamp", "31"]]}]
        examples = {"columns": ["kg"], "rows": [["31"]]}
        self.assertEqual((rule["given"], rule["examples"]), (steps, examples))
        self.assertNotIn("given", rule["properties"])
        self.check(src.replace("<kg>", "<g>"), "P122")

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/check-the-shape-of-a-rule
    def test_methods(self):
        good = HEADER + scenario("When Tap\nThen Pay").replace("Sell", "Buy")
        self.check(good, project='[runner.cli]\npath = "run"\ninputs = ["src/"]\ntimeout = "2min"\n')
        for old, new, code in [("    When Tap\n", "", "P113"), ("Buy", "!!", "G013"),
                               ("  @cli\n", "", None), ("  @cli\n", "  @unit\n", None), ("  @cli\n", "  @clii\n", "W115")]:
            self.check(good.replace(old, new), *([code] if code else []))
        both = PROJECT + "[runner.unit]\n"
        self.check(good, project=both)
        self.check(good.replace("  @cli\n", ""), "P119", project=both)
        self.check(good.replace("@cli", "@cli @unit"), "P119", project=both)
        self.cases([("G011", '[decision.hold]\nsays = "Hold"'), ("G011", '[extension.e2e]\npath = "tools/e2e"'),
                    ("G011", 'rule = "refund"'), ("G011", "[method.cli]")])
        runner = 'path = "go"\n'
        more = self.root / "more"
        more.mkdir()
        for project, other in [(PROJECT, PROJECT), (PROJECT + runner, '[runner.cli]\npath = "go"\n')]:
            (more / "probata.toml").write_text(other)
            self.check(good, "P119", project=project)
        (more / "probata.toml").unlink()
        for project in [PROJECT + runner + 'timeout = "0s"\n',
                        PROJECT + runner + 'inputs = ["../src"]\n']:
            self.check(good, "P119", project=project)

    def adr(self, id, title, body="Why", supersedes=None, folder="adr", component=None):
        path = self.root / folder / f"{id}.md"
        path.parent.mkdir(exist_ok=True)
        lines = ["---"] + ([f"title: {title}"] if title is not None else []) + \
                ([f"supersedes: {supersedes}"] if supersedes else []) + \
                ([f"component: {component}"] if component else []) + ["---"]
        path.write_text("\n".join(lines) + "\n" + (body or "") + "\n")
        return path

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/keep-adr-prose-intact
    def test_adr(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        prose = '\n# Trade-offs\n\n' + ('  > "€" \\path [[example]] {x} # raw\n' * 200)
        (self.root / "adr").mkdir()
        (self.root / "adr/use-mav.md").write_text('---\ntitle: Use mav\n---' + prose)
        [adr] = self.view(SELL_ADR, "decision")
        self.assertEqual(adr["ref"], "shop/use-mav")
        self.assertEqual(adr["id"], "use-mav")
        self.assertEqual((adr["status"], adr["title"], adr["body"]), ("accepted", "Use mav", prose))
        self.assertIsNone(adr["supersedes"])
        self.assertIsNone(adr["superseded_by"])
        [decision] = json.loads(self.cli("graph").stdout)["decisions"]
        self.assertEqual(decision["body"], prose)
        self.assertEqual(decision["title"], "Use mav")
        self.file.write_text(SELL_ADR)
        (self.root / "adr/use-mav.md").unlink()
        for code, id, title, body, extra in [
                ("P011", "Bad", "X", "Y", None), ("P094", "bad", None, "Y", None), ("P094", "bad", "X", "", None),
                ("P094", "bad", " ", "Y", None), ("P094", "bad", "X", "  ", None), ("G012", "bad", "X", "Y", "status: rejected")]:
            path = self.adr(id, title, body)
            if extra:
                path.write_text(path.read_text().replace("---\n", f"---\n{extra}\n", 1))
            with self.subTest(code=code, title=title, body=body, extra=extra):
                self.check(SELL_ADR, code)
            path.unlink()

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/append-decision-replacements
    def test_adr_history(self):
        (self.root / "history").mkdir()
        (self.root / "history/history.feature").write_text("Feature: History\n")
        old = self.adr("first", "A", "Cost", folder="history/adr")
        original = old.read_bytes()
        self.adr("third", "C", "Cost", supersedes="second")
        second = self.adr("second", "B", "Time", supersedes="history/first")
        toml = 'depends = ["history"]\n'
        decisions = {d["ref"]: d for d in self.view(SELL_ADR, "decision", toml=toml)}
        first, second_, third = [decisions[k] for k in ("history/first", "shop/second", "shop/third")]
        self.assertEqual((first["status"], first["superseded_by"]), ("superseded", "shop/second"))
        self.assertEqual((second_["status"], second_["supersedes"], second_["superseded_by"]),
                         ("superseded", "history/first", "shop/third"))
        self.assertEqual((third["status"], third["supersedes"]), ("accepted", "shop/second"))
        self.assertEqual(old.read_bytes(), original)
        self.check(SELL_ADR, "P091")
        self.check(SELL_ADR.replace("@cli", "@cli @decision:second"), "W110", toml=toml)
        for bad in ["second", "third", "unknown", "shop/x"]:
            self.adr("second", "B", "Time", supersedes=bad)
            self.check(SELL_ADR, "P095", toml=toml)
        self.adr("second", "B", "Time", supersedes="history/first")
        self.adr("fourth", "D", "Cost", supersedes="second")
        self.check(SELL_ADR, "P095", toml=toml)

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/explain-rules-with-decisions
    def test_method_decisions(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        (self.root / "ui").mkdir()
        (self.root / "ui/ui.feature").write_text("Feature: Ui\n")
        self.adr("design", "Design", "Style", folder="ui/adr")
        self.adr("local", "Local", "Time")
        src = HEADER + "  @cli @decision:local @decision:ui/design\n  Scenario: New UI\n    When Open\n    Then Show\n"
        toml = 'depends = ["ui"]\n'
        [rule] = self.view(src, toml=toml)
        self.assertEqual(rule["title"], "New UI")
        graph = json.loads(self.cli("graph").stdout)
        [row] = graph["rules"]
        self.assertEqual(row["rests_on"], ["shop/local", "ui/design"])
        self.assertEqual([d["rested_on_by"] for d in graph["decisions"]], [["shop/new-ui"]] * 2)
        self.check(src, "P091")
        self.adr("next", "X", "Why", supersedes="local")
        self.check(src, "W110", toml=toml)
        for bad in ["@decision:local @decision:shop/local", "@decision:missing"]:
            self.check(src.replace("@decision:local @decision:ui/design", bad), "P096", toml=toml)

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/protect-committed-adrs
    def test_adr_immutability(self):
        def git(*args):
            subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=t@example.org",
                            *args], cwd=self.root, check=True)

        def against(files, status):
            for path in (self.root / "adr").glob("*.md"):
                path.unlink()
            for name, text in files.items():
                (self.root / "adr" / f"{name}.md").write_text(text)
            p = subprocess.run([PROBATA, "check", "--against", "HEAD"], cwd=self.root,
                               capture_output=True, text=True)
            self.assertEqual(p.returncode, status, (p.stdout, p.stderr))
            if status:
                self.assertIn("error[P125]", p.stdout)
                self.assertIn("shop/second", p.stdout)

        git("init", "-q")
        (self.root / "adr").mkdir()
        first = "---\ntitle: First\n---\nVersion one\n"
        second = "---\ntitle: Second\nsupersedes: first\n---\nVersion two\n"
        self.file.write_text(SELL_ADR)
        self.project.write_text(PROJECT)
        files = {"first": first, "second": second}
        for name, text in files.items():
            (self.root / "adr" / f"{name}.md").write_text(text)
        git("add", ".")
        git("commit", "-qm", "base")
        against({**files, "second": second.replace("Second", "Updated")}, 1)
        against({**files, "second": second.replace("Version two", "Revised")}, 1)
        against({**files, "second": second.replace("supersedes: first\n", "")}, 1)
        against({"first": first}, 1)
        against({**files, "second": second.replace("supersedes: first", "supersedes: shop/first")}, 0)
        against({**files, "third": "---\ntitle: Third\nsupersedes: second\n---\nVersion three\n"}, 0)

    # spec: language/authors-can-describe-state-changes/validate-machine-transitions
    def test_machine(self):
        def machine(states=("idle*", "busy", "done!"), pay_from=("idle", "busy"), after=(), verify='["cli"]'):
            transitions = [
                {"event": "pay", "from": list(pay_from), "to": "done", "guard": "if paid"},
                {"event": "wait", "from": "idle", "to": "busy"},
            ] + list(after)
            text = "[machine.Cart]\n" + (f"verify = {verify}\n" if verify else "")
            text += "states = [" + ", ".join(json.dumps(s) for s in states) + "]\ntransitions = [\n"
            for t in transitions:
                text += "  { " + ", ".join(f"{k} = {json.dumps(v)}" for k, v in t.items()) + " },\n"
            return text + "]\n"

        [machine_view] = self.view(SELL_ADR, "state-machine", toml=machine())
        self.assertEqual([(e["from"], e["to"], e["guard"]) for e in machine_view["edges"]],
                         [("idle", "done", "if paid"), ("busy", "done", "if paid"), ("idle", "busy", None)])
        only = '[machine.Empty]\nverify = ["cli"]\nstates = ["only*!"]\ntransitions = []\n'
        self.check(SELL_ADR, toml=only)
        self.check(SELL_ADR, toml=only.replace('verify = ["cli"]\n', ""))
        self.check(SELL_ADR, toml=machine(after=[{"event": "pay", "from": "idle", "to": "busy", "guard": "if late"}]))
        for toml, code in [(machine(states=("idle*", "idle", "busy", "done!")), "P060"),
                           (machine(states=("idle", "busy", "done!")), "P065"),
                           (machine(pay_from=("gone", "busy")), "P066"),
                           (machine(after=[{"event": "go", "from": "idle", "to": "gone"}]), "P066"),
                           (machine(after=[{"event": "go", "from": "done", "to": "idle"}]), "P067"),
                           (machine(after=[{"event": "pay", "from": "idle", "to": "busy", "guard": "if paid"}]), "P068"),
                           (machine().replace('  { event = "wait", from = "idle", to = "busy" },\n', ""), "W104"),
                           (machine(states=("idle*", "busy", "done")), "W105")]:
            self.check(SELL_ADR, code, toml=toml)


unittest.main()
PY
