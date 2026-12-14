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
HEADER = "component shop;\n"


class Language(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.file = self.root / "shop.probata"

    def cli(self, command, status=0):
        p = subprocess.run([PROBATA, command], cwd=self.root, text=True,
                           capture_output=True, timeout=15)
        self.assertEqual(p.returncode, status, (self.file.read_text(), p.stdout, p.stderr))
        return p

    def check(self, source, *codes):
        self.file.write_text(source)
        p = self.cli("check", int(any(c.startswith("P") for c in codes)))
        message = p.stdout + p.stderr
        for code in codes:
            severity = "error" if code.startswith("P") else "warning"
            self.assertIn(f"{severity}[{code}]", message, source)
        return message

    def cases(self, table):
        for code, body in table:
            with self.subTest(body=body):
                self.check(HEADER + body, code)

    def view(self, source, kind="rule"):
        self.check(source)
        data = json.loads(self.cli("view").stdout)
        return [v for v in data["views"] if v["view"] == kind]

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/read-tokens-and-locate-errors [cli]
    def test_tokens(self):
        [glossary] = self.view(HEADER + r'term r { says "€#; -> \"yes\" \\ \n"; }#ignored', "glossary")
        self.assertEqual(glossary["terms"][0]["says"], '€#; -> "yes" \\ \\n')
        for line, col, code in [('term r { says "broken', 15, "P001"),
                                ('term r { says "€"; } }', 22, "P002"),
                                ('term r { says "é" }', 19, "P003"),
                                ('term r {', 8, "P004")]:
            msg = self.check(HEADER + line, code)
            self.assertIn(f"shop.probata:2:{col}: error[{code}]: ", msg)

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/assemble-component-declarations [cli]
    def test_component(self):
        for bad, code in [("", "P020"), ("term r {}", "P020"), ("component Bad;", "P011"),
                          ("component no--way;", "P011"), (HEADER + HEADER, "P021")]:
            self.check(bad, code)
        self.cases([("P010", 'owns "../lib";'), ("P017", "exempt;"), ("P017", 'exempt "a" because "b";'),
                    ("P016", "other x;"), ("P016", "kind Box { a; }"), ("P014", "term box {}")])
        (self.root / "a.probata").write_text('component shop { owns "lib/" owns not "lib/gen/" } method cli;'
                                             ' rule "Early" { when: "A" then: "B" verify: [cli] }')
        self.check(HEADER + 'owns tests/; exempt "tests/data/"; rule "Sell" { when: "C" then: "D" verify: [cli] }')
        [c] = json.loads(self.cli("view").stdout)["components"]
        self.assertEqual(c["owns"], ["lib/", "tests/"])
        self.assertEqual(c["owns_not"], ["lib/gen/"])
        self.assertEqual([e["path"] for e in c["exempt"]], ["tests/data/"])
        self.assertEqual(len(c["files"]), 2)
        self.assertEqual([r["ref"] for r in json.loads(self.cli("view").stdout)["views"]],
                         ["shop/early", "shop/sell"])
        self.check(HEADER + 'term box { says "Box"; } rule "Box" { when: "E" then: "F" verify: [cli] }', "P070")

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/resolve-vocabulary-and-references [cli]
    def test_references(self):
        (self.root / "z.probata").write_text('component catalog; term item { says "An item"; }')
        rule = '''method cli;
                   rule "Read" { when: "[[catalog/item]] [[Cart/pay]]" then: "[[read]]" verify: [cli] }
                   machine Cart { verify: [cli]; states open*, done!; pay: open->done; }'''
        self.check(HEADER + 'depends on catalog; ' + rule)
        self.check(HEADER + rule, "P091")
        self.check(HEADER + rule.replace("[[read]]", "[[read/missing]]"), "P093")
        self.cases([("P090", "depends on shop;"), ("P092", "depends on nowhere;"),
                    ("P093", 'method cli; rule "R" { when: "[[missing]]" then: "x" verify: [cli] }')])
        self.check(HEADER + 'depends on catalog;', "W106", "W107")

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/steps-and-examples [cli]
    def test_steps_and_examples(self):
        src = HEADER + 'method cli;\nrule "Ship" {\n  given: ["a basket", """\n    | item | kg |\n    | lamp | 31 |\n  """]\n  when: "it weighs <kg>"\n  then: "pay"\n  verify: [cli]\n  examples: """\n    | kg |\n    | 31 |\n  """\n}\n'
        [rule] = self.view(src)
        steps = [{"text": "a basket", "table": [["item", "kg"], ["lamp", "31"]]}]
        examples = {"columns": ["kg"], "rows": [["31"]]}
        self.assertEqual((rule["given"], rule["examples"]), (steps, examples))
        self.assertNotIn("given", rule["properties"])
        self.cli("fmt")
        [again] = [v for v in json.loads(self.cli("view").stdout)["views"] if v["view"] == "rule"]
        self.assertEqual((again["given"], again["examples"]), (steps, examples))
        self.check(src.replace("<kg>", "<g>"), "P122")
        self.check(src.replace('["a basket", ', '['), "P120")

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/check-method-rule-shape [cli]
    def test_methods(self):
        good = 'method cli; rule "Buy" { when: "Tap" then: "Pay" verify: [cli] }'
        self.check(HEADER + good + ' runner cli "run" { inputs: ["src/"] timeout: "2min" }')
        for old, new, code in [('when: "Tap"', "", "P113"), ('"Tap"', '" "', "P114"),
                               ('"Pay"', '5', "P114"), ('"Pay"', '" "', "P114"),
                               ("[cli]", "[unit]", "P119"), ('"Buy"', '"!!"', "P110"),
                               ('then:', 'why: true then:', "P112"), ('then:', 'then: "A" then:', "P116"),
                               ("[cli]", "[]", "P119"), ("[cli]", '["cli"]', "P119"),
                               ("[cli]", "[cli,]", "P110"), ("[cli]", "cli", "P119"),
                               ("[cli]", 'example "B" {}', "P110")]:
            self.check(HEADER + good.replace(old, new), code)
        self.cases([("P110", 'rule refund { says "Refund"; }'),
                    ("P110", 'method cli; rule "Buy": cli { when: "Tap" then: "Pay" }'),
                    ("P016", 'decision hold { says "Hold"; because "Trust"; }'),
                    ("P016", 'extension e2e "tools/e2e";')])
        for extra in ['method cli;', 'runner unknown "go"', 'runner cli "go" runner cli "go"',
                      'runner cli "go" { timeout: "0s" }', 'runner cli "go" { inputs: ["../src"] }']:
            self.check(HEADER + good + " " + extra, "P119")

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/keep-adr-prose-intact [cli]
    def test_adr(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        prose = '\n# Trade-offs\n\n' + ('  > "€" \\path [[example]] {x} # raw\n' * 200)
        src = HEADER + 'adr use-mav{title:"Use mav" body:"""' + prose + '""" #kept\n}'
        [adr] = self.view(src, "decision")
        self.assertEqual(adr["ref"], "shop/use-mav")
        self.assertEqual(adr["id"], "use-mav")
        self.assertEqual((adr["status"], adr["title"], adr["body"]), ("accepted", "Use mav", prose))
        self.assertIsNone(adr["supersedes"])
        self.assertIsNone(adr["superseded_by"])
        [decision] = json.loads(self.cli("graph").stdout)["decisions"]
        self.assertEqual(decision["body"], prose)
        self.assertEqual(decision["title"], "Use mav")
        self.cli("fmt")
        formatted = self.file.read_text()
        self.assertIn('  body: """' + prose + '"""  # kept\n', formatted)
        self.cli("fmt")
        self.assertEqual(self.file.read_text(), formatted)
        self.assertEqual(self.view(formatted, "decision")[0]["body"], prose)
        self.cases([
            ("P011", 'adr Bad { title: "X" body: "Y" }'),
            ("P094", 'adr bad { body: "Y" }'),
            ("P094", 'adr bad { title: "X" }'),
            ("P094", 'adr bad { title: " " body: "Y" }'),
            ("P094", 'adr bad { title: "X" body: """\n  """ }'),
            ("P094", 'adr bad { title: true body: "Y" }'),
            ("P094", 'adr bad { title: "X" body: "Y" status: rejected }'),
            ("P116", 'adr bad { title: "X" title: "Z" body: "Y" }'),
            ("P001", 'adr bad { title: "X" body: """unfinished\n}'),
        ])

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/append-decision-replacements [cli]
    def test_adr_history(self):
        old = self.root / "z.probata"
        old.write_text('component history; adr first { title: "A" body: "Cost" }')
        original = old.read_bytes()
        src = HEADER + '''depends on history;
        adr third { title: "C" body: "Cost" supersedes: "second" }
        adr second { title: "B" body: "Time" supersedes: "history/first" }
        '''
        decisions = {d["ref"]: d for d in self.view(src, "decision")}
        first, second, third = [decisions[k] for k in ("history/first", "shop/second", "shop/third")]
        self.assertEqual((first["status"], first["superseded_by"]), ("superseded", "shop/second"))
        self.assertEqual((second["status"], second["supersedes"], second["superseded_by"]),
                         ("superseded", "history/first", "shop/third"))
        self.assertEqual((third["status"], third["supersedes"]), ("accepted", "shop/second"))
        self.assertEqual(old.read_bytes(), original)
        self.check(src.replace("depends on history;", ""), "P091")
        self.check(src + 'method cli; rule "R" { when: "A" then: "B" verify: [cli] rests on: ["second"] }', "W110")
        for bad in ['"second"', '"third"', '"unknown"', '["shop/x"]', 'true']:
            self.check(src.replace('"history/first"', bad), "P095")
        self.check(src + 'adr fourth { title: "D" body: "Cost" supersedes: "second" }', "P095")

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/explain-method-rules-with-decisions [cli]
    def test_method_decisions(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        (self.root / "ext.probata").write_text('component ui; adr design { title: "Design" body: "Style" }')
        src = HEADER + '''method cli;
        depends on ui;
        adr local { title: "Local" body: "Time" }
        rule "New UI" {
          when: "Open" then: "Show" verify: [cli]
          rests on: ["local", "ui/design"]
        }'''
        [rule] = self.view(src)
        self.assertEqual(rule["title"], "New UI")
        graph = json.loads(self.cli("graph").stdout)
        [row] = graph["rules"]
        self.assertEqual(row["rests_on"], ["shop/local", "ui/design"])
        self.assertEqual([d["rested_on_by"] for d in graph["decisions"]], [["shop/new-ui"]] * 2)
        self.check(src.replace("depends on ui;", ""), "P091")
        self.check(src + 'adr next { title: "X" body: "Why" supersedes: "local" }', "W110")
        for bad in ['["local", "shop/local"]', '["missing"]', '[]', '"local"', '[local]']:
            self.check(src.replace('["local", "ui/design"]', bad), "P096")

    # spec: language/replacing-a-decision-preserves-the-original-and-its-history/protect-committed-adrs [cli]
    def test_adr_immutability(self):
        def git(*args):
            subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=t@example.org",
                            *args], cwd=self.root, check=True)

        def against(source, status):
            self.file.write_text(source)
            p = subprocess.run([PROBATA, "check", "--against", "HEAD"], cwd=self.root,
                               capture_output=True, text=True, timeout=15)
            self.assertEqual(p.returncode, status, (p.stdout, p.stderr))
            if status:
                self.assertIn("error[P125]", p.stdout)
                self.assertIn("shop/second", p.stdout)

        git("init", "-q")
        first = HEADER + 'adr first { title: "First" body: "Version one" }\n'
        src = first + 'adr second { title: "Second" body: "Version two" supersedes: "first" }\n'
        self.file.write_text(src)
        git("add", "shop.probata")
        git("commit", "-qm", "base")
        against(src.replace("Second", "Updated"), 1)
        against(src.replace("Version two", "Revised"), 1)
        against(src.replace('supersedes: "first"', ''), 1)
        against(first, 1)
        against('# comment\n' + src.replace('"first"', '"shop/first"'), 0)
        against(src + 'adr third { title: "Third" body: "Version three" supersedes: "second" }', 0)

    # spec: language/authors-can-describe-state-changes/validate-machine-transitions [cli]
    def test_machine(self):
        src = HEADER + '''method cli;
        machine Cart {
          verify: [cli];
          states idle*, busy, done!;
          pay: idle | busy->done [if paid];
          wait: idle->busy;
        }'''
        [machine] = self.view(src, "state-machine")
        self.assertEqual([(e["from"], e["to"], e["guard"]) for e in machine["edges"]],
                         [("idle", "done", "if paid"), ("busy", "done", "if paid"), ("idle", "busy", None)])
        self.check(HEADER + "method cli; machine Empty { verify: [cli]; states only*!; }")
        self.check(HEADER + "machine Empty { states only*!; }", "P113")
        self.check(src.replace("wait:", "pay: idle -> busy [if late]; wait:"))
        for old, new, code in [("idle*", "idle*, idle", "P060"), ("idle*", "idle", "P065"),
                               ("idle->", "gone->", "P066"), ("->busy", "->gone", "P066"),
                               ("idle->", "done->", "P067"),
                               ("[if paid]", "if paid", "P063"), ("wait:", "pay: idle -> busy [if paid]; wait:", "P068"),
                               ("wait: idle->busy;", "", "W104"), ("done!", "done", "W105")]:
            self.check(src.replace(old, new), code)

    # spec: language/authors-can-combine-declarations-and-locate-invalid-inputs/print-canonical-syntax [cli]
    def test_format(self):
        src = '''#header
component shop{owns "src/";} ;
method cli; ;
rule "Buy"{when:"Tap"; then:"Pay"; #now
verify:[cli]
#end
}
machine Cart{verify:[cli];states open*,done!;pay:open->done[if paid];}
term notify{says "Say \\"hi\\"";} #whole'''
        expected = '''# header
component shop {
  owns "src/"
}

method cli;

rule "Buy" {
  when: "Tap"
  then: "Pay"  # now
  verify: [cli]
  # end
}

machine Cart {
  verify: [cli];
  states open*, done!;
  pay: open -> done [if paid];
}

term notify {
  says "Say \\"hi\\"";
}  # whole
'''
        before = self.view(src)
        self.cli("fmt")
        self.assertEqual(self.file.read_text(), expected)
        after = self.view(expected)
        for item in before + after:
            item.pop("source")
        self.assertEqual(before, after)
        broken = 'component   shop; term r { says "Oops" }'
        self.file.write_text(broken)
        self.cli("fmt", 1)
        self.assertEqual(self.file.read_text(), broken)


unittest.main()
PY
