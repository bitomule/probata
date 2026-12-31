#!/usr/bin/env bash
# spec: runtime/a-merge-is-validated-before-it-happens/what-two-branches-cross-is-pending-in-their-merge
# spec: runtime/a-merge-is-validated-before-it-happens/what-is-pending-runs-on-the-merge
# spec: runtime/a-merge-is-validated-before-it-happens/a-conflict-is-an-error
# spec: runtime/a-merge-is-validated-before-it-happens/two-branches-that-do-not-cross-need-no-run-of-their-merge
# Branches that passed on their own, merged by `validate --merge-with`: what they cross is listed
# and run on the merge, and no branch, index or work tree changes.
set -euo pipefail
bin="${1:-probata}"
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE PROBATA_OFFLINE PROBATA_NO_SHARE
python3 -I - "$probata" <<'PY'
import json
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

PROBATA = sys.argv.pop()

FEATURE = '''Feature: {title}

  Rule: Orders

    @unit
    Scenario: Total
      When an order is totalled
      Then it is right
'''
# A check passes unless the files of its component add up to more than four.
RUNNER = '''#!/usr/bin/env python3
import json, os, pathlib, re, sys
req = json.load(sys.stdin)
ids = sorted(c["id"] for c in req["checks"])
reply = {"protocol": "probata.methods/1"}
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "batch", "satisfies": ids, "inputs": [], "payload": {}}]
else:
    closed = pathlib.Path(".probata/closed")
    if not closed.exists():
        closed.mkdir(parents=True)
        (closed / "file").write_text("")
        closed.chmod(0o500)
    with open(os.environ["RUNS"], "a") as log:
        log.writelines(f"{i} {os.getcwd()}\\n" for i in ids)
    def total(component):
        return sum(int(n) for f in pathlib.Path("src").glob(f"{component}_*.rs") for n in re.findall(r"= (\\d+)", f.read_text()))
    reply["results"] = [{"id": i, "passed": total(i.split("/")[0]) <= 4, "detail": "added"} for i in ids]
print(json.dumps(reply))
'''


def source(component, n):
    return f"// {'implements'}: {component}\nconst N: u32 = {n};\n"


FILES = {
    "specs/probata.toml": '[runner.unit]\npath = "runner"\n',
    "specs/shop.feature": FEATURE.format(title="Shop"), "specs/shop.toml": 'depends = ["pay"]\n',
    "specs/pay.feature": FEATURE.format(title="Pay"),
    "runner": RUNNER, ".gitignore": ".probata/\n",
    "src/shop_a.rs": source("shop", 1), "src/shop_b.rs": source("shop", 1),
    "src/pay_a.rs": source("pay", 1), "src/pay_b.rs": source("pay", 1),
    "tests/shop.rs": f"// {'spec'}: shop/orders/total\n", "tests/pay.rs": f"// {'spec'}: pay/orders/total\n",
}

PROJECT_APART = 'global = ["lock.toml"]\n\n[runner.load]\npath = "runner"\ninputs = ["load.cfg", "load/*"]\n\n[runner.unit]\npath = "runner"\n'
APART = {
    "specs/probata.toml": PROJECT_APART, "lock.toml": "v1\n", "load.cfg": "v1\n", "load/more.cfg": "v1\n", "docs/pay.json": "{}\n",
    "specs/pay.toml": '[boundary.paying]\ntitle = "Paying"\nconsumers = ["shop"]\noperations = ["total"]\ncontract = "docs/pay.json"\ncompatibility = "Fields are only added"\n',
    "specs/load.feature": "Feature: Load\n\n  @load\n  Scenario: Many orders\n    When many orders arrive\n    Then all are kept\n",
    "tests/load.rs": f"// {'spec'}: load/many-orders\n",
}


def fail(why):
    sys.exit(f"FAIL: {why}")


def expect(what, found, wanted):
    if found != wanted:
        fail(f"{what}: {found}, not {wanted}")


