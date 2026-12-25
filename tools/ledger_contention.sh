#!/usr/bin/env bash
# spec: ledger/the-ledger-lives-outside-the-branches/writing-shares-the-ledger [cli]
# spec: ledger/merging-branches-keeps-recent-passes-and-preserves-objections/keep-recent-passes-from-both-branches [cli]
# Many clones of one bare remote write the ledger at the same moment, and nothing is lost.
#
#   tools/ledger_contention.sh [N] [probata]     N clones, 40 by default, at most 50
#
# Two rounds, each with a real `probata validate` in every clone, all started together:
#   (a) each clone passes checks of its own: different ledger files;
#   (b) every clone passes the same checks at a fingerprint of its own, as many branches at once,
#       after the main branch passed them: the same line, where the ledger keeps the last KEEP_STATES.
# Then the clones whose results were not shared write again. Prints, for each round, the clones
# that gave up, the results lost, those newer states pushed out, the retries and the time each write
# took to share (from PROBATA_TIMING). Exits 1 when a result is lost, other than what newer states
# push out on purpose, when the line does not hold as many states as it can, or when the main branch's
# state is not in it.
set -euo pipefail
n=40
bin=probata
for arg in "$@"; do
  if [[ "$arg" =~ ^[0-9]+$ ]]; then n="$arg"; else bin="$arg"; fi
done
if [[ ! -x "$bin" ]]; then bin="$(command -v "$bin")"; fi
probata="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset BUILD_WORKING_DIRECTORY GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE PROBATA_OFFLINE PROBATA_NO_SHARE
python3 -I - "$probata" "$n" <<'PY'
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

PROBATA, N = sys.argv[1], int(sys.argv[2])
if not 2 <= N <= 50:
    sys.exit("N goes from 2 to 50: never more than 50 processes at once")
work = Path(tempfile.mkdtemp())
ENV = dict(os.environ, HOME=str(work), GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="Ana", GIT_AUTHOR_EMAIL="ana@example.com",
           GIT_COMMITTER_NAME="Ana", GIT_COMMITTER_EMAIL="ana@example.com", PROBATA_TIMING="1", RUNS=os.devnull)
for k in ("PROBATA_OFFLINE", "PROBATA_NO_SHARE"):
    ENV.pop(k, None)
REF = "refs/probata/ledger"
KEEP_STATES = 16

# The project of tools/ledger_sync_test.sh: two checks and a runner that passes them.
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
'''
PROJECT = '''[method.unit]

[runner.unit]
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


def project(total):
    return {
        "specs/shop.feature": SHOP, "specs/probata.toml": PROJECT, "runner": RUNNER,
        "src/total.rs": "// " + f"implements: shop\npub fn total() -> u32 {{ {total} }}\n",
        "tests/shop_test.rs": "// spe" + "c: shop/checkout/total [unit]\n// spe" + "c: shop/checkout/shipping [unit]\n",
    }


def fail(why):
    sys.exit(f"FAIL: {why}")


def git(cwd, *args):
    p = subprocess.run(["git", *args], cwd=cwd, env=ENV, capture_output=True, text=True)
    if p.returncode != 0:
        fail(f"git {args}: {p.stderr}")
    return p.stdout.strip()


def write(base, files):
    for path, text in files.items():
        (base / path).parent.mkdir(parents=True, exist_ok=True)
        (base / path).write_text(text)
        if path == "runner":
            (base / path).chmod(0o755)


def validate(clone, root, *extra, env=ENV):
    return subprocess.run([PROBATA, "validate", "--root", root, *extra], cwd=clone, env=env, capture_output=True, text=True)


def checks_pending(clone, root):
    """The checks of `root` not passed at their fingerprint, as this clone reads the ledger."""
    p = validate(clone, root, "--list", "--json", env=dict(ENV, PROBATA_OFFLINE="1"))
    return sorted(i["subject"] for i in json.loads(p.stdout)["items"] if i["kind"] == "test")


def on_remote_pending(clone, root):
    """The checks of `root` not passed on the remote: read with the local ref set to the remote's."""
    git(clone, "fetch", "-q", "origin", f"+{REF}:refs/probata/remotes/origin/ledger")
    mine = git(clone, "rev-parse", REF)
    theirs = git(remote, "rev-parse", REF)
    git(clone, "update-ref", REF, theirs)
    try:
        return checks_pending(clone, root)
    finally:
        git(clone, "update-ref", REF, mine)


def round_of(clones, roots, extra=()):
    """Every clone validates its root at the same moment; returns what each said."""
    barrier = threading.Barrier(len(clones))
    out = {}

    def one(i):
        barrier.wait()
        out[i] = validate(clones[i], roots[i], *extra)
    threads = [threading.Thread(target=one, args=(i,)) for i in clones]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    return out


