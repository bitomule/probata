# Many clones writing the ledger at once

Every `validate`, `judge` and `rename` that records a result shares the ledger: it fetches
`refs/probata/ledger`, joins it file by file and pushes fast-forward, again when someone pushed in
between ([reference §14](reference.md), *The ledger in git*).

> The tables below were measured before 0.9, when each test had a ledger file that kept 64
> fingerprints. Since 0.10 a component has one line with its last sixteen states: see
> [the last section](#since-09-one-line-per-component).
 This page measures what happens when
many clones do it at the same moment, and how the number of retries, the wait between them and the
fingerprints kept per file (`KEEP`) were chosen.

## Method

`tools/ledger_contention.sh [N] [probata]` makes a bare remote and N clones (40 by default, at most
50) in a temporary folder, and starts a real `probata validate` in every clone at the same moment,
behind a barrier. Two rounds:

- **(a) own files.** Each clone passes the checks of a project of its own, so each writes different
  ledger files.
- **(b) same files.** The main branch passes the checks of one project first; then every clone
  passes the same checks on a branch of its own, with different code, so every clone writes a new
  state into the same line, as many branches verifying at once.

After each round, the clones whose results were not shared write again (`validate --all`), all
together, up to five extra rounds. Then, for every clone, it reads the remote's ledger and the
clone's own, without the network:

| Column | What it counts |
| --- | --- |
| gave up | clones whose write said the remote kept changing (or could not be reached) in the first round |
| lost | results neither on the remote nor in the clone, or still only in the clone after the extra rounds |
| pushed out (by `KEEP`) | results of clones that shared, pushed out because the ledger already held as many newer ones as it keeps |
| refused pushes | pushes the remote refused because another clone pushed first (`PROBATA_TIMING` marks `ledger push behind`) |
| p50 / p95 / max ms | time from the start of sharing to its end, per write (`PROBATA_TIMING`) |
| extra rounds | rounds of writing again until every result was shared |

It exits 1 when a result is lost, other than what newer ones push out on purpose, or when the line of
the shared component does not hold sixteen states after (b), or one for each clone and the main branch's when they are fewer, or
when the main branch's is not among them. `bazelisk test //:ledger_contention_test` runs it with 8 clones;
the 40-clone run is by hand:

```sh
bazelisk build //:probata
tools/ledger_contention.sh 40 .bazel-links/bazel-bin/probata
```

The numbers below come from one laptop (Apple silicon), the remote on the local disk. Every write
of a round starts in the same few milliseconds, which is far harsher than a team: they show the
worst case, not a usual day.

## Before: 3 retries, no wait, 32 fingerprints

| round | clones | gave up | lost | pushed out by KEEP | refused pushes | most refused, one write | p50 ms | p95 ms | max ms | extra rounds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| (a) own files | 40 | 26 | 10 | 0 | 115 | 4 | 1669 | 2087 | 2186 | 5 |
| (b) same files | 40 | 28 | 4 | 12 | 127 | 4 | 5557 | 6408 | 6633 | 5 |

The main branch's pass was pushed out in (b).

Retrying at once, the clones that collided collide again: two thirds give up, and five extra rounds
still leave results only in their clones (lost by the definition above, though the next write of
each clone would share them). With 40 new fingerprints in one file, 32 keeps the newest and drops
the main branch's pass, the oldest.

## Wait between retries

Retrying with a random wait spreads the clones: before retry `k` (from 0) a write waits a random
time between half and all of `min(50 ms × 2^k, 1 s)`. With 8 retries a write waits under 5 s in all.

With 8 retries and the wait, still 32 fingerprints:

| round | clones | gave up | lost | pushed out by KEEP | refused pushes | most refused, one write | p50 ms | p95 ms | max ms | extra rounds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| (a) own files | 40 | 19 | 0 | 0 | 243 | 9 | 8628 | 10587 | 11115 | 2 |
| (b) same files | 40 | 18 | 0 | 16 | 255 | 9 | 13364 | 14358 | 14613 | 2 |

The main branch's pass was pushed out in (b).

Nothing is lost: every clone that gave up shares with its next write, at most two rounds later. A
write takes longer, because 40 pushes to one ref go one at a time whatever the client does; the cap
on waiting keeps a single write from hanging. The main branch's pass still goes: the wait does not
change how many fingerprints a file keeps.

## After: 8 retries, the wait, 64 fingerprints

The passes of 40 branches pushed out the main branch's, which is the pass every new branch starts
from, so `KEEP` went from 32 to 64:

| round | clones | gave up | lost | pushed out by KEEP | refused pushes | most refused, one write | p50 ms | p95 ms | max ms | extra rounds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| (a) own files | 40 | 14 | 0 | 0 | 213 | 9 | 7222 | 8796 | 8802 | 2 |
| (b) same files | 40 | 19 | 0 | 0 | 246 | 9 | 10425 | 11915 | 12361 | 2 |

The main branch's pass is kept after (b).

## Since 0.10: one line per component

The tests of a component have one line with the last sixteen states they all passed at, so the ledger
stays small whatever the number of tests. Clones that verify different components change different
lines, and never push each other out. Clones that verify different code of the same component share its
line: after sixteen newer states an older one is gone, and whoever needs it runs the tests of that component
again; no result is wrong for it. The state of the default branch never goes for a newer one
([reference §14](reference.md), *The state of the default branch*).

Judgments, composition reviews and the checks of conventions keep 64 fingerprints each, as before.

## What it means

- No result is lost: a write that did not get through keeps its commit in the clone and the next
  write shares it.
- The main branch's pass of a component stays however many branches verify their own changes to it. The
  line keeps the last fifteen of theirs; a judgement has no such exception, and keeps the last 64 of all.
- A CI that only reads the ledger (`PROBATA_NO_SHARE=1`) adds no writes at all
  ([guide](guide.md), *The ledger in CI*).
