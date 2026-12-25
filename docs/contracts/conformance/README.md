# Conformance corpus

Inputs and the outputs every client must compute from them. Where the prose of
[the runtime contract](../runtime.md) leaves a detail open, this corpus is the
answer: a client that reads and writes the ledger passes it, or it is wrong.

Each file is a JSON array of cases. A case has a `name`, what it is about, its input and the output
the code computes from it.

| File | Input of a case | Output a client must give |
|---|---|---|
| `projects.json` | `project`: the files of a small project, by path. | `entries`: for each component with tests, the `ledger` path of the file its line is in, the `component`, its state (`fingerprint`) and the `inputs` (`role`, `id`, `digest`) it was computed from; and the same, without `component`, for each other ledger file the project's units write. In the order of the ledger path. Every role of an input has a case. `format1`, in some cases: the `ledger` path and `fingerprint` of each test and composition review as versions before 0.10 recorded them; a client reads them as passes, and nothing of the project is pending with them alone but its judgments and conventions. |
| `marks.json` | `text` of a file. | `marks` (`spec:`: line, reference, method), `implements` (line, reference) and `stripped`, the text as the digest of a file takes it, with the references of the marks left out. Every comment opener, closer and trailing character of a mark has a case. |
| `canonical-json.json` | a `value`. | `j`, its canonical text, and `h`, the digest of it. |
| `folders.json` | `files`: a folder, by path, with its ignore files. | `counted`: the files that count, in byte order. Every source of ignores (both ignore files, at the root and below it, each default exclusion, the state folder and `.git`) has a case. |

In a `project` the specs are in `specs/`, as `.feature` files, `probata.toml` (methods and runners), a `<name>.toml`
beside its `<name>.feature` and `adr/<id>.md` files (see [the language contract](../language.md)); a `given` is not a
role of its own, the steps it holds are part of the `meaning` role.

`spec:` and `implements:` appear escaped (`spec:`) in the JSON so that the corpus is not
read as marks of the project that holds it: unescape the JSON strings before reading them.

The CLI passes the corpus in `src/conformance.rs`, and one test there lists what the code tells apart
(roles, forms of mark, sources of ignores, runner settings) and fails for each one the corpus
does not hold. After a change of the contract, regenerate the computed parts and read the diff:

```sh
cargo test conformance::regenerate -- --ignored
```
