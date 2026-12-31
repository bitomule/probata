@bazel
Feature: Ledger

  Scenario: Every program that links Probata reads the same ledger
    When Two programs record and read the same ledger, and another dependency of one of them turns on serde_json's `preserve_order` feature
    Then Both compute the same fingerprints and write the same ledger bytes, so what one records as valid the other reads as valid: every fingerprint digests JSON with the keys of each object sorted at every depth and arrays in their order

  Scenario: A component keeps the last states its tests passed at
    When Every check that tests prove in a component has passed at the component's present state
    Then The component has one line in the ledger, its name and the last sixteen states it passed at, newest first, in one of 256 files chosen by its name. A check has no record of its own there and no list of what it rests on. While a check of the component has not passed there is no line for that state, and a failure at a state takes that state out of the line. Going back to a state the line keeps runs nothing.

  Scenario: A target keeps the last fingerprints it passed at
    When A runner says which of its targets passed or failed, each at a fingerprint of everything it depends on
    Then The ledger keeps one line per target of that runner, with the last sixteen fingerprints it passed at, newest first, whichever clone or operating system ran it. Runners that run the same installed extension share the lines. A failure writes no pass and takes its fingerprint out of the line. When a line has no room the oldest goes. Two clones are joined as the lines of components are.

  Scenario: The state of the default branch is never pushed out
    When A line has no room, because a component passed at a new state or two clones are joined
    Then Take out the oldest state other than the one the component has on the default branch, worked out from that branch's last commit without touching the work tree, the index or a ref. The branch is the one the remote answers, else the one this clone last fetched, and without a remote main, master or the only branch. When it cannot be told, take no state out: say so, keep the new state in this clone and do not push the join. While every line has room, none of this is worked out.

  Scenario: A ledger of an earlier version carries over
    When A ledger that holds one file for each check a test proves is read by this version
    Then Nothing that had passed reopens. The next command that records results writes the line of each component whose checks all hold and removes the files of its checks once its line holds sixteen states. The reviews of groups that versions before 0.13 recorded stay as they are and count for nothing, met or unmet.

  Rule: The ledger lives outside the branches

    Scenario: Results never touch the branch
      When A project in a Git work tree records a result
      Then Write it with a commit of its own to the ref refs/probata/ledger, whose tree holds the ledger files below the root's path, and never to the work tree, the index, HEAD or a branch, so no pull request shows it.

    Scenario: Writing shares the ledger
      When A command that records results ends in a clone with a remote, and another clone pushed to the same ledger in between
      Then Fetch the remote's ledger, join it file by file against their common base, commit with a compare-and-swap of the local ref and push fast-forward. When the remote moved again, fetch, join and push again after a random wait that grows with each try, up to a second, eight times at most, never forced. Before it runs checks, validate reads the remote's ledger, so what a teammate passed does not run again.

    Scenario: A write without the network keeps its result
      When The remote cannot be reached or refuses the push, or the command runs with --offline or PROBATA_OFFLINE=1
      Then Say so on stderr, keep the commit in this clone and share it with the next write. The command does not fail for it.

    Scenario: A read-only clone reads but never pushes
      When A command that records results runs with --no-share or PROBATA_NO_SHARE=1, as in a CI whose token can only read
      Then Fetch the remote's ledger first, so what a teammate passed does not run again, and commit what the command records to the local ref only, so later commands of the same clone read it. Never try to push, say so in one line on stderr, and do not let status count those files as waiting to be shared. The command does not fail for it.

    Scenario: Only the files asked for are read
      When A command looks at a few files of a ledger that holds thousands, its own or the remote's
      Then Read those files and no other, and when two clones are joined, only the files that differ. A program that reads many projects holds what it asked for and not the whole ledger.

    Scenario: Reading needs no network
      When status, context, graph or validate --list read the ledger
      Then Join the local ref with the remote's copy that a plain git fetch brings once Probata has written in the clone, without the network. status says on stderr how many files are not shared yet, and that the remote's ledger has not been read in a clone that never wrote.

    Scenario: A pass survives squash, rebase and clean
      When A branch is squashed or rebased, or the work tree is cleaned with git clean -fdx
      Then Keep every result: a pass holds for any commit whose content gives the same fingerprint, so nothing runs again.

    Scenario: A project outside Git keeps its folder
      When The project is not in a Git work tree
      Then Keep the ledger in the folder .probata/ledger with the same files, behind the same interface: read, write, move a prefix.

  Rule: Merging branches keeps recent passes and preserves objections

    Scenario: Keep recent passes from both branches
      When Two clones recorded passes in the same ledger file since their common base
      Then Alternate entries from the two histories, starting with ours and reading each newest first. A judgment, a review or a check of a convention keeps the first sixty-four distinct fingerprints at most, and the line of a component the first sixteen states, the default branch's always among them. Lines of different components never affect each other, and a state one clone took out since the common base stays out.

    Scenario: A rejection survives a conflicting approval
      When One clone accepts the evidence and another rejects it for the same fingerprint
      Then Keep one unmet verdict and preserve evidence from both clones, regardless of which shared first.

    Scenario: Refuse unknown ledger fields
      When Either side of a ledger file to join contains an unrecognised field, another format or a verdict Probata does not know
      Then Do not join them: keep this clone's version, say which file was not joined, and keep the other in the history of the ref.
