#!/usr/bin/env bash
# spec: verification/results-say-what-they-rest-on/a-check-rests-on-what-its-tests-read [cli]
# spec: verification/results-say-what-they-rest-on/reads-that-do-not-fit-record-nothing [cli]
# An extension that says what its tests read, with no build tool behind it: the CLI alone.
set -euo pipefail
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{src,lib,data,specs/shop,tests,extensions/toy}
cd "$work"
cat > specs/probata.toml <<'TOML'
[method.unit]
uses = "toy/test"
TOML
cat > specs/shop/shop.feature <<'GHERKIN'
Feature: Shop

  Rule: Buying
    @unit
    Scenario: A buyer pays the price
      When a buyer buys
      Then they pay the price
GHERKIN
mark="spec"; impl="implements"
printf '# %s: shop/buying/a-buyer-pays-the-price [unit]\n' "$mark" > tests/buy.sh
printf '// %s: shop\nfn buy() {}\n' "$impl" > src/buy.rs
echo 10 > lib/price.txt
echo a > data/a
cat > extensions/toy/extension.json <<'JSON'
{"name":"toy","version":"1","protocol":"probata.methods/1","capabilities":{"test":
 {"resolve":"toy","run":"toy","evidence":"toy","reads":true}}}
JSON
cat > extensions/toy/toy <<'PY'
#!/usr/bin/env python3
import json, sys
from pathlib import Path
req = json.load(sys.stdin)
said = json.loads(Path("answer.json").read_text())
kind = req["request"]
if kind == "resolve":
    out = {"tasks": [{"id": "t", "satisfies": [c["id"] for c in req["checks"]], "payload": {}}]}
elif kind == "run":
    Path("ran").open("a").write("run\n")
    if said.get("touch"):
        Path(said["touch"]).write_text("changed while running\n")
    out = {"evidence": {}}
else:
    results = [{"id": c["id"], "passed": said["passed"], "detail": "toy"} for c in req["checks"]]
    if "reads" in said:
        for r in results:
            r["reads"] = said["reads"]
    out = {"results": results}
print(json.dumps({"protocol": "probata.methods/1", **out}))
PY
chmod +x extensions/toy/toy
printf 'answer.json\nran\n.probata/\n' > .gitignore
git init -q
git config user.email test@example.com
git config user.name test
git add .
python3 - "$probata" <<'PY'
import json, subprocess, sys
from pathlib import Path

reads = ["tests/buy.sh", "lib/price.txt", "data/"]

def answer(passed=True, **more):
    Path("answer.json").write_text(json.dumps({"passed": passed, "reads": reads, **more}))

def run(*args):
    out = subprocess.run([sys.argv[1], *args], text=True, capture_output=True)
    return out.returncode, out.stdout + out.stderr

def pending():
    _, out = run("validate", "--list", "--json")
    result = json.loads(out)
    return [(i["state"], i.get("changed", [])) for i in result["items"] if i["kind"] == "test"]

def runs():
    return len(Path("ran").read_text().splitlines()) if Path("ran").exists() else 0

def validate():
    return run("validate")[1]

answer()
assert pending() == [("missing", [])], pending()
validate()
assert pending() == [], pending()

Path("src/buy.rs").write_text("// implements: shop\nfn buy() { todo!() }\n")
assert pending() == [], "code that implements the rule is not what the test reads"

Path("lib/price.txt").write_text("11\n")
assert pending() == [("stale", ["changed read lib/price.txt"])], pending()
Path("lib/price.txt").write_text("10\n")
assert pending() == [], "the pass holds again with the content it read"

Path("data/b").write_text("b\n")
assert pending() == [("stale", ["changed read data/"])], pending()
Path("data/b").unlink()

Path("lib/price.txt").unlink()
assert pending() == [("stale", ["changed read lib/price.txt"])], pending()
Path("lib/price.txt").write_text("10\n")

# A list that does not fit records nothing.
for bad, why in [([], "did not say"), (["lib/price.txt"], "which cites the rule"),
                 (reads + ["lib/none.txt"], "not a file or folder"), (reads + ["../x"], "not a file or folder")]:
    Path("src/x").write_text(str(bad))
    Path("lib/price.txt").write_text(f"{why} {len(bad)}\n")
    answer(reads=bad)
    out = validate()
    assert why in out and "nothing recorded" in out, (bad, out)
    assert [s for s, _ in pending()] != [], (bad, pending())

answer(touch="lib/price.txt")
out = validate()
assert "changed while the tests ran" in out, out
assert [s for s, _ in pending()] != []

answer(passed=False, reads=[])
validate()
assert [s for s, _ in pending()] == ["unmet"], pending()
answer()
validate()
assert pending() == [], pending()

# The results live apart from those a Probata that knows nothing of reads looks at.
refs = subprocess.run(["git", "ls-tree", "-r", "--name-only", "refs/probata/ledger"], capture_output=True, text=True).stdout.split()
assert any(k.endswith("unit.reads.json") for k in refs), refs
assert not any(k.endswith("unit.json") for k in refs), refs

code, out = run("validate", "--all", "--report", "report.json")
report = json.loads(Path("report.json").read_text())
assert report["results"][0]["reads"] == sorted(reads), report
code, out = run("validate", "--import", "report.json")
assert "imported" in out, out
Path("lib/price.txt").write_text("12\n")
code, out = run("validate", "--import", "report.json")
assert code != 0 and "stale result" in out, out
PY
