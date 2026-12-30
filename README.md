# Cadmustera — Local-First Rust Document Extraction

> **Extract accurately. Preserve structure. Keep the images. Stay local.**

**Cadmustera** is a local-first **Rust document extraction engine** built by **[Novastera](https://novastera.com)**. It reads **PDF**, **Microsoft Office** (`DOCX`, `XLSX`, `PPTX`, `DOC`, `XLS`, `PPT`), **HTML**, and **OpenDocument** (`ODT`, `ODS`, `ODP`) files and produces a structured, addressable **canonical document AST** together with the **original bytes of embedded images**.

The AST preserves hierarchy, reading order, tables, spatial coordinates, and the links between images and the text around them. Extraction can be **written to a directory** as Markdown, JSON, and image files, **streamed** event by event, or **collected** into one document.

Cadmustera extracts and converts. **Chunking, embeddings, OCR, and vision models are left to the application**, which plugs in where the events flow. It has no mandatory cloud APIs and no telemetry.

## Packages

| Target | Package | Source |
|---|---|---|
| Rust library + CLI | [`cadmustera`](https://crates.io/crates/cadmustera) on crates.io | `crates/cadmustera` |
| Browser (Web Worker) | `@novastera-oss/wasm-cadmustera` on npm | `crates/cadmustera-wasm`, `bindings/javascript` |
| React Native / Expo (iOS, Android) | `@novastera-oss/rn-cadmustera` on npm | `crates/cadmustera-ffi`, `bindings/react-native` |

The same Rust parsers run on all three. Every parser must build for `wasm32-unknown-unknown` and for mobile targets, which keeps them free of network access and platform assumptions. Storage differs by platform: native and mobile can write images to files, while the browser hands bytes to JavaScript.

## Usage (Rust)

```rust
use cadmustera::{DocumentEngine, DocumentEvent, ExtractionOptions};

let engine = DocumentEngine::new();
let options = ExtractionOptions::default();

// Write a directory to chunk, index, or hand to an LLM as it is:
//   out/report/document.md, document.json, images/<sha256>.<ext>
engine.extract_to_dir("report.pdf", "out/report", &options)?;

let bytes = std::fs::read("report.pdf")?;

// Stream: handle each element or image as soon as it is parsed.
engine.extract(&bytes, &options, &mut |event| {
    match event {
        DocumentEvent::Element(el) => println!("{:?}: {}", el.kind, el.text),
        DocumentEvent::Asset(img) => println!("image {} ({} bytes)", img.metadata.mime_type, img.bytes.len()),
        DocumentEvent::ContainerCompleted { number, total, .. } => println!("page {number}/{total}"),
        _ => {}
    }
    Ok(())
})?;

// Or collect: the AST, with images in memory (or files when `temp_dir` is set).
let extraction = engine.extract_document(bytes, &options)?;
let markdown = extraction.document.to_markdown();
```

An extraction uses one CPU core unless `ExtractionOptions::threads` allows more (0 for all; `--threads` on the CLI). See [CPU cores](docs/architecture.md#cpu-cores) before raising it on a server.

Features: `pdf`, `office`, `html`, and `odf` (all default) select the parsers; `cli` builds the `cadmustera` binary.

## What You Get

- **Canonical document AST** (`cadmustera::ast`): pages, slides, worksheets, headings, paragraphs, lists, merged-cell tables, notes, running headers and footers, and bounding boxes (PDF). It doesn't depend on any editor or output format.
- **Embedded images with original bytes** (`cadmustera::assets`): MIME type, SHA-256, and dimensions. Ids are content hashes, so an image reused in several places is stored once. Each image records where it appears and the text around it.
- **Streaming events** (`DocumentEvent`): documented ordering guarantees, per-page progress, and early stop through the sink or a `CancellationToken`. See [docs/streaming.md](docs/streaming.md).
- **Conversion**: JSON (serde) and Markdown. Other formats can be added as output adapters over the AST.
- **Readable PDF text**: columns are read one after the other, hyphenated words are rejoined, running headers and page numbers are kept apart from the text, and tables, lists, code, and headings are recognized.
- **Provenance separation**: OCR/VLM results that applications add as `DerivedAnnotation`s are never mixed with extracted content.
- **Untrusted input safety**: `ResourceLimits` for input size, unpacked size, page count, image dimensions, and asset bytes on disk. Format detection trusts content over filenames. A parser panic becomes an error instead of crashing the host app. No script execution, no network access. See [SECURITY.md](SECURITY.md) for what is not covered.
- **Multilingual**: Latin, Arabic and Hebrew (RTL and mixed BiDi), and CJK text.

## Extending

- **Sinks** (`EventSink`, any closure): filter, transform, chunk, embed, or store events. The built-in `DocumentBuilder` collects a document, and you can wrap it to transform events first.
- **Parsers** (`ParserAdapter`): add a format or replace a built-in parser with `DocumentEngine::with_parser`. A new format needs one `parse` method that emits events; output, limits, and bindings then work for it too.
- **Asset stores** (`AssetStore`): `InMemoryAssetStore`, `DiskAssetStore`, or your own.

## Repository Layout

```text
├── crates/
│   ├── cadmustera/        # The library: ast, assets, events, engine, pdf, layout, png, office, html, odf, CLI (feature "cli")
│   ├── cadmustera-wasm/   # WebAssembly bindings (not published to crates.io)
│   └── cadmustera-ffi/    # C ABI for Android/iOS (not published to crates.io)
├── bindings/
│   ├── javascript/        # @novastera-oss/wasm-cadmustera
│   └── react-native/      # @novastera-oss/rn-cadmustera
├── fixtures/              # Test documents, reference corpus, accuracy report
├── benchmarks/            # Measured accuracy, speed, and memory
├── examples/              # WebAssembly and React Native usage
└── docs/                  # Architecture, AST, streaming, images, security
```

## Build and Test

```bash
cargo test --workspace --all-features
cargo check -p cadmustera-wasm --target wasm32-unknown-unknown
cargo check -p cadmustera-ffi --target aarch64-linux-android
```

Accuracy on real files, compared with independent readers (see [fixtures/README.md](fixtures/README.md)):

```bash
cargo build --release -p cadmustera --features cli
python fixtures/fetch.py      # downloads about 45 MB
python fixtures/accuracy.py
```

### CLI

```bash
cargo run -p cadmustera --features cli -- export report.pdf ./out/report   # Markdown, JSON, images
cargo run -p cadmustera --features cli -- capabilities
cargo run -p cadmustera --features cli -- extract report.pdf --format json --assets-dir ./assets
cargo run -p cadmustera --features cli -- extract report.docx --format markdown
cargo run -p cadmustera --features cli -- extract deck.pptx --format events   # one JSON event per line
```

## Documentation

- [Architecture](docs/architecture.md)
- [Canonical Document AST](docs/document-ast.md)
- [Streaming & Extension Points](docs/streaming.md)
- [Images & Assets](docs/visual-extraction.md)
- [Multilingual Extraction](docs/multilingual.md)
- [Security & Untrusted Input](SECURITY.md)
- [Benchmarking & Quality](docs/benchmarking.md)

---

## Acknowledgments

- **[iyulab/unpdf](https://github.com/iyulab/unpdf)** — PDF parsing, reading order, headings, lists, and tables
- **[iyulab/undoc](https://github.com/iyulab/undoc)** — Microsoft Office (`DOCX`, `XLSX`, `PPTX`, `DOC`, `XLS`, `PPT`) extraction
- **[servo/html5ever](https://github.com/servo/html5ever)** — HTML5 parsing
- **[extend-hq/office-kit](https://github.com/extend-hq/office-kit)** — OpenDocument (`ODT`, `ODS`, `ODP`) reading (`extend-odf`)
- **[wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen)** — Rust/WebAssembly interoperability

## About Novastera

**Cadmustera** is part of the **Novastera** open-source ecosystem. It provides the document extraction foundation for [Novastera's](https://novastera.com) desktop, web, and mobile applications.

Cadmustera is built for local processing and user-controlled data flows. It can also run in server-side pipelines, in which case documents are processed wherever that server runs.

Learn more: [https://novastera.com/resources](https://novastera.com/resources)

## License

Apache 2.0 ([LICENSE](LICENSE))
