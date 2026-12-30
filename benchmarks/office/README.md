# Office Benchmarks

Measured on 2026-12-30 with `undoc` 0.40.0 on macOS (Apple M1 Pro), default `ExtractionOptions`. 1 is best. The DOC scores are from 2026-12-28 with `undoc` 0.38.1 on Windows, where Microsoft Word is the reference; 0.40.0 extracts the same text from these files.

## Accuracy

`fixtures/accuracy.py` compares each file with an independent reader: python-docx plus footnotes, endnotes and comments for DOCX; Microsoft Word for DOC; openpyxl plus cell values, comments, threaded comments and chart labels for XLSX; python-pptx plus slide comments and chart caches for PPTX. Drawing text is counted once: Word also stores a VML fallback copy of each shape. The committed fixtures are included. `cargo test` also checks their exact Markdown, and for `edge.docx` and `notes.docx` the kind of each element.

| File | Recall | Precision | Order | Notes |
|---|---|---|---|---|
| `edge.docx`, `notes.docx`, `images.docx` | 1.00 | 1.00 | 1.00 | match |
| `comment.docx`, `footnotes.docx`, `endnotes.docx`, `headerFooter.docx`, `rtl.docx` | 1.00 | 1.00 | 1.00 | match |
| `footnote.doc`, `innertable.doc`, `table-merges.doc`, `picture.doc` | 1.00 | 1.00 | 1.00 | match |
| `HeaderFooterUnicode.doc` | 1.00 | 1.00 | 0.88 | 0 |
| `Fuzzed.doc` | 0.98 | 0.97 | 0.98 | 1 |
| `edge.xlsx`, `shown.xlsx`, `unicodeSheetName.xlsx`, `xlsx-corrupted.xlsx` | 1.00 | 1.00 | 1.00 | 0 |
| `WithChart.xlsx` | 0.75 | 1.00 | 0.75 | 0 |
| `edge.pptx`, `45545_Comment.pptx`, `with_japanese.pptx`, `table_test.pptx` | 1.00 | 1.00 | 0.98–1.00 | match |
| `bar-chart.pptx` | 1.00 | 1.00 | 0.70 | 0 |
| `KEY02.pptx` | 0.92 | 0.86 | 0.92 | 0 |
| `saut_page.docx` | 0.80 | 0.67 | 0.80 | 0 |
| `shapes-with-text.docx` | 1.00 | 1.00 | 1.00 | 0 |

A note count matches when every comment, footnote and endnote in the file is a note element.

Weak spots:

- `WithChart.xlsx`: sheet numbers are extracted; chart series names `1st Column` and `2nd Column` are not.
- `saut_page.docx`: a page break splits `BLABLA` into `BLA` and `BLA`.
- `KEY02.pptx`: the reference keeps `9HTML5` as one word; we write `9 HTML5`.
- XLS and PPT have no independent reader here, so those rows only show counts.
- `picture.xlsx` and `deep-table-cell.docx` have no reference: the independent reader fails on them.

Not remeasured: the 29 documents with known text last scored on 2026-12-22 with `undoc` 0.32.0. That script was not kept.