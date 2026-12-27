<!-- spec: boundaries/components-say-what-crosses-their-boundaries/declare-a-boundary -->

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
| May code in A import B? | An architecture rule with a test | A dependency checker or a reviewer |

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
| The host requests resolution | The runner receives its name and the file locations. The host retains execution limits. | `protocol/exchange-checks-with-independent-tools` |
| The runner returns a plan | Each requested check must be assigned exactly once. The host rejects an invalid plan before running it. | `protocol/partition-checks-before-running` |
| The runner reports outcomes | The host rejects duplicate or unrequested results and leaves missing checks pending. | `verification/only-requested-results-count` |

A **check** pairs a rule with what runs its tests. A **task** can satisfy several checks.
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
already express this in a project with a runner of its own called `architecture`.

```toml
# probata.toml
[runner.architecture]
path = "tools/check-architecture"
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

## Conventions

Some constraints are not about one rule but about every rule of a kind: how the tests of a link
are written, which clock the tests of a held payment use, which layer a screen may reach. Write
such a constraint once, as a **convention** (reference §5, *Conventions*), and never as a list of
files or a path pattern: a spec that names paths ties the requirement to today's layout (principle
12), and a pattern that matches by file name cannot tell two tests with similar names apart.

1. **Record the decision.** The reason for the constraint goes in an ADR of the component that
   owns the concept, `adr/<id>.md`: what is decided and what was turned down.
2. **Make the rules that it governs rest on it.** Each such rule says so in its own spec, with
   `Rests on: <component>/<id>` or a `@decision:<component>/<id>` tag (a tag on a `Rule` or a
   `Feature` covers every scenario below it), and its component `depends` on the owner. This is
   the declaration of membership: the rule says what kind of rule it is, and nothing names its files.
3. **Write the convention.** A rule of the owning component, with `Applies to: <id>`, a `When`
   that says which rules it is about and a `Then` that says what each of them must do, and the
   tag of the runner that checks it, when there is more than one:

   ```gherkin
   @lint
   Rule: Tests of a held payment give the time
     Applies to: hold-payments
     When: a test proves a rule that rests on holding the buyer's payment
     Then: it gives the time as a value and never reads the system clock
   ```
4. **Check it with a runner.** The runner receives, for each rule that rests on the ADR,
   the files of its tests (each `spec:` mark that cites the rule, with its line) and of its code
   (its `implements:` marks), and passes or fails that rule ([runner
   protocol](method-protocol.md#checks-of-a-convention)). It reads only what it is given: it does
   not search the repository.

The spec points at an ADR; the code points at the spec. No spec points at the code. So:

- a test deleted fails the rule it tested, which no longer has a test;
- a test rewritten without the convention fails the convention's check on that rule only;
- the checking script deleted leaves every check without its runner, so the convention cannot pass;
- a convention whose ADR no rule rests on is warning `W117` and cannot pass: its scope is empty,
  which is a mistake, not a success.

An agent that is about to implement a rule asks `probata context --rule <component/rule>` (or
gives it the files it will touch) and reads the conventions that apply to it, their text and their
state, before it writes the tests.

## Client and verification contract

A future graph should let a client query provider, consumers, contract version,
rule references, data authority and current checks. Give each relation an
explicit meaning so a diagram can distinguish a consumer from a code dependency.
Resolve references and validate available schemas mechanically. Human or agent
review covers missing consumers, ambiguous language and semantic compatibility.
A passing schema check alone cannot establish that the operation still behaves
the same way.
