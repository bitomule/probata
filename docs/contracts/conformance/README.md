# Conformance corpus

Inputs and the outputs every client must compute from them. Where the prose of
[the runtime contract](../runtime.md) leaves a detail open, this corpus is the
answer: a client that reads and writes the ledger passes it, or it is wrong.

| File | Holds | A client passes it when |
|---|---|---|
| `projects.json` | Small projects (`files`) and, per role, the fingerprints they give (`entries`): meaning, given, adequate, judgment, composition, check roles. | It computes each entry from the files. |
| `functions.json` | Test files in each of the ten languages and the text (`slices`) of each test function. | It cuts the same slices. |
| `canonical-json.json` | Values with their canonical text and `h` (digest). | It writes the same bytes and digest. |
| `folders.json` | Folders with ignore files and their `files` that count. | It lists the same files. |

`spec:` and `implements:` appear escaped (`spec:`) in the JSON so that the corpus is not
read as marks of the project that holds it.

The CLI passes the corpus in `src/conformance.rs`. After a change of the contract, regenerate the
computed parts and read the diff:

```sh
cargo test conformance::regenerate -- --ignored
```