def measure(said):
    """Retries and milliseconds to share, from the PROBATA_TIMING marks of each write."""
    retries, times, gave_up = [], [], []
    for i, p in said.items():
        if p.returncode == 2:
            fail(f"clone {i} could not validate:\n{p.stdout}\n{p.stderr}")
        marks = [l for l in p.stderr.splitlines() if l.startswith("timing: ledger")]
        at = lambda l: float(l.split("(total ")[1].split()[0])
        starts = [at(l) for l in marks if "share start" in l]
        ends = [at(l) for l in marks if "ledger shared" in l or "share end" in l]
        retries.append(sum("push behind" in l for l in marks))
        if starts and ends:
            times.append(ends[-1] - starts[0])
        if "kept changing" in p.stderr or "could not share" in p.stderr:
            gave_up.append(i)
    return retries, times, gave_up


def percentile(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(q * (len(xs) - 1))))] if xs else 0.0


remote = work / "remote.git"
git(work, "init", "-q", "--bare", "-b", "main", str(remote))
seed = work / "seed"
git(work, "init", "-q", "-b", "main", str(seed))
for i in range(N):
    write(seed / f"own/p{i:02}", project(3))
write(seed / "shared", project(3))
git(seed, "add", "-A")
git(seed, "commit", "-q", "-m", "projects")
git(seed, "remote", "add", "origin", str(remote))
git(seed, "push", "-q", "origin", "main")
clones = {}
for i in range(N):
    clones[i] = work / f"c{i:02}"
    git(work, "clone", "-q", str(remote), str(clones[i]))

rows = []


def report(name, said, roots, pending_before, keep_allowed):
    retries, times, gave_up = measure(said)
    # Results not shared: the clones that gave up write again, all at once.
    again = {i: clones[i] for i in gave_up}
    rounds = 0
    while again and rounds < 5:
        rounds += 1
        said2 = round_of(again, {i: roots[i] for i in again}, ("--all",))
        _, _, still = measure(said2)
        again = {i: clones[i] for i in still}
    lost, expelled = [], []
    for i in clones:
        missing = [c for c in pending_before[i] if c in on_remote_pending(clones[i], roots[i])]
        if not missing:
            continue
        here = checks_pending(clones[i], roots[i])
        for c in missing:
            if c in here and keep_allowed and i not in again:
                expelled.append((i, c))
            else:
                # Neither on the remote nor in the clone, or kept in the clone but never shared.
                lost.append((i, c))
    rows.append({
        "round": name, "clones": len(said), "gave up": len(gave_up), "lost": len(lost), "pushed out": len(expelled),
        "refused pushes": sum(retries), "most refused, one write": max(retries), "p50 ms": percentile(times, 0.5),
        "p95 ms": percentile(times, 0.95), "max ms": max(times) if times else 0.0, "extra rounds": rounds,
    })
    return lost, expelled


# (a) Each clone its own files.
own = {i: f"own/p{i:02}" for i in clones}
pending_a = {i: checks_pending(clones[i], own[i]) for i in clones}
said = round_of(clones, own)
lost_a, _ = report("(a) own files", said, own, pending_a, keep_allowed=False)

# (b) The main branch passes the shared checks, then every clone passes them on a branch of its own.
seed_said = validate(seed, "shared")
if "could not share" in seed_said.stderr:
    fail(f"the main branch's pass was not shared: {seed_said.stderr}")
for i in clones:
    git(clones[i], "checkout", "-q", "-b", f"branch{i:02}")
    (clones[i] / "shared/src/total.rs").write_text("// " + f"implements: shop\npub fn total() -> u32 {{ {100 + i} }}\n")
    git(clones[i], "commit", "-q", "-am", f"branch {i}")
shared = {i: "shared" for i in clones}
pending_b = {i: checks_pending(clones[i], "shared") for i in clones}
said = round_of(clones, shared)
lost_b, expelled_b = report("(b) same files", said, shared, pending_b, keep_allowed=True)
git(seed, "fetch", "-q", "origin", f"+{REF}:refs/probata/remotes/origin/ledger")
git(seed, "update-ref", REF, git(remote, "rev-parse", REF))
main_kept = not checks_pending(seed, "shared")
folder = "shared/_components-2/"
files = git(seed, "ls-tree", "-r", "--name-only", REF, folder).split()
held = [len(line.split()) - 1 for f in files for line in git(seed, "show", f"{REF}:{f}").splitlines()]

cols = list(rows[0].keys())
print(" | ".join(cols))
print(" | ".join("---" for _ in cols))
for r in rows:
    print(" | ".join(f"{r[c]:.0f}" if isinstance(r[c], float) else str(r[c]) for c in cols))
print(f"main branch's pass kept after (b): {'yes' if main_kept else 'no'}")
shutil.rmtree(work, ignore_errors=True)
problems = []
if lost_a or lost_b:
    problems.append(f"results lost: {lost_a + lost_b}")
if held != [min(KEEP_STATES, N + 1)]:
    problems.append(f"the line of the shared component holds {held} states")
if not main_kept:
    problems.append("the main branch's pass was pushed out")
if problems:
    fail("; ".join(problems))
print(f"ok: {N} clones wrote the ledger at once and nothing was lost")
PY