class Project:
    def __init__(self, work, below=""):
        self.work, self.top, self.temp = work, work / "shop", work / "temp"
        self.root = self.top / below
        self.temp.mkdir(parents=True)
        self.env = dict(os.environ, HOME=str(work), GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="Ana", GIT_AUTHOR_EMAIL="ana@example.com",
                        GIT_COMMITTER_NAME="Ana", GIT_COMMITTER_EMAIL="ana@example.com", RUNS=str(work / "runs.log"), TMPDIR=str(self.temp))
        for name, text in FILES.items():
            self.write(name, text)
        (self.root / "runner").chmod(0o755)
        self.git("init", "-q", "-b", "main")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "shop")
        self.cli(0, "validate")
        self.cli(0, "validate", "--list")

    def write(self, name, text):
        (self.root / name).parent.mkdir(parents=True, exist_ok=True)
        (self.root / name).write_text(text)

    def git(self, *args):
        p = subprocess.run(["git", *args], cwd=self.top, env=self.env, capture_output=True, text=True)
        if p.returncode != 0:
            fail(f"git {args}: {p.stderr}")
        return p.stdout.strip()

    def cli(self, expected, *args):
        p = subprocess.run([PROBATA, *args], cwd=self.root, env=self.env, capture_output=True, text=True)
        if p.returncode != expected:
            fail(f"probata {args} exited {p.returncode}, not {expected}:\n{p.stdout}\n{p.stderr}")
        return p

    def items(self, *args):
        p = subprocess.run([PROBATA, *args, "--json"], cwd=self.root, env=self.env, capture_output=True, text=True)
        return json.loads(p.stdout)["items"]

    def pending(self, *args):
        return sorted((i["kind"], i["subject"]) for i in self.items("validate", "--list", *args))

    def branch(self, name, files):
        """A branch of main with every check passed."""
        self.git("checkout", "-q", "-b", name, "main")
        for file, text in files.items():
            self.write(file, text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", name)
        subprocess.run([PROBATA, "validate"], cwd=self.root, env=self.env, capture_output=True)
        expect(f"what {name} leaves on its own", self.pending(), [])

    def runs(self):
        log = self.work / "runs.log"
        lines = log.read_text().splitlines() if log.exists() else []
        log.write_text("")
        return [line.split(" ", 1) for line in lines]

    def seen(self):
        """What the command must leave as it was."""
        index = (self.top / ".git/index").read_bytes()
        return self.git("status", "--porcelain"), self.git("for-each-ref", "refs/heads"), self.git("rev-parse", "HEAD"), index, self.git("worktree", "list")


def crossing(work, below):
    p = Project(work, below)
    p.branch("first", {"src/shop_a.rs": source("shop", 2)})
    p.branch("second", {"src/shop_b.rs": source("shop", 2)})
    p.branch("other", {"src/pay_a.rs": source("pay", 2)})
    p.branch("rule", {"specs/shop.feature": FEATURE.format(title="Shop").replace("it is right", "it is exact")})
    p.branch("breaks", {"src/shop_b.rs": source("shop", 3)})
    p.branch("conflicts", {"src/shop_a.rs": source("shop", 3)})
    p.git("checkout", "-q", "first")
    p.runs()
    before = p.seen()

    # Nothing of `main` that `first` does not have, and a change to a component nobody else touched.
    expect("a merge with what the branch has", p.pending("--merge-with", "main"), [])
    p.cli(0, "validate", "--merge-with", "main")
    p.git("checkout", "-q", "other")
    p.branch("pay-too", {"tests/pay.rs": FILES["tests/pay.rs"] + "// twice\n"})
    p.git("checkout", "-q", "first")
    p.runs()

    # The same component on both sides: both passed, and their merge never ran.
    listed = p.cli(1, "validate", "--list", "--merge-with", "second")
    if "run      missing complete" not in listed.stdout or "shop/orders/total" in listed.stdout:
        fail(f"the run of the merge is not the one item listed: {listed.stdout}{listed.stderr}")
    crossed = p.pending("--merge-with", "second")
    expect("what two branches of one component cross", crossed, [("run", "complete")])
    expect("what branches of two components cross", p.pending("--merge-with", "other"), [])
    # One changes a rule, the other the code of a component it depends on: no component changed twice.
    p.git("checkout", "-q", "rule")
    expect("what a dependency crosses", p.pending("--merge-with", "other"), [])
    p.cli(0, "validate", "--merge-with", "other")
    p.git("checkout", "-q", "first")
    expect("what listing ran", p.runs(), [])

    # A conflict runs nothing and names the file.
    conflict = p.cli(2, "validate", "--merge-with", "conflicts")
    if "src/shop_a.rs" not in conflict.stderr or conflict.stdout:
        fail(f"the conflict does not name its file: {conflict.stdout}{conflict.stderr}")
    p.cli(2, "validate", "--merge-with", "nowhere")
    p.cli(2, "validate", "--merge-with")
    p.cli(2, "validate", "--merge-with", "--list")
    p.cli(2, "validate", "--merge-with", "main", "--report", "report.json")
    expect("what a refused merge ran", p.runs(), [])

    # What the work tree has and no commit does is not in the merge, and stays.
    p.write("src/shop_a.rs", source("shop", 9))
    edited = p.cli(0, "validate", "--merge-with", "second")
    if "without the changes not committed" not in edited.stderr:
        fail(f"nothing says the edit is not in the merge: {edited.stderr}")
    expect("the edit", (p.root / "src/shop_a.rs").read_text(), source("shop", 9))
    p.write("src/shop_a.rs", source("shop", 2))
    ran = p.runs()
    expect("what ran on the merge", [check for check, _ in ran], ["pay/orders/total[unit]", "shop/orders/total[unit]"])
    if str(p.top) in ran[0][1] or not ran[0][1].startswith(str(p.temp.resolve())):
        fail(f"the check ran in {ran[0][1]}, not in a temporary checkout")
    expect("what is left in the temporary folder", list(p.temp.iterdir()), [])
    if not (p.root / ".probata/runs/merge/results.json").is_file():
        fail("the results of the run were not kept")
    p.git("update-index", "-q", "--refresh")
    expect("the branches and the worktrees", (p.seen()[0], p.seen()[2], p.seen()[4]), (before[0], before[2], before[4]))

    # It passed at the state the merge has: once merged, no test is left and none runs again.
    p.git("checkout", "-q", "-b", "merged")
    p.git("merge", "-q", "--no-edit", "second")
    expect("what is left once merged", p.pending(), [])
    p.cli(0, "validate")
    expect("what ran again after merging", p.runs(), [])

    # From a hook of a commit, git names its own index: the commit still holds what was edited.
    p.git("checkout", "-q", "first")
    p.git("branch", "-q", "third", "second")
    hook = p.top / ".git/hooks/pre-commit"
    hook.parent.mkdir(exist_ok=True)
    hook.write_text(f'#!/bin/sh\ncd "{p.root}" && exec "{PROBATA}" validate --all --merge-with third >/dev/null\n')
    hook.chmod(0o755)
    p.git("checkout", "-q", "-b", "hooked")
    p.write("src/pay_b.rs", source("pay", 2))
    p.git("commit", "-q", "-am", "from a hook")
    hook.unlink()
    changed = p.git("diff", "--name-only", "first", "hooked")
    expect("what a commit with the hook holds", [changed, p.git("status", "--porcelain")], [str((p.root / "src/pay_b.rs").relative_to(p.top)), ""])
    p.runs()

    # Each passes alone and their merge does not: it is not zero, now nor when asked again.
    p.git("checkout", "-q", "first")
    broken = p.cli(1, "validate", "--merge-with", "breaks", "--json")
    expect("the check of a merge that breaks", [(r["check"], r["passed"]) for r in json.loads(broken.stdout)["ran"]], [("pay/orders/total[unit]", True), ("shop/orders/total[unit]", False)])
    expect("what is left after a failure", list(p.temp.iterdir()), [])
    unmet = [i["state"] for i in p.items("validate", "--list", "--merge-with", "breaks") if i["kind"] == "test"]
    expect("the state of the failed check", unmet, ["unmet"])


def apart(work):
    """Two components with nothing in common: their merge has nothing pending."""
    p = Project(work)
    p.git("checkout", "-q", "main")
    for name, text in APART.items():
        p.write(name, text)
    p.git("add", "-A")
    p.git("commit", "-q", "-m", "apart")
    p.cli(0, "validate")
    p.branch("first", {"src/shop_a.rs": source("shop", 2)})
    p.branch("second", {"src/pay_a.rs": source("pay", 2)})
    p.runs()
    clean = p.cli(0, "validate", "--merge-with", "first")
    if "clean" not in clean.stdout:
        fail(f"branches that do not cross are not clean: {clean.stdout}")
    p.cli(0, "validate", "--list", "--merge-with", "first")
    expect("what ran for branches that do not cross", p.runs(), [])

    # What crosses without one component changed on both sides.
    run = [("run", "complete")]
    p.branch("global", {"lock.toml": "v2\n"})
    p.branch("runner", {"runner": RUNNER + "# again\n"})
    p.branch("settings", {"specs/probata.toml": PROJECT_APART + 'timeout = "9min"\n'})
    p.branch("contract", {"docs/pay.json": '{"total": 1}\n'})
    p.branch("slow", {"load.cfg": "v2\n"})
    p.git("checkout", "-q", "-b", "never-ran", "main")
    p.write("src/pay_b.rs", source("pay", 2))
    p.git("commit", "-q", "-am", "never ran")
    p.git("checkout", "-q", "first")
    for other, wanted in [("global", run), ("runner", run), ("settings", run), ("contract", run), ("never-ran", []), ("slow", [])]:
        found = [i for i in p.pending("--merge-with", other) if i[0] == "run"]
        expect(f"the runs of a merge with {other}", found, wanted)
    p.git("checkout", "-q", "never-ran")
    expect("a branch with no green run", p.pending("--merge-with", "first"), run)

    # A run apart is listed when the merge holds another set of its files than either side passed with.
    p.branch("slow-too", {"load/more.cfg": "v2\n"})
    expect("a run apart both sides changed", p.pending("--merge-with", "slow"), [("run", "load")])

    # Once merged, the content is not verified until a run passes at it.
    p.git("checkout", "-q", "second")
    p.git("merge", "-q", "--no-edit", "first")
    expect("what is left once merged", p.pending(), run)
    p.cli(0, "validate")
    expect("what is left after its run", p.pending(), [])


with tempfile.TemporaryDirectory() as folder:
    projects = [(crossing, "top", ""), (crossing, "below", "apps/shop"), (apart, "apart")]
    with ThreadPoolExecutor() as pool:
        for done in [pool.submit(check, Path(folder) / name, *below) for check, name, *below in projects]:
            done.result()
print("merge-with ok")
PY
