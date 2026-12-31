#!/usr/bin/env bash
# spec: protocol/teams-can-reuse-ci-results-and-combine-verification-history/merge-parallel-work
# spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches
# spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/a-rejection-survives-a-conflicting-approval
# spec: ledger/the-ledger-lives-outside-the-branches/results-never-touch-the-branch
# spec: ledger/the-ledger-lives-outside-the-branches/writing-shares-the-ledger
# spec: ledger/the-ledger-lives-outside-the-branches/a-write-without-the-network-keeps-its-result
# spec: ledger/the-ledger-lives-outside-the-branches/reading-needs-no-network
# spec: ledger/the-ledger-lives-outside-the-branches/a-pass-survives-squash-rebase-and-clean
# spec: ledger/the-ledger-lives-outside-the-branches/a-read-only-clone-reads-but-never-pushes
# Two clones of one bare remote write the ledger at the same time: it lives in refs/probata/ledger,
# each write fetches, joins and pushes it, and nothing reaches a branch.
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
import threading
import time
from pathlib import Path

PROBATA = sys.argv.pop()
work = Path(tempfile.mkdtemp())
ENV = dict(os.environ, HOME=str(work), GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="Ana", GIT_AUTHOR_EMAIL="ana@example.com",
           GIT_COMMITTER_NAME="Ana", GIT_COMMITTER_EMAIL="ana@example.com", RUNS=str(work / "runs.log"))
ENV.pop("PROBATA_OFFLINE", None)
ENV.pop("PROBATA_NO_SHARE", None)
REF = "refs/probata/ledger"
RECEIPT = "shop/receipt/reads-well"

SHOP = '''Feature: Shop

  Rule: Checkout

    @unit
    Scenario: Total
      When a basket is checked out
      Then the total includes every item

    @unit
    Scenario: Shipping
      When a basket ships
      Then shipping costs 5

  Rule: Receipt

    @capture
    Scenario: Reads well
      Criteria: the total is easy to find
      Evidence: shots/receipt.txt
      When an order is paid
      Then its receipt says the total
'''
PROJECT = '''[runner.unit]
path = "runner"
'''
RUNNER = '''#!/usr/bin/env python3
import json, os, sys
req = json.load(sys.stdin)
ids = sorted(c["id"] for c in req["checks"])
reply = {"protocol": "probata.methods/1"}
if req["request"] == "resolve":
    reply["tasks"] = [{"id": "batch", "satisfies": ids, "inputs": [], "payload": {}}]
else:
    with open(os.environ["RUNS"], "a") as log:
        log.writelines(i + "\\n" for i in ids)
    reply["results"] = [{"id": i, "passed": True, "detail": "ok"} for i in ids]
print(json.dumps(reply))
'''
FILES = {
    "specs/shop.feature": SHOP, "specs/probata.toml": PROJECT, "runner": RUNNER,
    "src/total.rs": "// " + "implements: shop\npub fn total() -> u32 { 3 }\n",
    "shots/receipt.txt": "Total: 3\n",
    "tests/shop_test.rs": "// spe" + "c: shop/checkout/total\n// spe" + "c: shop/checkout/shipping\n",
}


def fail(why):
    sys.exit(f"FAIL: {why}")


def git(cwd, *args, ok=True):
    p = subprocess.run(["git", *args], cwd=cwd, env=ENV, capture_output=True, text=True)
    if ok and p.returncode != 0:
        fail(f"git {args}: {p.stderr}")
    return p.stdout.strip()


def cli(cwd, expected, *args, env=None):
    p = subprocess.run([PROBATA, *args], cwd=cwd, env=env or ENV, capture_output=True, text=True)
    if p.returncode != expected:
        fail(f"probata {args} in {cwd.name} exited {p.returncode}, not {expected}:\n{p.stdout}\n{p.stderr}")
    return p


def runs():
    log = work / "runs.log"
    return log.read_text().split() if log.exists() else []


def entry(cwd, ref, key):
    return json.loads(git(cwd, "show", f"{ref}:{key}"))["entries"]


def lines(cwd, ref):
    """The lines of the runs in a ledger, one for each content a complete run passed at."""
    files = git(cwd, "ls-tree", "-r", "--name-only", ref, "_runs/").split()
    return [line for f in files for line in git(cwd, "show", f"{ref}:{f}").splitlines()]


def pending(cwd):
    p = subprocess.run([PROBATA, "validate", "--list", "--json"], cwd=cwd, env=ENV, capture_output=True, text=True)
    return sorted((i["kind"], i["subject"], i["state"]) for i in json.loads(p.stdout)["items"])


def judge(cwd, verdict, env=None):
    return cli(cwd, 0, "judge", RECEIPT, verdict, "--method", "capture", "--by", "agent", "--reasoning", "r", env=env)


