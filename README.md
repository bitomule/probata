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
answers for, runs your test suites and keeps passes that go stale when the rule, its tests or its
code change, and hands views out as data. It never draws; editors and other clients do.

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
probata verify --root examples/shop         # run the suites; a pass is written only when they exit 0
probata status --root examples/shop         # what passed, failed, went stale or is not verified
```

`verify` runs the shop's one suite, a Bazel test of its shipping code, and `status` then shows
`checkout/shipping-price` passed.

Now break something and watch:

- change `12.0` to `14.0` in `examples/shop/src/checkout/shipping.rs` and run `status`:
  `shipping-price` is stale, because the code its suite passed on changed. Run `verify`: the test
  fails and no pass is written;
- in VS Code, open `examples/shop/specs/checkout.probata` and type `charges` instead of `charge`:
  it is underlined, and completion offers the verbs `charge` and `free`;
- hover a kind, Cmd+click a `[[reference]]`, save a messy file and see it formatted.

(Undo your edits with `git checkout examples/shop` and delete `examples/shop/.probata/`.)

## What is in v0

| | |
|---|---|
| **The language** | Rules (`when`/`while`/`if`, `does`, `says`, `because`, `law`), terms, kinds and shapes, decisions with typed verbs (`decides`), examples, state machines, judgement by capture, video, agent or person, test suites (`suite`), `[[references]]` in prose, `depends on`. |
| **`check`** | Errors and warnings with stable codes and positions, across files and components. |
| **`fmt`** | One canonical layout, no options; `--check` for CI. |
| **`coverage`** | Links from `spec:` marks in any comment, transitions cited by event, evidence found by extensions; the deletion test over the files git tracks; `owns`, `owns not` and `exempt … because`. |
| **`verify` / `judge` / `status`** | Suites declared in the spec, run by `verify`, which writes a pass only when the command exits 0 in time; judgements of judged rules resting on versioned evidence. A ledger of fingerprints in `.probata/ledger/`, joined across branches by a git merge driver. Passed ✓, failed ✗, stale ⟳, not verified ·. |
| **Extensions** | A project declares typed facts and where their evidence lives (snapshot images, golden files, UI flows): see `extensions/`. |
| **`view`** | The model's views as JSON (`probata.views/0`); a demo web renderer in `renderers/web/`. |
| **`lsp`** | Diagnostics, completion, hover, go to definition, formatting. VS Code extension in `editors/vscode/`. |

## Learn more

- [Guide](docs/guide.md): write your first specs.
- [Reference](docs/reference.md): the whole language, every command and every diagnostic code.
- [Extensions](extensions/README.md) and the [VS Code extension](editors/vscode/README.md).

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
