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

    # spec: language/read-tokens-and-locate-errors [cli]
    def test_tokens(self):
        [rule] = self.view(HEADER + r'rule r { says "€#; -> \"yes\" \\ \n"; }#ignored')
        self.assertEqual(rule["says"], '€#; -> "yes" \\ \\n')
        for line, col, code in [('rule r { says "broken', 15, "P001"),
                                ('rule r { says "€"; } }', 22, "P002"),
                                ('rule r { says "é" }', 19, "P003"),
                                ('rule r {', 8, "P004")]:
            msg = self.check(HEADER + line, code)
            self.assertIn(f"shop.probata:2:{col}: error[{code}]: ", msg)

    # spec: language/assemble-component-declarations [cli]
    def test_component(self):
        for bad, code in [("", "P020"), ("rule r {}", "P020"), ("component Bad;", "P011"),
                          ("component no--way;", "P011"), (HEADER + HEADER, "P021")]:
            self.check(bad, code)
        self.cases([("P010", 'owns "../lib";'), ("P017", "exempt a;"),
                    ("P011", "kind bad { a; }"), ("P016", "other x;"),
                    ("P018", "shape Box {}"), ("P014", "term box {}"),
                    ("P015", "kind Box { a; a; }"), ("P011", "kind Box { true; }")])
        (self.root / "a.probata").write_text('component shop { owns "lib/" owns not "lib/gen/" } rule early { says "First"; }')
        self.check(HEADER + 'owns tests/; exempt tests/data/ because "Fixture"; rule sell { says "Sell"; }')
        [c] = json.loads(self.cli("view").stdout)["components"]
        self.assertEqual(c["owns"], ["lib/", "tests/"])
        self.assertEqual(c["owns_not"], ["lib/gen/"])
        self.assertEqual(len(c["files"]), 2)
        self.assertEqual([r["ref"] for r in json.loads(self.cli("view").stdout)["views"]],
                         ["shop/early", "shop/sell"])
        self.check(HEADER + 'term box { says "Box"; } rule box { says "Box"; }', "P070")

    # spec: language/resolve-vocabulary-and-references [cli]
    def test_references(self):
        (self.root / "z.probata").write_text('component catalog; term item { says "An item"; } kind Plan { pro; }')
        rule = '''rule read { says "[[catalog/item]] [[read/sale]] [[Cart/pay]]";
                   example sale { expect plan: catalog/Plan = pro; } }
                   machine Cart { states open*, done!; pay: open->done; }'''
        self.check(HEADER + 'depends on catalog; ' + rule)
        self.check(HEADER + rule, "P091")
        self.check(HEADER + 'rule r { says "X"; example e { expect plan: catalog/Plan = pro; } }', "P091")
        self.check(HEADER + 'rule r { says "[[r/missing]]"; case a { if "Sale"; } }', "P093")
        self.cases([("P090", "depends on shop;"), ("P092", "depends on nowhere;"),
                    ("P093", 'rule r { says "[[missing]]"; }')])
        self.check(HEADER + 'depends on catalog;', "W106", "W107", "W108")

    # spec: language/check-method-rule-shape [cli]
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
        for extra in ['method cli;', 'runner unknown "go"', 'runner cli "go" runner cli "go"',
                      'runner cli "go" { timeout: "0s" }', 'runner cli "go" { inputs: ["../src"] }']:
            self.check(HEADER + good + " " + extra, "P119")

    # spec: language/check-typed-properties [cli]
    def test_schema(self):
        ext = self.root / "schema"
        schema = {"name": "order", "properties": [
            {"name": "tier", "type": "enum{free, pro}", "required": True},
            {"name": "line items", "type": "[[Int]]"}, {"name": "cash", "type": "Bool"}]}

        def install():
            data = json.dumps({"protocol": "probata.extension/1", "types": [schema]})
            ext.write_text("#!/bin/sh\ncat >/dev/null\nprintf '%s' '" + data + "'\n")
            ext.chmod(0o755)

        install()
        prefix = HEADER + 'extension test "schema"\n'
        src = prefix + 'rule "Buy": order { tier: free line items: [[1, -2], []] cash: true }'
        [rule] = self.view(src)
        self.assertEqual(rule["properties"], {"tier": "free", "line items": [[1, -2], []], "cash": True})
        for old, new, code in [("order", "other", "P111"), ("cash", "money", "P112"),
                               ("tier: free", "", "P113"), ("-2", '"2"', "P114"),
                               ("free", '"free"', "P114"), ("free", "paid", "P115")]:
            self.check(src.replace(old, new), code)
        schema["name"] = "person"
        install()
        self.check(prefix, "P117")
        schema["name"] = "order"
        schema["properties"][0]["type"] = "Url"
        install()
        self.check(prefix, "P118")

    # spec: language/keep-classic-rule-conditions [cli]
    def test_classic(self):
        src = HEADER + '''rule sell {
          when "Payment clears"; does "Ship"; does "Email"; because "Receipt";
          watches "lib/*.rs"; case international { while "Overseas"; }
          example card { given "Card"; on "Charge"; expect "Success"; }
        }'''
        [rule] = self.view(src)
        self.assertEqual(rule["does"], ["Ship", "Email"])
        self.assertEqual(rule["trigger"], {"kind": "when", "text": "Payment clears"})
        self.assertEqual(rule["cases"], ["shop/sell/international"])
        self.assertEqual(rule["examples"][0]["on"], "Charge")
        for code, fact in [("P030", 'when "a"; if "b";'), ("P032", 'says "b";'),
                           ("P030", 'case a { when "A"; if "B"; }'),
                           ("P036", "case a {}"), ("P041", "example a {}"),
                           ("P034", 'case a { when "A"; } example a { expect "A"; }'),
                           ("P080", 'case a { when "A"; pay; }'), ("P010", "watches ../lib;"),
                           ("P038", 'law "A";'), ("W101", 'does "b";')]:
            self.check(HEADER + 'rule r { says "A"; ' + fact + ' }', code)
        self.check(HEADER + 'rule r { when "A"; }', "P037")

    # spec: language/preserve-ordered-decision-tables [cli]
    def test_table(self):
        src = HEADER + '''kind Rate { low; high; }
        rule price { says "Pick the rate"; decides Rate;
          case vip { if "Preferred"; low "€5"; }
          case sale { when "Discount"; low; }
          otherwise high;
        }'''
        [table] = self.view(src, "decision-table")
        self.check(HEADER + 'kind Rate { low; } rule rate { says "Pick"; decides Rate; }', "P039")
        self.assertEqual(table["order"], "first-match")
        self.assertEqual([r["case"] for r in table["rows"]], ["vip", "sale"])
        self.assertEqual(table["rows"][0]["outcome"], {"verb": "low", "exact": "€5"})
        self.assertEqual(table["otherwise"]["verb"], "high")
        for old, new, code in [(' "€5"', "", "P039"), ("otherwise high;", "", "W102"),
                               ("low; }", "invalid; }", "P083"),
                               ("low; }", "}", "P036"), ("low; }", "low; high; }", "P035"),
                               ("otherwise high;", 'otherwise high; case x { when "X"; low; }', "P033"),
                               ("otherwise high;", "otherwise mid;", "P083"), ("decides Rate", "decides Price", "P082")]:
            self.check(src.replace(old, new, 1), code)

    # spec: language/type-example-values [cli]
    def test_examples(self):
        start = HEADER + 'kind Plan { pro; } rule r { says "Plan"; example e { '
        end = ' expect plan: Plan = pro; } }'
        values = [('"hi"', "Text"), ("true", "Bool"), ("-1", "Int"), ("2.5", "Decimal"),
                  ("1.5GiB", "Size"), ("7ms", "Duration"), ("12%", "Percent"),
                  ("09:58", "Time"), ("[1, 2]", "[Int]")]
        givens = "".join(f"given v{i} = {v}; " for i, (v, _) in enumerate(values))
        [rule] = self.view(start + givens + "given ids: [Int?] = [none, 3];" + end)
        [ex] = rule["examples"]
        self.assertEqual([(b["value"], b["type"]) for b in ex["given"]], values + [("[none, 3]", "[Int?]")])
        for bad, code in [("= []", "P042"), ("= [1, false]", "P042"), ("= pro", "P042"),
                          (": Int", "P040"), (": Unknown = 3", "P085"), (": Plan = free", "P086"),
                          (": Size = 9s", "P086"), (": Time = 24:00", "P086"),
                          (": Time = 12:60", "P086"), (": [Int?] = [true]", "P086")]:
            self.check(start + "given x" + bad + ";" + end, code)

    # spec: language/check-extension-facts [cli]
    def test_facts(self):
        src = HEADER + '''extension shots {
          fact snap { test: Text; suffix: Text?; count: Int = 1; }
          evidence "shots/{test}/*.png"; runner bazel; runs "**/*.rs";
        }
        uses shots;
        rule r { says "Image"; snap test: "shop"; }'''
        self.check(src)
        for old, new, code in [("{test}", "{typo}", "P100"), ("1;", '"x";', "P086"),
                               ('runs "**/*.rs";', "", "P104"), ("uses shots;", "", "P101"),
                               ("uses shots;", "uses other;", "P103"), ('test: "shop"', "count: 1", "P102"),
                               ('test: "shop"', 'test: "A", test: "B"', "P102"),
                               ('test: "shop"', 'test: true', "P086")]:
            self.check(src.replace(old, new), code)
        self.check(src + ' extension second { fact snap { test: Text; } } uses second;', "P101")

    # spec: language/link-standing-decisions [cli]
    def test_decisions(self):
        src = HEADER + '''decision old {
          says "Old"; because "Legacy"; status superseded; superseded by current;
        }
        decision current {
          status accepted; says "Current"; because "Simpler"; considered "Keep"; considered "Wait";
        }
        rule r { says "Use it"; rests on current; }'''
        old, current = self.view(src, "decision")
        self.assertEqual(old["superseded_by"], "shop/current")
        self.assertEqual(current["considered"], ["Keep", "Wait"])
        self.assertEqual(current["rested_on_by"], ["shop/r"])
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        [rule] = json.loads(self.cli("graph").stdout)["rules"]
        self.assertEqual(rule["rests_on"], ["shop/current"])
        self.check(HEADER + 'decision no { status rejected; says "No"; because "Cost"; } '
                   'rule r { says "Use"; rests on no; }', "P097")
        self.check(src.replace("accepted", "proposed"))
        for old, new, code in [('because "Simpler";', "", "P094"), ("accepted", "yes", "P094"),
                               ("superseded by current;", "", "P095"), ("by current", "by old", "P095"),
                               ("accepted", "rejected", "P095"), ("rests on current", "rests on old", "P097"),
                               ("rests on current", "rests on missing", "P096"), ("rests on current;", "", "W109")]:
            self.check(src.replace(old, new), code)

    # spec: language/keep-adr-prose-intact [cli]
    def test_adr(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        prose = '\n# Trade-offs\n\n' + ('  > "€" \\path [[example]] {x} # raw\n' * 200)
        src = HEADER + 'adr use-mav{title:"Use mav" body:"""' + prose + '""" #kept\n}'
        [adr] = self.view(src, "decision")
        self.assertEqual(adr["ref"], "shop/use-mav")
        self.assertEqual(adr["id"], "use-mav")
        self.assertIs(adr["adr"], True)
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

    # spec: language/append-decision-replacements [cli]
    def test_adr_history(self):
        old = self.root / "z.probata"
        old.write_text('component history; decision first { status accepted; says "A"; because "Cost"; }')
        original = old.read_bytes()
        src = HEADER + '''depends on history;
        adr third { title: "C" body: "Cost" supersedes: "second" }
        adr second { title: "B" body: "Time" supersedes: "history/first" }
        '''
        decisions = {d["ref"]: d for d in self.view(src, "decision")}
        first, second, third = [decisions[k] for k in ("history/first", "shop/second", "shop/third")]
        self.assertEqual((first["status"], first["superseded_by"]), ("superseded", "shop/second"))
        self.assertNotIn("adr", first)
        self.assertEqual((second["status"], second["supersedes"], second["superseded_by"]),
                         ("superseded", "history/first", "shop/third"))
        self.assertEqual((third["status"], third["supersedes"]), ("accepted", "shop/second"))
        self.assertEqual(old.read_bytes(), original)
        self.check(src.replace("depends on history;", ""), "P091")
        self.check(src + 'rule r { says "Old"; rests on second; }', "P097")
        for bad in ['"second"', '"third"', '"unknown"', '["shop/x"]', 'true']:
            self.check(src.replace('"history/first"', bad), "P095")
        self.check(src + 'adr fourth { title: "D" body: "Cost" supersedes: "second" }', "P095")
        old.write_text(original.decode() + ' decision prior { status superseded; says "Old"; '
                       'because "Legacy"; superseded by first; }')
        self.check(src)
        old.write_text(original.decode().replace("accepted", "rejected"))
        self.check(src, "P095")

    # spec: language/explain-method-rules-with-decisions [cli]
    def test_method_decisions(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        (self.root / "ext.probata").write_text('component ui; adr design { title: "Design" body: "Style" }')
        src = HEADER + '''method cli;
        depends on ui;
        decision local { status proposed; says "Local"; because "Time"; }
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
        self.check(src.replace("proposed", "rejected"), "P097")
        self.check(src + 'adr next { title: "X" body: "Why" supersedes: "local" }', "P097")
        for bad in ['["local", "shop/local"]', '["missing"]', '[]', '"local"', '[local]']:
            self.check(src.replace('["local", "ui/design"]', bad), "P096")

    # spec: language/protect-committed-adrs [cli]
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

    # spec: language/build-judgement-matrices [cli]
    def test_judgement(self):
        src = HEADER + '''kind Theme { light; dark; } kind Lang { en; es; it; }
        rule display { says "Price"; judged by capture;
          across Theme; across Lang: en | it;
          evidence "shots/{Theme}-{Lang}.png"; criteria { "Legible"; "Accurate"; }
        }'''
        [rule] = self.view(src)
        j = rule["judged"]
        self.assertEqual(j["expected_captures"], 4)
        [full] = self.view(src.replace("Lang: en | it", "Lang"))
        self.assertEqual(full["judged"]["expected_captures"], 6)
        self.assertEqual(j["matrix"][1], {"kind": "Lang", "values": ["en", "it"]})
        self.assertEqual(j["criteria"], ["Legible", "Accurate"])
        for old, new, code in [("{Lang}", "lang", "P087"), ("en | it", "de", "P083"),
                               ("across Theme;", "across Theme; across Theme;", "P084"),
                               ('criteria { "Legible"; "Accurate"; }', "", "P054"),
                               ("capture", "robot", "P050"), ("judged by capture;", "", "W103")]:
            self.check(src.replace(old, new), code)
        for by in ("agent", "video", "capture", "person"):
            required = [] if by == "person" else ["P055"]
            self.check(HEADER + 'rule r { says "A"; judged by ' + by + '; criteria { "A"; } }', *required)
        builtins = HEADER + '''rule "Audit": judge {
          looks at: "Price" evidence: ["shots/*.png"] criteria: ["Visible"]
        }
        rule "Touch": person { looks at: "Feel" across: ["watch", "phone"] }'''
        audit, touch = self.view(builtins)
        self.assertEqual(audit["judged"]["by"], "agent")
        self.assertEqual(audit["judged"]["evidence"], ["shots/*.png"])
        self.assertEqual(touch["judged"]["by"], "person")
        self.check(builtins.replace('criteria: ["Visible"]', ""), "P113")

    # spec: language/validate-machine-transitions [cli]
    def test_machine(self):
        src = HEADER + '''machine Cart {
          states idle*, busy, done!;
          pay: idle | busy->done [if paid];
          wait: idle->busy;
        }'''
        [machine] = self.view(src, "state-machine")
        self.assertEqual([(e["from"], e["to"], e["guard"]) for e in machine["edges"]],
                         [("idle", "done", "if paid"), ("busy", "done", "if paid"), ("idle", "busy", None)])
        self.check(HEADER + "machine Empty { states only*!; }")
        self.check(src.replace("wait:", "pay: idle -> busy [if late]; wait:"))
        for old, new, code in [("idle*", "idle*, idle", "P060"), ("idle*", "idle", "P065"),
                               ("idle->", "gone->", "P066"), ("->busy", "->gone", "P066"),
                               ("idle->", "done->", "P067"),
                               ("[if paid]", "if paid", "P063"), ("wait:", "pay: idle -> busy [if paid]; wait:", "P068"),
                               ("wait: idle->busy;", "", "W104"), ("done!", "done", "W105")]:
            self.check(src.replace(old, new), code)

    # spec: language/print-canonical-syntax [cli]
    def test_format(self):
        src = '''#header
component shop{owns "src/";} ;
method cli; ;
rule "Buy"{when:"Tap"; then:"Pay"; #now
verify:[cli]
#end
}
machine Cart{states open*,done!;pay:open->done[if paid];}
rule notify{when "Open";does "Say \\"hi\\"";} #whole'''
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
  states open*, done!;
  pay: open -> done [if paid];
}

rule notify {
  when "Open";
  does "Say \\"hi\\"";
}  # whole
'''
        before = self.view(src)
        self.cli("fmt")
        self.assertEqual(self.file.read_text(), expected)
        after = self.view(expected)
        for item in before + after:
            item.pop("source")
        self.assertEqual(before, after)
        broken = 'component   shop; rule r { says "Oops" }'
        self.file.write_text(broken)
        self.cli("fmt", 1)
        self.assertEqual(self.file.read_text(), broken)


unittest.main()
PY
