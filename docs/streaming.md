# Streaming & Extension Points

Extraction is a stream of `DocumentEvent`s pushed into an `EventSink` on the calling thread. The sink is never called from another thread, even when `ExtractionOptions::threads` lets PDF pages be read in parallel, so the same code runs natively, in a WASM Web Worker, and on mobile.

## Events

| Event | Payload |
|---|---|
| `Started` | `DocumentMetadata` |
| `ContainerStarted` | `Container` (page, slide, worksheet, or section) |
| `Element` | `ContentElement` (heading, paragraph, list item, image or table reference, …) |
| `Table` | `ExtractedTable` |
| `Asset` | `AssetPayload`: metadata **and the original bytes** |
| `Warning` | `ExtractionWarning` (recoverable problems, e.g. a skipped oversized image, or `no_text` for a scanned page that needs OCR) |
| `ContainerCompleted` | `container_id`, `number`, `total`: use for progress |
| `Completed` | — |

Ordering guarantees:

- `Started` comes first and `Completed` last.
- Elements, tables, and assets arrive between their container's `ContainerStarted` and `ContainerCompleted`. One exception: Office images that are never placed in the body arrive just before `Completed`.
- Elements arrive in reading order: images and tables where they stand in the text.
- Each distinct image is sent as one `Asset`, before the first element that references it. Later placements reuse its id, which is a content hash, so identical bytes always share an id.
- A `Table` comes before the `TableReference` element that points to it.

## Sinks

Any `FnMut(DocumentEvent) -> Result<(), EngineError>` closure is a sink:

```rust
engine.extract(&bytes, &options, &mut |event| {
    match event {
        DocumentEvent::Element(el) => index_text(&el),
        DocumentEvent::Asset(img) => save_image(&img.metadata, &img.bytes)?,
        DocumentEvent::ContainerCompleted { number, total, .. } => progress(number, total),
        _ => {}
    }
    Ok(())
})?;
```

The sink is the extension point. Chunking, embeddings, OCR, and vision models live in the application and consume these events (or the finished AST). A sink can also wrap another sink to filter or transform events before passing them on, for example around `DocumentBuilder`.

Built-in sink: `DocumentBuilder` collects a `NormalizedDocument` and puts asset bytes into an `AssetStore`. `DocumentEngine::extract_document` uses it. The store is either `InMemoryAssetStore` or `DiskAssetStore`, chosen with `ExtractionOptions::temp_dir`.

## Stopping

- Return `Err(EngineError::Cancelled)` from the sink: no further events are delivered.
- Or cancel a `CancellationToken` from another thread. It is checked before every event.

## Platforms

- **WASM** (`@novastera-oss/wasm-cadmustera`): `extract_stream(bytes, filename, optionsJson, (eventJson, assetBytes) => …)` calls the callback once per event. `assetBytes` is a `Uint8Array` for `asset` events. Return `false` to stop. Run it in a Web Worker.
- **Mobile** (`@novastera-oss/rn-cadmustera`): no events. The C ABI writes a directory, or returns the finished document with asset bytes written to `tempDir`.
