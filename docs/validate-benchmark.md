# How long validation takes

`tools/validate_bench.rs` makes a project of the size asked for and times a real `probata validate --list`
on it. It is run by hand:

```sh
bazelisk run -c opt //:validate_bench -- --checks 1000 --dir <folder>
bazelisk run -c opt //:validate_bench -- --checks 100000 --dir <folder>
bazelisk run -c opt //:validate_bench -- --checks 1000000 --dir <folder> --allow-million
```

It first says the disk it needs and refuses to start unless half as much again is free. Everything it
makes is in one new folder inside `--dir`, removed when it ends or fails. If it is interrupted, remove
`probata-bench-…` there by hand. The case of a million writes some 310,000 files, and as many again in a second
worktree, and uses gigabytes of memory: do not start it on a machine others are using.

`--phases` prints how long each phase takes, and `--runs` how many times the runs after a change are
repeated (5).

## The project

- 20 checks per component, all of one runner; one component in four depends on another.
- Five annotated files per component, two of code and three of tests, of 2 KB.
- A ledger with the line of the complete run, passed at the content of the project.

## What it measures

| Measure | What it is |
| --- | --- |
| first time | the clone holds nothing of earlier validations |
| new worktree | the first validation in a worktree added to a clone that validated before |
| one change | after a change to one code file; the median of the runs |
| ledger | the bytes of the files of `refs/probata/ledger` |

The disk's own cache is warm in all of them, since the project was just written.

## Targets

| Checks | First time | New worktree | One change | Ledger |
| --- | --- | --- | --- | --- |
| 1,000 | 1 s | 0.3 s | 0.1 s | 1 KB |
| 100,000 | 30 s | 2 s | 0.3 s | 1 KB |
| 1,000,000 | 5 min | 10 s | 1 s | 1 KB |

It marks each one missed and then exits 1. It also prints, without a target, the time with nothing
changed and after a change to a spec, which validates the whole project.

With a million checks, listing what changed makes git look at every tracked file and Probata list every
folder. Git's file system monitor (`git config core.fsmonitor true`) spares the first.
