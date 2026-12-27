<!-- spec: verification/a-rule-is-proved-by-tests-judgments-or-both -->

# What Probata is for

People own the specification. An agent should be able to build a replacement
from it, and an existing consumer should be able to tell whether the replacement
still honours the same promises. This is the design goal and the test for new
language features. The current prototype has yet to pass that test.

## Principles

1. **Human ownership.** A person can read a promise, challenge it, edit it and
   see the impact. Keep the important decisions visible without reading code.
2. **Specs before code.** A valid product design can exist without source
   files, a build system, installed extensions or an agent. A missing proof
   stays visible without making the intent invalid.
3. **Several levels of detail.** A client can move from a product capability
   through its rules to individual checks and evidence. Use the same identities
   and relationships for a tree, table, Mermaid diagram or change review.
   A client can label an interpretation separately from an observed fact.
4. **Describe the whole product.** Include behaviour, failure modes, data,
   design, architecture, required technology, distribution and quality goals.
   For a performance promise, name the workload, environment, metric, threshold
   and measurement method. A vague aspiration stays an open question.
5. **Leave implementation choices open.** Specify the constraints a replacement
   must meet. Name an algorithm, library or layout only when changing it would
   break an explicit requirement. Ask what would fail for a consumer or owner
   if an alternative were used. Leave the choice to the implementer otherwise.
6. **Stable boundaries.** State what consumers may rely on and who can change
   shared data. Keep internal decomposition replaceable. See
   [boundaries](boundaries.md).
7. **Verifiable promises.** Authors choose what proves a rule: tests, judgments or both. Implementers
   choose cases and assertions. All of it must pass.
   People or agents assess whether their combined evidence supports the rule
   and whether child rules cover their parent. Manual reminders stay visible.
8. **Traceable change.** Follow a rule to the decisions, contracts, tests and
   results that bear on it. Supersede an ADR by adding its successor. Preserve
   the reason for the old choice. Reopen affected checks when inputs change.
9. **Open exchange.** Keep a documented, versioned model for clients and
   extensions. A PRD or Figma importer can propose rules, keep links to its
   sources and flag ambiguities. A screen can establish a visible state.
   Inferring permissions or a latency guarantee from it requires confirmation.
10. **Client independence.** Probata exposes facts, links, validation and
    verification. Clients such as Alondra choose the workflow, reviewer,
    presentation and model. No hosted service or particular agent is required.
11. **Regeneration.** Judge the result through public contracts, behaviour and
    explicit constraints. Two different implementations can both be correct.
12. **Separate intent from implementation.** Keep behavioural requirements
    independent of the current file layout, test bindings and build graph.
    A replacement derives those relationships again. Preserve a technology
    or a path only when an explicit constraint or public contract requires it.
13. **Incremental, conservative verification.** Reopen a check when its
    inputs change, including transitive dependencies and the selection of its
    tests. Reuse an unaffected result only when the dependency information
    justifies doing so. If the graph is incomplete, widen the affected scope
    or report uncertainty. Show the path from the change to the check.
    A change can put a result at risk without changing the product rule.
14. **A rule is a state, not a change.** A rule describes something that
    holds. Its check must keep passing on any commit after the merge. A test
    that only holds when compared with a base ("this appears relative to
    before") proves a PR, not a rule.
15. **Deletion test.** If the code that implements a rule is deleted, its
    check fails, today and on any future commit. A check that does not meet
    this does not count as proof. See [what survives deletion](#what-survives-deletion).

## What survives deletion

| Material | Where it belongs | Available to the rebuilding agent |
|---|---|---|
| Product and quality rules, runner and judgment settings, boundaries, terms, public contracts, required design assets and ADR history | Versioned specification, including explicitly referenced normative assets | Yes |
| Current technology decisions and mandatory operational constraints | Versioned decisions and rules in the spec | Yes, for the selected target |
| Language reference and tooling needed to read the input | Declared bootstrap material | Only the minimum needed to read the specs |
| Original tests, private evaluation cases, captured outputs and original binary | Isolated evaluator | No |
| Generated source, test implementations, file mappings, caches, build outputs and incidental dependency pins | Replaceable implementation | No |
| Results, fingerprints, verdicts and run artifacts | Verification history or temporary storage according to project policy | No inherited passes |
| Agent explanations, prompts and review notes | Local or client session | No |

This is a deletion inventory. A normal repository can still contain source,
tests and the existing verification ledger. A developer explanation is temporary.
If it reveals a requirement, record that requirement in the spec or an ADR.
A public fixture named by a contract survives as part of the spec. Hidden
evaluation cases must remain independent of it.

## The portability test

Imagine replacing the Rust engine with Go. If Rust is required by an ADR, add a
successor selecting Go for the engine. If the language was always free, no
product edit is needed. Retain the same behaviour rules, CLI, stream formats,
exit codes, extension exchanges and compatibility commitments. Preserve any
declared performance budgets and build entry points. Regenerate source maps,
test bindings and tool integration for the new implementation.

A Rust path in an ownership declaration tells us which files to watch today.
It cannot alone require that path in the replacement. If another tool genuinely
depends on a path or build target, state it in a contract. Record every other
Rust assumption that prevents the switch as a portability finding.

The goal is one intentional technology change. The existing project still
mixes portable requirements with Rust paths and build choices. The
[reconstruction procedure](contracts/rebuild.md) distinguishes a strict test
from a reconstruction aided by the old build and tests.
