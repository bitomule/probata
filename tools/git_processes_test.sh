#!/usr/bin/env bash
# A `git` first on PATH notes each time it is started: every command that reads the ledger starts as
# many git processes in a project of 40 rules as in one of 4, before and after the rules pass.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE PROBATA_OFFLINE PROBATA_NO_SHARE
python3 -I - "$probata" <<'PY'
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

PROBATA = sys.argv.pop()
GIT = shutil.which("git")
PROJECT = '[method.unit]\n\n[runner.unit]\npath = "runner"\n\n[method.look]\njudged = "agent"\n'
RUNNER = '''#!/usr/bin/env python3
import json, sys
req = json.load(sys.stdin)
ids = sorted(c["id"] for c in req["checks"])
reply = {"protocol": "probata.methods/1"}
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "all", "satisfies": ids, "inputs": [], "payload": {}}]
else:
    reply["results"] = [{"id": i, "passed": True, "detail": "ran"} for i in ids]
json.dump(reply, sys.stdout)
'''


def counts(work, rules):
    """The git processes of each command, in order, on a new project of `rules` rules."""
    root, remote, tools, log = work / f"shop-{rules}", work / f"remote-{rules}", work / f"bin-{rules}", work / f"git-{rules}.log"
    tools.mkdir()
    (tools / "git").write_text(f'#!/bin/sh\necho "$@" >> "{log}"\nexec "{GIT}" "$@"\n')
    (tools / "git").chmod(0o755)
    env = dict(os.environ, HOME=str(work), GIT_CONFIG_NOSYSTEM="1", PATH=f"{tools}:{os.environ['PATH']}")
    scenarios = "".join(f"\n    @unit @look\n    Scenario: Page {i}\n      Criteria: It reads well\n      When a buyer opens page {i}\n      Then it shows\n" for i in range(rules))
    marks = "".join(f"# {'spec'}: shop/pages/page-{i} [unit]\n" for i in range(rules))
    files = {"specs/probata.toml": PROJECT, "specs/shop/shop.feature": "Feature: Shop\n\n  Rule: Pages\n" + scenarios,
             "tests/pages.py": marks, "src/pages.py": f"# {'implements'}: shop\n", "runner": RUNNER}
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)
    (root / "runner").chmod(0o755)
    subprocess.run([GIT, "init", "-q", "--bare", str(remote)], check=True, env=env)
    subprocess.run([GIT, "init", "-q", str(root)], check=True, env=env)
    subprocess.run([GIT, "-C", str(root), "remote", "add", "origin", str(remote)], check=True, env=env)

    found = {}
    listing = [["validate", "--list"], ["status"], ["graph"], ["context", "--component", "shop"], ["context", "src/pages.py"]]
    for when, commands in [("before", listing), ("run", [["validate"], ["validate", "--all"]]), ("after", listing)]:
        for command in commands:
            log.write_text("")
            done = subprocess.run([PROBATA, *command], cwd=root, env=env, capture_output=True, text=True)
            assert done.returncode in (0, 1), f"{command}: {done.stdout}{done.stderr}"
            found[f"{when}: {' '.join(command)}"] = len(log.read_text().splitlines())
    ledger = subprocess.run([GIT, "-C", str(root), "ls-tree", "-r", "--name-only", "refs/probata/ledger"], check=True, env=env, capture_output=True, text=True).stdout
    assert ledger.count("_components-2/") == 1 and "/unit.json" not in ledger, f"{rules} rules of one component, but the ledger holds:\n{ledger}"
    return found


with tempfile.TemporaryDirectory() as folder:
    few, many = (counts(Path(folder), rules) for rules in (4, 40))
print("\n".join(f"{n:3} {many[command]:3}  {command}" for command, n in few.items()))
grown = [command for command in few if many[command] != few[command]]
assert not grown, f"more git processes with more rules: {grown}"
assert all(few.values()), "the git on PATH was not the one Probata started"
print("git processes ok")
PY
