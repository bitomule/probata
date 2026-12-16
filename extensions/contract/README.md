# Contract checks for Probata methods

A rule can rest on a structured contract: a public surface, a schema, a list of
commands. Put the contract in a text file whose mark names the rule, and let a
command print what the code offers now. The check passes when the two are equal
line for line. It compares structure only: it never reads the rule's prose.

```toml
[method.surface]
uses = "contract/snapshot"

[runner.surface]
path = "extensions/contract/probata-contract"
contracts = [["specs/billing/surface.txt", ["python3", "tools/surface.py", "src/billing"]]]
```

```text
# spec: billing/the-public-surface-is-the-contract [surface]
fn refund(order: OrderId) -> Result<Refund, Error>
struct Refund { amount: Money }
```

Lines that only hold a `spec:` mark and trailing spaces are ignored; anything
else that differs fails the check, with the first line that differs. A command
that exits with an error records no pass. The command runs from the project
root without a shell; name the files it reads in the runner's `inputs`.
