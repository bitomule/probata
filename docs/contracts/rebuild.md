# Reconstructing Probata

Probata is a language, a reference engine, open protocols and a validation skill
for writing software from living specifications. A person owns the intended
behaviour. They need to be able to read a rule, change it and inspect what tests
claim to demonstrate it. An agent can choose test cases and implementation.
Clients can zoom from a component to the obligation, the test location and the
current evidence. The client owns the surrounding workflow and access to models.

## Strict deletion test

Use the [survival inventory](../principles.md#what-survives-deletion) and
[boundary definition](../boundaries.md). Record the input manifest, including
all referenced normative assets, before starting. Report a run with external
contracts separately from a run using only .probata files. For Probata itself,
declare any bootstrap grammar given to the implementer. Count any product
requirement learned from that grammar as external input.

1. Give the implementer a clean directory containing only the declared inputs.
   Keep the checkout, Git history, old tests, binaries, build files and reviews
   inaccessible. Never delete the working repository to simulate the exercise.
2. Have the implementer regenerate the product, its tests and its build.
   Capture unresolved choices without revealing the original solution.
3. Independently run hidden acceptance cases and unchanged external consumers
   against both versions. Check observable success, failure, stale results,
   persisted formats and promised quality limits. Separately check mandatory
   technology and architecture constraints. Mark untested areas unknown.
4. Classify each difference as a violated promise, missing or ambiguous spec,
   implementation freedom or an evaluator coupled to old internals. Record
   the smallest contract change needed. Repeat with fresh evaluation cases.

The Rust to Go trial changes only the language decision in the input.
Compare the same public contracts. Keep every other explicit constraint in
force and report any conflicting technology assumptions. A successful build
alone cannot establish interchangeability.

## Assisted reference rebuild

The map below describes the current implementation and its acceptance suite.
A maintainer can use it with the original tests, fixtures and pinned build
metadata. That exercise measures reproducibility with extra inputs. Keep the
map and original tests on the evaluator side of a strict deletion test.
Use the contracts for syntax, data shapes, ordering, error handling and
interaction details only when explicitly declared in the input manifest.

| Deliverable | Behaviour and compatibility | Acceptance |
|---|---|---|
| Input, model and canonical writer | [Language](language.md), [reference](../reference.md), language, formatting and discovery specs | fmt_contract, language_contract_test, dogfood_test, methods_test |
| Command engine and storage | [Runtime](runtime.md), runtime, ledger, verification and suites specs | runtime_contract_test, ledger_merge_test, method_safety_test, suite_integration_test |
| External tools | [Method wire format](../method-protocol.md), [typed wire format](../extension-protocol.md), [catalogue](../../extensions/README.md), adapters and protocol specs | protocol_test, extensions_test and the four test_*.py modules |
| Client data | [Projections](projections.md), [context](../context.md), projections specs | projections_contract_test, changed and unchanged Git fixtures |
| Editor, visualizations and agent | [Clients](clients.md), clients specs | clients_contract_test and the manual walkthroughs |
| Distribution and examples | distribution specs, packaging below | packaging_test, examples_test and installation walkthrough |

## Reference layout and interfaces

Keep the project executable named `probata`. The reference targets macOS and Linux,
Rust 2024 under Bazelisk with .bazelversion and MODULE.bazel, dependencies from
Cargo.toml and Cargo.lock. Reproduce the pinned build or explain differences.
Keep a public //:probata binary target, //:probata_test for the Rust tests and
the shell test targets discoverable through their srcs and declared wrappers. CLI scripts accept the
binary as their first argument. The packaging and extensions scripts use only
the working tree. Expose data fixtures as runfiles. Do not make any acceptance
test call verify on the outer checkout from inside a Bazel test.

The layout in owns is part of this repository's own verification inputs. Under
src/ provide the CLI and timing, lexer, syntax, diagnostics, model, typed values,
type checking, formatter, rendering, discovery, verification, ledger, extensions,
methods, views, graph, context, changes and LSP. Keep each domain independently
testable. A new implementation may move boundaries if it updates ownership and
test mapping explicitly. Recreate unit tests for every [unit] obligation, linked
in the relevant source files. Avoid duplicating expectations by generating tests
from current output. Check the nearest wrong implementations separately.

Build the four executable adapters in extensions/{bazel,suite,unit,e2e}. Each
runs with Python 3 and the standard library in the reference implementation.
Preserve executable permissions, test file locations and the examples' relative
providers. Keep snapshot-testing, golden-files and maestro as declarative samples.
The shop example exercises classic behaviour and the deeplink app exercises typed
providers with fake tools. Run each as an independent project. Product commands,
flags and stream contracts are listed in the [reference](../reference.md).
The LSP, editor, two offline HTML clients and validation skill are deliverables.

## Packaging and acceptance order

1. From the project root resolve Bazelisk, using Homebrew if available when
   absent, otherwise provide setup guidance. Build //:probata and test //...
   before installing. Copy the executable from .bazel-links/bazel-bin to
   ~/.local/bin with mode 755 and show version and PATH guidance.
2. With both npm and code, install the editor dependencies, zip the extension
   tree into a VSIX and install with --force. Put all files under extension/,
   include [Content_Types].xml and extension.vsixmanifest at root, declare the
   package identity, supported engine, display metadata, VS Code installation
   target and extension/package.json asset. Skip gracefully without both tools.
3. Before investment in clients, run the portable CLI acceptance scripts against
   the replacement binary. Then run the adapters against independent fixtures,
   package the editor, and run all targets. Compare graph and view JSON by data
   and ordered arrays. Test failure and invalidation as well as clean startup.
4. Initialize a fresh Git index. Run check, fmt --check specs, coverage --json,
   validate --json and verify. No implicit ledger import. Review each combined
   set of tests against the wording and record a justified verdict. Verify again
   to observe reuse. Change a rule, linked test and production dependency in turn.
   Confirm that the expected obligations reopen and unrelated ones stay valid.
5. Exercise the manual steps with a person. Keep issues for missing or ambiguous
   contracts, untested behaviour, compatibility differences and unnecessary inputs.
   A green ledger is evidence about the linked tests. Only an independent rebuild
   can reveal how much knowledge was still implicit.

## Decisions and evidence

Use an append-only ADR with a long body and a supersedes reference from
the new record. Run `probata check --against HEAD` to enforce immutability.
Keep tool settings in runner declarations. A dependency boundary can use a
project method backed by a Bazel test. Qualitative criteria can use judged
rules. The client chooses the reviewer. Test the trusted CI exchange and the
separation of local artifacts and portable results in the method protocol.
No built-in AI service, hosted artifact storage or upload credentials are required.

Recreate the installed capability from extensions/bazel/extension.json and the method protocol. A plain verify publishes .probata/runs/results.json locally.
