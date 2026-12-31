# Test Fixtures

## Committed: small synthetic files

Used by `crates/cadmustera/tests/extraction.rs`, which compares most of them with their exact Markdown. Regenerate with `python fixtures/generate.py` (requires `python-docx`, `python-pptx`, `openpyxl`, `Pillow`, `reportlab`).

| File | Covers |
|---|---|
| `images.docx`, `images.pdf` | the same image placed twice, a table |
| `layout.pdf` | two staggered columns, hyphenation, list, ruled table, code, rotated text, running lines, a page without text |
| `tworows.pdf` | two rows of a table without rules: each name keeps its figure |
| `short_pages.pdf` | text that ends early, with the page number right under it |
| `edge.docx` | tracked changes, style-based lists, eight scripts besides Latin and Hebrew, code, merged cells, an image in a cell, a comment |
| `notes.docx` | header, footer, footnote, endnote and comment, each as its own element |
| `edge.xlsx` | two sheets, non-Latin names, merged cells, a date, `\|` in text |
| `shown.xlsx` | Japanese phonetic readings left out, a threaded comment, a comment whose runs split a word |
| `hidden_rows.xlsx` | a hidden row and a hidden column, read and reported |
| `edge.pptx` | nested bullets, speaker notes, table, picture, the same scripts, an empty slide, an empty text box |
| `encrypted.pdf` | needs a password |
| `elements.html` | heading, list, table, code, header, footer, embedded image, an image that is not fetched |
| `elements.odt` | the same kinds of elements in an OpenDocument text, plus a footnote |
| `elements.ods` | two sheets |
| `elements.odp` | two slides, a picture, speaker notes |

Edge cases, hostile sizes, and time budgets for HTML and OpenDocument are built in memory by `crates/cadmustera/tests/scale.rs`. They are not committed files. Measurements: [benchmarks/markup](../benchmarks/markup/README.md).

`python fixtures/generate.py big` writes `corpus/big.pdf` (2000 pages, 45 MB) for memory and speed checks.

## Downloaded: reference corpus

`python fixtures/fetch.py` downloads 70 real files (about 45 MB) into `corpus/`, which git ignores. They come from Mozilla pdf.js and Apache POI (both Apache-2.0), pinned to a commit, and include scans, JPEG 2000 and JBIG2 images, Arabic and vertical Japanese, legacy Office files, encrypted, truncated, and fuzzed files, and an XML bomb.

`python fixtures/accuracy.py` compares the extracted text of all these files with independent readers, including comments, footnotes, endnotes, spreadsheet numbers and chart caches. It also checks that Word comments and notes come out as note elements. Read the notes at its top before trusting a low score.

`python fixtures/ground_truth.py <dir>` scores PDF output against 200 documents with hand-checked Markdown, and can run other tools for comparison. `python fixtures/known_source.py <dir> <out>` builds a second set for it: 47 documents in six languages printed to PDF from Markdown, so the right answer is known exactly. Don't tune layout code on them. Results: [benchmarks/pdf](../benchmarks/pdf/README.md) and [benchmarks/office](../benchmarks/office/README.md).
