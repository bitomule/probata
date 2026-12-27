# Contract checks for Probata

A rule can rest on a structured contract: a public surface, a schema, a list of
commands. Put the contract in a text file whose mark names the rule, and let a
command print what the code offers now. The check passes when the two are equal
line for line. It compares structure only: it never reads the rule's prose.

Install it with `probata install extensions/contract`. In a project with another
extension, tag the rules it checks `@contract`.

```toml
[runner.contract]
contracts = [["specs/billing/surface.txt", ["python3", "tools/surface.py", "src/billing"]]]
```

```text
# spec: billing/the-public-surface-is-the-contract
fn refund(order: OrderId) -> Result<Refund, Error>
struct Refund { amount: Money }
```

Lines that only hold a `spec:` mark and trailing spaces are ignored; anything
else that differs fails the check, with the first line that differs. A command
that exits with an error records no pass. The command runs from the project
root without a shell; name the files it reads in the runner's `inputs`.
