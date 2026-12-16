# Boundaries in Probata

A boundary describes what one party can rely on when another is replaced.
A consumer can be a person, another component, an external client or a tool.
Start by asking what must still work if the provider is rewritten tomorrow.

A component declares one with a `[boundary.<id>]` table in its TOML file (reference §4): its
consumers, what crosses it, who may write its data, its contract and the compatibility
it promises. Each rule that promises a crossing names it with a `Crosses:` line, and
a crossing without a rule is a warning, so every promise has a rule that
says what it does.

## Four different questions

| Question | Representation | What can check it |
|---|---|---|
| May a spec in A refer to a decision declared by B? | `depends = ["b"]` in A's TOML file | Name resolution in Probata |
| Which files implement A today? | `implements:` marks in the files and `exempt` | Repository discovery and change tracking |
| What can a consumer of B rely on? | A public boundary, its contract and linked rules | Contract checks and review |
| May code in A import B? | An architecture rule with a verification method | A dependency checker or a reviewer |

For example, a service spec can cite an ADR in a feature spec while the
service code must never import the feature. Conversely two programs can
communicate over a stable protocol while sharing no code. A client must label
these relationships separately. An import diagram cannot be derived from
`depends` alone.

## What to record

- Give the boundary a stable name, provider and intended consumers. Consumers
  can be a class such as any compatible third-party extension.
- Identify the operations, events or data that cross it. Name the rules for
  observable success, failure, side effects and any quality limits.
- Give shared terms one meaning within this context. Identify the authority
  for each shared dataset and who can request a change.
- Reference the authoritative representation and version where one exists,
  such as OpenAPI, JSON Schema, a CLI contract or an event schema. Reuse an
  existing format instead of translating it into a second schema.
- Specify compatibility obligations and how a consumer can detect a break.
  When a constraint is undecided, leave it open and visible.
- Link decisions for rationale. Keep test cases in tests and execution details
  in adapters. A reviewer judges the completeness of the promises.

## A real boundary in Probata

**Method execution** connects the Probata host to independently implemented
runners. The [wire contract](method-protocol.md) defines the messages of
`probata.methods/1`. The table identifies promises at that interface.

| Crossing | Responsibility | Rule |
|---|---|---|
| The host requests resolution | The runner receives the selected method and file locations. The host retains execution limits. | `protocol/exchange-checks-with-independent-tools` |
| The runner returns a plan | Each requested check must be assigned exactly once. The host rejects an invalid plan before running it. | `protocol/partition-checks-before-running` |
| The runner reports outcomes | The host rejects duplicate or unrequested results and leaves missing checks pending. | `verification/only-requested-results-count` |

A **check** pairs a rule with one method. A **task** can satisfy several checks.
The runner proposes a plan and reports observations. The host owns the accepted
results and verification history. A passing result says nothing on its own
about whether its tests really check the rule: that is an adequate review, made on
demand and never recorded. A client can read the outcome without knowing either
program's implementation language.

For a Rust to Go replacement, run the same independent runner against each
host. Include an invalid plan that assigns one check twice. Both hosts must
reject it before invoking any task. A compatible new host can use any internal
representation for the plan.

## A separate architecture constraint

Suppose service modules may never directly import feature modules. A rule can
already express this in a project that declares the method `architecture`.

```toml
# probata.toml
[method.architecture]
```

```gherkin
Feature: Services

  @architecture
  Scenario: Services stay independent of features
    When a production service module declares a direct dependency
    Then reject the dependency if the target is a feature module
```

The project must also define how to recognise both roles. A Bazel adapter
could inspect target edges. Another adapter could inspect Go package imports.
If the actual requirement includes transitive dependencies, state it and test
a path through a third module. A system that reports no edges because it
cannot classify the modules has no basis for a pass.

## Client and verification contract

A future graph should let a client query provider, consumers, contract version,
rule references, data authority and current checks. Give each relation an
explicit meaning so a diagram can distinguish a consumer from a code dependency.
Resolve references and validate available schemas mechanically. Human or agent
review covers missing consumers, ambiguous language and semantic compatibility.
A passing schema check alone cannot establish that the operation still behaves
the same way.

<!-- implements: repository -->