remote = work / "remote.git"
git(work, "init", "-q", "--bare", "-b", "main", str(remote))
a = work / "a"
git(work, "init", "-q", "-b", "main", str(a))
for path, text in FILES.items():
    (a / path).parent.mkdir(parents=True, exist_ok=True)
    (a / path).write_text(text)
(a / "runner").chmod(0o755)
git(a, "add", "-A")
git(a, "commit", "-q", "-m", "shop")
git(a, "remote", "add", "origin", str(remote))
git(a, "push", "-q", "origin", "main")
b = work / "b"
git(work, "clone", "-q", str(remote), str(b))

# A clone that never wrote has not read the remote's ledger, and says so.
before = cli(b, 0, "status")
if "has not been read yet" not in before.stderr:
    fail(f"status of a new clone does not say the remote's ledger was not read: {before.stderr}")

# A runs the checks: the passes go to the ref and to the remote, never to the branch.
first_run = cli(a, 1, "validate")
if sorted(runs()) != ["shop/checkout/shipping[unit]", "shop/checkout/total[unit]"]:
    fail(f"the checks did not run once each: {runs()}")
if git(a, "status", "--porcelain"):
    fail(f"the work tree changed: {git(a, 'status', '--porcelain')}")
if not git(a, "ls-remote", str(remote), REF):
    fail(f"the ledger was not pushed: {first_run.stderr}")
if git(remote, "for-each-ref", "refs/heads/") != git(remote, "for-each-ref", "refs/heads/main"):
    fail("the ledger made a branch")

# B fetches before it runs anything: what A passed does not run again.
cli(b, 1, "validate")
if len(runs()) != 2:
    fail(f"B ran checks A had passed: {runs()}")
if pending(b) != [("judgment", RECEIPT, "missing")]:
    fail(f"B does not see A's passes: {pending(b)}")
if f"+{REF}:refs/probata/remotes/origin/ledger" not in git(b, "config", "--get-all", "remote.origin.fetch"):
    fail("the fetch refspec was not added")

# Each judges the same rule at the same fingerprint, offline: one met, one unmet.
offline = dict(ENV, PROBATA_OFFLINE="1")
judge(a, "met", env=offline)
judge(b, "unmet", env=offline)
if "not shared with origin yet" not in cli(a, 0, "status").stderr:
    fail("status does not say what is left to share")

# Both share at the same time. The remote holds A's push until B's has landed, however long B takes,
# and A finds the ref moved: it fetches, joins and pushes again.
hook = remote / "hooks/pre-receive"
hook.write_text(f'''#!/bin/sh
if [ ! -e "{work}/held" ]; then
  before=$(git rev-parse -q --verify {REF})
  touch "{work}/held"
  tries=0
  while [ "$(git rev-parse -q --verify {REF})" = "$before" ] && [ $tries -lt 300 ]; do
    tries=$((tries + 1))
    sleep 0.1
  done
fi
cat > /dev/null
''')
hook.chmod(0o755)
results = {}
def validate_all(name, clone):
    results[name] = subprocess.run([PROBATA, "validate", "--all"], cwd=clone, env=ENV, capture_output=True, text=True)
first = threading.Thread(target=validate_all, args=("a", a))
first.start()
for _ in range(200):
    if (work / "held").exists():
        break
    time.sleep(0.05)
else:
    fail("A never pushed")
validate_all("b", b)
first.join()
hook.unlink()
for name, p in results.items():
    if "could not share" in p.stderr or "kept changing" in p.stderr:
        fail(f"{name} did not share: {p.stderr}")
local_a = git(a, "rev-parse", REF)
if local_a != git(remote, "rev-parse", REF):
    fail("A's last push is not the remote's ledger")
if len(git(a, "rev-list", "--parents", "-n", "1", local_a).split()) != 3:
    fail("A did not join B's push before pushing again")

# The objection survives the approval on the same fingerprint, whichever came first, and the
# passes of both clones are kept.
git(b, "fetch", "-q")
for clone in (a, b):
    ref = REF if clone == a else "refs/probata/remotes/origin/ledger"
    verdicts = [e["verdict"] for e in entry(clone, ref, "shop/methods/receipt/reads-well/capture.json")]
    if verdicts != ["unmet"]:
        fail(f"unmet did not win in {clone.name}: {verdicts}")
if len(lines(a, REF)) != 1:
    fail(f"the line of the run was lost: {lines(a, REF)}")
if ("judgment", RECEIPT, "unmet") not in pending(b):
    fail(f"B does not read the joined objection: {pending(b)}")

# A branch: its checks pass and its diff holds the code only.
git(a, "checkout", "-q", "-b", "feature")
(a / "src/total.rs").write_text("// " + "implements: shop\npub fn total() -> u32 { 4 }\n")
git(a, "commit", "-q", "-am", "four")
cli(a, 1, "validate")
if sorted(runs()[-2:]) != ["shop/checkout/shipping[unit]", "shop/checkout/total[unit]"]:
    fail("the changed code did not reopen its checks")
