#!/usr/bin/env bash
# spec: protocol/teams-can-reuse-ci-results-and-combine-verification-history/merge-parallel-work [cli]
# Two branches run the same method and judge the same rule in parallel; git merges them through
# `probata merge-ledger` with no conflict, keeping both passes, and `unmet` wins on one fingerprint.
set -euo pipefail
probata="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export HOME="$work" GIT_CONFIG_NOSYSTEM=1 GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
cd "$work"
git init -q -b main repo && cd repo

fail() { echo "FAIL: $*" >&2; exit 1; }

"$probata" register-merge-driver "$probata" >/dev/null
grep -qx '.probata/ledger/\*\* merge=probata-ledger' .gitattributes || fail ".gitattributes does not route the ledger"
[ "$(git config --local merge.probata-ledger.driver)" = "$probata merge-ledger %O %A %B %P" ] || fail "driver not registered"

mkdir -p .probata/ledger/c/methods/r .probata/ledger/c/composition
checks=.probata/ledger/c/methods/r/unit.json
judged=.probata/ledger/c/composition/r.json
pass() { printf '{"fingerprint":"%s","verdict":"met","evidence":[]}' "$1"; }
printf '{"format":1,"entries":[%s]}\n' "$(pass base)" > "$checks"
printf '{"format":1,"entries":[{"fingerprint":"f0","verdict":"met","evidence":[]}]}\n' > "$judged"
git add -A && git commit -qm base

git checkout -qb a
printf '{"format":1,"entries":[%s,%s]}\n' "$(pass a1)" "$(pass base)" > "$checks"
printf '{"format":1,"entries":[{"fingerprint":"f1","verdict":"met","evidence":["blake3:a"]},{"fingerprint":"f0","verdict":"met","evidence":[]}]}\n' > "$judged"
git commit -qam "a verifies"

git checkout -q main && git checkout -qb b
printf '{"format":1,"entries":[%s,%s]}\n' "$(pass b1)" "$(pass base)" > "$checks"
printf '{"format":1,"entries":[{"fingerprint":"f1","verdict":"unmet","evidence":["blake3:b"]},{"fingerprint":"f0","verdict":"met","evidence":[]}]}\n' > "$judged"
git commit -qam "b verifies"

git merge -q --no-edit a || fail "git stopped on the ledger"
[ -z "$(git diff --name-only --diff-filter=U)" ] || fail "conflicts left"

passes="$(tr -d ' \n' < "$checks" | grep -o '"fingerprint":"[a-z0-9]*"' | tr -d '\n')"
[ "$passes" = '"fingerprint":"b1""fingerprint":"a1""fingerprint":"base"' ] || fail "passes not joined: $passes"
grep -q '"verdict": "unmet"' "$judged" || fail "unmet did not win: $(cat "$judged")"
grep -q 'blake3:a' "$judged" && grep -q 'blake3:b' "$judged" || fail "evidence of both sides not kept"

# An unreadable side is not joined: git reports the conflict instead of losing either version.
git checkout -qb c main
printf 'not json\n' > "$checks"
git commit -qam "c breaks the ledger"
if git merge -q --no-edit a 2>/dev/null; then fail "an unreadable ledger was merged"; fi
git diff --name-only --diff-filter=U | grep -Fxq "$checks" || fail "expected an unresolved method ledger"
git merge --abort

echo "ok: no conflicts, both passes kept, unmet wins, unreadable side refused"
