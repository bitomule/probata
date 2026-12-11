# Probata

An open spec language. Rules with their reason, linked to the tests that prove them, and a ledger
of what verified them that knows when it no longer holds.

```
rule shipping-price {
  does "charge shipping by the parcel's weight and the basket's total";
  because "heavy parcels cost the carrier more, and free shipping over 50 € lifts the basket";
  decides Shipping;
  case heavy {
    when "the parcel weighs over 30 kg";
    charge "12 €";
  }
  otherwise charge "4.99 €";
}
```

```
// spec: checkout/shipping-price/heavy      ← a test says which rule it proves
```

Probata is an engine: it parses and type-checks specs, formats them, measures which code no spec
answers for, runs the tests that cite a rule and keeps passes and judgements that go stale when the
rule, its tests or its code change, and hands views out as data. It never draws; editors and other
clients do.

> **v0, a prototype.** It works end to end and is meant to be tried, not relied on yet.

## Try it in 5 minutes

Needs macOS or Linux, and Homebrew or [bazelisk](https://github.com/bazelbuild/bazelisk). For the
editor: VS Code with its `code` command, and Node.

```sh
git clone https://github.com/bitomule/probata && cd probata
./install.sh        # builds with Bazel, installs ~/.local/bin/probata and the VS Code extension
```

The first build downloads the Rust toolchain and takes a few minutes. Then, on the example shop
(it has two broken links, an untested rule and a missing snapshot on purpose, so you see what
Probata reports):

```sh
probata check examples/shop                 # parse, lint and type-check every spec
probata coverage --root examples/shop       # which tests cite which rule, and the deletion test
probata validate --root examples/shop       # what is not valid yet; never runs anything
```

```text
test     missing tests/shipping_test.rs
                 runner bazel
adequate missing checkout/shipping-price
                 examples/shop/specs/checkout.probata:18
                 tests/shipping_test.rs
judged   missing checkout/summary-shows-total
                 examples/shop/specs/checkout.probata:52
                 tests/__Snapshots__/SummaryViewTests/testTotalIncludesShipping.1.png

pending: 1 tests to run (probata verify), 1 adequate and 1 judged to judge (probata judge)
```

There is no list of tests in the spec: `tests/shipping_test.rs` cites `checkout/shipping-price`,
and the shop's `bazel-tests` extension (`runner bazel; runs "tests/**/*.rs";`) knows how to run it.
`verify` finds its Bazel target with `bazel query` and runs it with `bazel test`:

```sh
probata verify --root examples/shop
```

```text
▶ bazelisk test //examples/shop:shipping_test
✓ tests/shipping_test.rs  //examples/shop:shipping_test passed
```

A passing test proves a rule only if it really checks it. A validator, ideally an agent or a
person who did not write the work, reads the rule and its tests and records that, naming the
nearest wrong behaviour the tests would still accept; then the same for the judged rule:

```sh
probata judge checkout/shipping-price met --kind adequate --root examples/shop \
  --reasoning "shipping_test.rs checks the heavy case (31 kg pays 12); the free-over-50 test cites a misspelled rule" \
  --nearest-wrong "charging 4.99 for a basket over 50 € would pass: no valid test cites free-over-50"
probata judge checkout/summary-shows-total met --kind judged --root examples/shop \
  --reasoning "the summary capture shows the total with shipping, equal to the sum of its lines"
probata validate --root examples/shop
probata status --root examples/shop
```

```text
clean: every test passed and every judgement holds at the current fingerprints
```

```text
· checkout/buyer-completes-purchase  not verified (no runner) — tests/maestro/buyer_completes_purchase.yaml cites it, but no extension this component uses runs it
· checkout/refund-window             not verified — no test cites it and it is not judged
✓ checkout/shipping-price            passed (shipping_test.rs, adequate)
✓ checkout/summary-shows-total       passed (judged by capture)

4 rules: 2 passed, 0 failed, 0 stale, 2 not verified
```

Now break something and watch:

- change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs` and run `validate`: only the
  test is open again, because the code it passed on changed. The adequate judgement still holds
  (neither the rule nor its test changed), and so does everything else: validation is incremental.

  ```text
  test     stale   tests/shipping_test.rs
                   runner bazel

  pending: 1 tests to run (probata verify), 0 adequate and 0 judged to judge (probata judge)
  ```

  Run `verify`: the test fails and no pass is written. Put `12.0` back and `validate` is clean
  again without running anything;
- in VS Code, open `examples/shop/specs/checkout.probata` and type `charges` instead of `charge`:
  it is underlined, and completion offers the verbs `charge` and `free`;
- hover a kind, Cmd+click a `[[reference]]`, save a messy file and see it formatted.

(Undo your edits with `git checkout examples/shop` and delete `examples/shop/.probata/`.)

For agents, `skills/probata-validation/SKILL.md` is a skill that runs a validation round: list it,
run the tests, judge each item after reading what it lists, and record it. It asks that the agent
who validates did not write the work; Probata does not enforce it.

## What is in v0

| | |
|---|---|
| **The language** | Rules (`when`/`while`/`if`, `does`, `says`, `because`, `law`), terms, kinds and shapes, decisions with typed verbs (`decides`), examples, state machines, judgement by capture, video, agent or person, `[[references]]` in prose, examples with inferred types (`given link = "…";`), `depends on`. |
| **`check`** | Errors and warnings with stable codes and positions, across files and components. |
| **`fmt`** | One canonical layout, no options; `--check` for CI. |
| **`coverage`** | Links from `spec:` marks in any comment, transitions cited by event, evidence found by extensions; the deletion test over the files git tracks; `owns`, `owns not` and `exempt … because`. |
| **`validate` / `verify` / `judge` / `status`** | One round of validation: `validate` lists what is not valid; `verify` runs the tests that cite a rule through the runner of an extension (Bazel, mav) and writes a pass per test file; `judge` records that a rule's tests really check it (adequate) or that a judged rule holds on its evidence. A ledger of fingerprints in `.probata/ledger/`, per test file and per rule, so a change re-opens only what rests on it; joined across branches by a git merge driver. Passed ✓, failed ✗, stale ⟳, not verified ·. |
| **Extensions** | A project declares typed facts and where their evidence lives (snapshot images, golden files, UI flows), and runners that run its tests (`runner bazel`, `runner mav`): see `extensions/`. |
| **`view`** | The model's views as JSON (`probata.views/0`); a demo web renderer in `renderers/web/`. |
| **`lsp`** | Diagnostics, completion, hover, go to definition, formatting. VS Code extension in `editors/vscode/`. |

## Learn more

- [Guide](docs/guide.md): write your first specs.
- [Reference](docs/reference.md): the whole language, every command and every diagnostic code.
- [Extensions](extensions/README.md) and the [VS Code extension](editors/vscode/README.md).
- [The validation skill](skills/probata-validation/SKILL.md): how an agent validates work against its specs.

## Build from source

Probata builds with Bazel (8.4.2, rules_rust, Rust 1.98). `Cargo.toml` and `Cargo.lock` only declare
the third-party crates; nothing is built with cargo.

```sh
bazelisk test //...                         # unit tests, and every example passes check and fmt
bazelisk run //:probata -- check examples/shop
```

## Licence

The tool is under Apache-2.0 or MIT, at your option (`LICENSE-APACHE`, `LICENSE-MIT`). The language
specification (`docs/reference.md`) is under CC BY 4.0 (`docs/LICENSE`).
