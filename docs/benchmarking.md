# Benchmarking & Quality Methodology

## Reporting Rules

- Never report a parser pass rate (did not crash) as extraction accuracy.
- Measure text completeness, character accuracy, reading order, table reconstruction, asset completeness, memory peak RSS, throughput, and native vs. WASM output parity independently.
- Every benchmark report must document the corpus, hardware specs, OS, Rust/crate versions, and `ExtractionOptions`.

## Tools

`fixtures/accuracy.py` compares word recall, precision, and reading order with independent readers (poppler or xpdf, python-docx, openpyxl, python-pptx). `fixtures/ground_truth.py` scores PDF reading order, tables, and headings against known Markdown, for a public set and one made by `fixtures/known_source.py`; results are in [benchmarks/pdf](../benchmarks/pdf/README.md). Throughput and memory have no script.

## Corpora

70 files from Mozilla pdf.js and Apache POI (`fixtures/fetch.py`), and the two sets with known text named above.
