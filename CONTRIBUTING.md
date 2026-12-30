# Contributing to Cadmustera

Thank you for your interest in contributing! This project follows strict architectural principles to keep extraction accurate, local-first, secure against untrusted inputs, and consistent across Native, WASM, and React Native targets.

## Getting Started

1. Install a recent Rust toolchain (`>= 1.89`).
2. Verify the workspace builds and tests pass:
   ```bash
   cargo check --workspace --all-features
   cargo test --workspace --all-features
   ```

## Architectural Guidelines

[CLAUDE.md](CLAUDE.md) has the detailed rules for Rust code and dependencies, for people and coding assistants alike. In short:

- **Parser isolation**: Parser libraries (`unpdf`, `undoc`, `html5ever`, `extend-odf`) stay inside their modules. Their types never appear in the public API.
- **Provenance separation**: OCR text and VLM descriptions only ever go into `DerivedAnnotation`.
- **Portable and synchronous**: No Tokio, no network access, and no threads unless `ExtractionOptions::threads` asks for them. Every change must build for `wasm32-unknown-unknown` and an Android target:
  ```bash
  cargo check -p cadmustera-wasm --target wasm32-unknown-unknown
  cargo check -p cadmustera-ffi --target aarch64-linux-android
  ```
- **Engine scope**: Extraction and conversion only. Chunking, embeddings, OCR, and vision models belong to applications, which consume `DocumentEvent`s or the AST.
- **Untrusted input safety**: Respect `ResourceLimits` (input size, unpacked size, page/slide/worksheet count, image dimensions, asset bytes on disk).
- **Multilingual testing**: Text extraction changes must consider Latin, Arabic/Hebrew (RTL and mixed BiDi), and CJK scripts.

## Pull Request Checklist

- [ ] `cargo fmt --all --check` passes
- [ ] `cargo clippy --workspace --all-features --all-targets` passes cleanly
- [ ] `cargo test --workspace --all-features` passes
- [ ] After changes to a parser or `layout`: `python fixtures/accuracy.py` before and after, with no file getting worse
- [ ] After changes to `cadmustera-ffi` or `bindings/react-native`: the e2e tests pass on iOS and Android ([how](bindings/react-native/README.md#test))
- [ ] Documentation in `docs/` updated if public APIs or schemas changed
- [ ] Contributions are licensed under `Apache-2.0` (see [LICENSE](LICENSE))
