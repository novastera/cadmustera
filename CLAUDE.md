# Cadmustera: rules for changes

A document extraction library in Rust, for servers, the browser (WASM worker), and React Native. See [docs/architecture.md](docs/architecture.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

## Check that it is current before relying on it

Memory of a library, human or model, is out of date. Before writing code against a dependency, or stating a fact about it:

1. Look up its newest version, minimum Rust version, and changelog: `https://index.crates.io/<ab>/<cd>/<name>`, or `cargo info <name>` (which prefers versions that fit our `rust-version`). Read the docs of the version in `Cargo.lock`, not of another one.
2. Before working around a bug in a dependency, or calling it a bug: search its issues, and try its newest release and tag. If a workaround is still needed, name the issue in a comment, so that it can be removed later.
3. Build on released versions only: no git dependency, patch, or copied source. Fix a bug where it is, in `unpdf` or `undoc`: a small change with a test, made in a clone in `../forks/`, sent upstream by a person. Until the release, wait or work around it.
4. Before adding a dependency: is it maintained, is its license compatible with Apache-2.0, does it build for `wasm32-unknown-unknown` and Android, and what does it add to the binary? A few lines of our own are better than a crate.
5. Choose between libraries by measurement, not by their README: `fixtures/accuracy.py`, `fixtures/ground_truth.py`, hostile files, time, memory, binary size. Write the comparison down with versions and date in `notes/`, which git ignores. `benchmarks/` and `docs/` only describe the current state.

Regularly, and before each release: `cargo update`, `cargo update --dry-run --verbose` (shows newer incompatible versions), `cargo audit`.

## Rust

- Edition 2024. Raising `rust-version` is a decision, not a side effect of an upgrade.
- Input is hostile. No `unwrap`, `expect`, unchecked index, or unchecked arithmetic on anything read from a file. Bound recursion, loops, and allocations that a file controls. A stack overflow or an abort takes the host app down; `catch_unwind` does not help.
- `unsafe` only in `cadmustera-ffi`, each block with its safety condition. The library forbids it.
- Errors are `EngineError`. What could be skipped is a `Warning` event with a stable `code`; nothing gets lost silently.
- Take `&str`, `&[u8]`, `Cow`, or `impl AsRef<Path>`; return owned values. Clone only when it is needed, and never image bytes or whole files.
- Library types of parsers stay inside their module. Public enums that will grow are `#[non_exhaustive]`.
- No network or global state in the library. Features only add.
- One thread unless the caller sets `ExtractionOptions::threads`; never more than that number busy, sinks always called on the caller's thread, and the same output for any number.
- Output is deterministic: same file, same version, same result, including ids and order. No `HashMap` iteration order in output.

## Scope

`cadmustera` reads documents and needs no AI model, runtime, or network. It keeps three things apart:

1. what is in the document (this crate),
2. how it is made searchable (segments, embeddings, image descriptions),
3. how it is found again (indexes, retrieval, ranking).

2 and 3 belong to applications, or to later crates that depend on this one, never the other way round. Do not add them here.

## Before handing over

```bash
cargo fmt --all --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features
cargo check -p cadmustera-wasm --target wasm32-unknown-unknown
cargo check -p cadmustera-ffi --target aarch64-linux-android
```

A parser or layout change also needs `fixtures/accuracy.py` before and after, and a small fixture with its exact expected output. Say what was not tested.
