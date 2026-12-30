# Architecture

Cadmustera is one Rust crate, `cadmustera`, plus two thin binding crates that are not published to crates.io.

```text
crates/cadmustera          the library (published to crates.io)
  ast        canonical document AST and Markdown output
  assets     asset payloads, content-hash ids, in-memory and on-disk stores
  events     DocumentEvent, EventSink, DocumentBuilder, CancellationToken
  engine     DocumentEngine, ParserAdapter, ExtractionOptions, ResourceLimits
  pdf        PDF parser (unpdf)                         feature "pdf"    (default)
  layout     positioned text -> lines, and which text each line is part of
  png        image samples -> PNG, without converting them
  office     Office parser (undoc)                      feature "office" (default)
  html       HTML parser (html5ever)                    feature "html"   (default)
  odf        OpenDocument parser (extend-odf)           feature "odf"    (default)
  bin/cadmustera   CLI                                  feature "cli"
crates/cadmustera-wasm     -> npm @novastera-oss/wasm-cadmustera
crates/cadmustera-ffi      -> C ABI for npm @novastera-oss/rn-cadmustera (Android/iOS);
                              its TurboModule is in bindings/react-native
```

## Responsibilities

The engine decides how to read a file: it detects the format (magic bytes first, then the filename), picks a parser, enforces `ResourceLimits`, and emits events. Everything after that belongs to the application:

- **Engine:** extraction, the canonical AST, image bytes, and conversion to Markdown or JSON.
- **Application:** chunking, embeddings, OCR, vision models, and storage. It receives events through an `EventSink`, or the finished `NormalizedDocument`. OCR and VLM results can be attached as `DerivedAnnotation`s so their provenance is preserved.

Custom parsers implement `ParserAdapter` and are registered with `DocumentEngine::with_parser`. A custom parser takes priority over the built-in ones.

## How a PDF page is read

A PDF holds positioned text, not paragraphs. `unpdf` makes paragraphs, headings, lists, and tables of it, in reading order. ([How accurate it is](../benchmarks/pdf/README.md).) It hands out the positioned text next to them, but doesn't say which belongs to which, and leaves a few things out, so the `pdf` module adds:

1. **Positions.** `layout` groups the positioned text into lines and finds the paragraph or table each line became part of. This gives the `bbox` of elements, and all of what follows.
2. **Running headers and footers**: lines at the page edges that neighbouring pages repeat. The parser reads two pages ahead for this, and keeps no more than five pages.
3. **Code** in fonts that don't declare themselves monospaced, as in PDFs from Word and LaTeX. It takes characters of equal width and the signs of a program, because books also set titles in such fonts.
4. **Images** at the place they are drawn. Most are wrapped as they are, as JPEG or PNG; `unpdf` converts the rest (fax codecs, JBIG2, CMYK).
5. **A limit for forms.** Forms that draw other forms can turn 2 KB into billions of commands. `unpdf` leaves out what goes past a million repeated commands on a page, reported as `pdf_damaged_content`; images it may contain are reported as `pdf_images_incomplete`. That still takes about a second per page, so after three such pages the rest of the file is skipped, with the warning `pdf_page_error` for each page.

## How HTML and OpenDocument are read

`html5ever` builds a tree and does not name headings, lists, or tables. The `html` module walks that tree and emits those elements. Script, style, and anything that would need a network fetch stay out: an image that is not a `data:` URL is a warning, `html_external_image`. The tree stops at 200,000 nodes. Parsing also stops once elements are nested more than 256 deep, because the HTML parser scans its open stack on each tag. The walk itself stops at 64 and warns `html_depth_limit`. Size and hostile-file measurements are in [benchmarks/markup](../benchmarks/markup/README.md).

`extend-odf` already returns paragraphs, lists, tables, slides, and spreadsheet cells. The `odf` module maps those onto the same AST, after checking that embedded objects do not take too much to cut out. Text is one section, each sheet is a worksheet, and each slide is a slide. Speaker notes on a slide are read from the notes page. Ruby readings are left out, the same way phonetic guides are left out of spreadsheets.

## Adding a format

Implement `ParserAdapter`: `capabilities()` names the formats, `parse()` emits `DocumentEvent`s in the documented order. Extensions without a built-in parser arrive as `DocumentFormat::Other("epub")`. Return `EngineError` for unreadable files, emit `Warning` for parts that were skipped, and respect `ExtractionOptions::limits`.

## Parser rules

- Parser library types (`unpdf`, `undoc`, `html5ever`, `extend-odf`) never leave their modules.
- A panic inside a parser becomes `EngineError::ParseError` on native and mobile. `wasm32` aborts on panic, so there the Web Worker must be recreated.
- Threads that apps start have small stacks (512 KB on iOS), so `cadmustera-ffi` runs each extraction on a thread with 8 MB.
- Every parser must build for `wasm32-unknown-unknown` and Android/iOS. Keeping the parsers portable is the main reason the WASM target exists.

## CPU cores

One extraction uses one core by default. `ExtractionOptions::threads` allows more: a number is the most cores it keeps busy, 0 means all. The output is the same, and events still arrive on the calling thread. Only PDF pages are read in parallel, while images are still read one page after the other, so more than about 4 threads gain little ([measurements](../benchmarks/pdf/README.md)).

- **Server:** put documents in a queue whose number of workers times `threads` is at most the number of cores. For many documents, more workers with 1 thread each finish more per hour than fewer workers with several. Raise `threads` when one large document must be ready sooner. The memory of all workers adds up, so it can be the lower limit.
- **Mobile:** `threads` in the options of the React Native package. Leave cores to the app: 2, or the count the app already uses for other heavy work, is a better choice than 0.
- **Browser:** WebAssembly always uses one core, and the option has no effect. For several documents, start several Web Workers, at most `navigator.hardwareConcurrency - 1`, each with its own WASM instance and memory. Threads inside one instance would need a nightly Rust compiler and a cross-origin isolated page.

## Asset storage per platform

- **Native / CLI:** `extract_to_dir` (CLI: `export`) writes `images/<sha256>.<ext>` next to `document.md` and `document.json`, with relative links. To write images only, set `ExtractionOptions::temp_dir`, or `--assets-dir` on the CLI; `AssetMetadata.storage_uri` then holds the `file://` URI.
- **React Native:** `extractToDirectory` does the same and returns only a summary, so large documents never cross the bridge. `extractDocument` returns the whole AST, with images written to `tempDir`; without `tempDir`, asset extraction is off, and requesting it is an error.
- **Browser:** `extract_document` returns an `Extraction` handle. Read bytes with `asset_bytes(id)`, move them to OPFS or IndexedDB from the worker, then call `free()`. Alternatively, `extract_stream` delivers bytes as they are parsed.