if len(lines(a, REF)) != 2:
    fail(f"the branch's run took the place of the main branch's: {lines(a, REF)}")
git(a, "push", "-q", "origin", "feature")
changed = git(a, "diff", "--name-only", "main...feature").split()
if changed != ["src/total.rs"]:
    fail(f"the branch diff holds more than the code: {changed}")

# B reads A's new passes with a plain git fetch, and reading uses no network at all.
git(b, "fetch", "-q")
git(b, "checkout", "-q", "feature")
(work / "remote.git").rename(work / "away.git")
listed = pending(b)
(work / "away.git").rename(work / "remote.git")
if listed != [("judgment", RECEIPT, "unmet")]:
    fail(f"B does not see the branch's passes after git fetch: {listed}")
git(b, "checkout", "-q", "main")

# Squash and git clean -fdx: the content is the branch's, so nothing runs again and nothing is lost.
ran = len(runs())
git(a, "checkout", "-q", "main")
git(a, "merge", "-q", "--squash", "feature")
git(a, "commit", "-q", "-m", "four, squashed")
git(a, "clean", "-q", "-fdx")
cli(a, 1, "validate")
if len(runs()) != ran:
    fail(f"checks ran again after squash and clean: {runs()[ran:]}")
# A branch rebased on it is a new content: its tests run once, and no judgment reopens.
git(a, "checkout", "-q", "-b", "later", "HEAD~1")
(a / "README.md").write_text("Shop\n")
git(a, "add", "README.md")
git(a, "commit", "-q", "-m", "readme")
git(a, "rebase", "-q", "main")
cli(a, 1, "validate")
cli(a, 1, "validate")
if len(runs()) != ran + 2:
    fail(f"the complete run of the rebased branch did not run once: {runs()[ran:]}")
if pending(a) != [("judgment", RECEIPT, "unmet")]:
    fail(f"results were lost: {pending(a)}")

# Without the remote a write warns and keeps the result; the next write shares it.
(work / "remote.git").rename(work / "away.git")
gone = judge(a, "met")
(work / "away.git").rename(work / "remote.git")
if "could not share the ledger with origin" not in gone.stderr:
    fail(f"no warning without the remote: {gone.stderr}")
judge(a, "met")
if git(a, "rev-parse", REF) != git(remote, "rev-parse", REF):
    fail("the kept result was not shared by the next write")

# A read-only clone, as a CI whose token can only read: the remote takes no push to the ledger and
# logs every try. The clone reads what the others passed, runs only the rest, keeps what it records
# in its local ref and never tries to push.
pushes = work / "pushes.log"
hook.write_text(f'''#!/bin/sh
while read old new ref; do
  case "$ref" in
    refs/probata/*) echo "$ref" >> "{pushes}"; refused=1 ;;
  esac
done
[ -z "$refused" ]
''')
hook.chmod(0o755)
shared = git(remote, "rev-parse", REF)
ci = work / "ci"
git(work, "clone", "-q", str(remote), str(ci))
ran = len(runs())
cli(ci, 0, "validate", "--no-share")
if len(runs()) != ran:
    fail(f"the read-only clone ran checks the others had passed: {runs()[ran:]}")
git(ci, "checkout", "-q", "-b", "ci-change")
(ci / "src/total.rs").write_text("// " + "implements: shop\npub fn total() -> u32 { 5 }\n")
git(ci, "commit", "-q", "-am", "five")
no_share = dict(ENV, PROBATA_NO_SHARE="1")
changed = cli(ci, 0, "validate", env=no_share)
if sorted(runs()[ran:]) != ["shop/checkout/shipping[unit]", "shop/checkout/total[unit]"]:
    fail(f"the read-only clone did not run what changed: {runs()[ran:]}")
if "could not share" in changed.stderr or "read-only: nothing pushed to origin, " not in changed.stderr:
    fail(f"the read-only clone did not keep its passes quietly: {changed.stderr}")
if git(ci, "rev-parse", REF) == shared:
    fail("the read-only clone did not record its passes in its local ref")
if pending(ci) != []:
    fail(f"a later command of the read-only clone does not read its passes: {pending(ci)}")
status = cli(ci, 0, "status", env=no_share)
if "not shared with origin yet" in status.stderr or "never pushed to origin" not in status.stderr:
    fail(f"status of a read-only clone counts its files as waiting to be shared: {status.stderr}")
judge(ci, "met", env=no_share)
if pushes.exists():
    fail(f"the read-only clone tried to push: {pushes.read_text()}")
if git(remote, "rev-parse", REF) != shared:
    fail("the remote's ledger changed")

print("ok: both clones share one ledger in a ref, unmet wins, branches stay clean, nothing runs twice, a read-only clone never pushes")
PY
