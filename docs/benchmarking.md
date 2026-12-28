# Benchmarking & Quality Methodology

## Reporting Rules

- Never report a parser pass rate (did not crash) as extraction accuracy.
- Measure text completeness, character accuracy, reading order, table reconstruction, asset completeness, memory peak RSS, throughput, and native vs. WASM output parity independently.
- Every benchmark report must document the corpus, hardware specs, OS, Rust/crate versions, and `ExtractionOptions`.

## Tools

`fixtures/accuracy.py` compares word recall, precision, and reading order with independent readers: poppler or xpdf for PDF; python-docx plus footnotes, endnotes and comments for DOCX; Microsoft Word or antiword for DOC; openpyxl plus cell values, comments, threaded comments and chart labels for XLSX; python-pptx plus slide comments and chart caches for PPTX. It also counts note elements. XLS and PPT have no reference here and only show counts. `fixtures/ground_truth.py` scores PDF reading order, tables, and headings against known Markdown, for a public set and one made by `fixtures/known_source.py`. Results: [benchmarks/pdf](../benchmarks/pdf/README.md) and [benchmarks/office](../benchmarks/office/README.md). Throughput and memory have no script.

`cargo test` checks the committed fixtures in `fixtures/` against their exact Markdown. `edge.docx` and `notes.docx` also check that headers, comments, footnotes and endnotes are the right element kinds.

## Corpora

70 files from Mozilla pdf.js and Apache POI (`fixtures/fetch.py`), the committed fixtures, and the two PDF sets with known text named above.
