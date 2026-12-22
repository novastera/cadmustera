# PDF Benchmarks

Measured on 2026-12-22 with `unpdf` 0.59.0 on Windows 11, default `ExtractionOptions`.

## Accuracy

1 is best.

| | Overall | Reading order | Tables | Headings |
|---|---|---|---|---|
| 200 PDFs with hand-checked Markdown | 0.903 | 0.927 | 0.880 | 0.841 |
| 47 documents with known text | 0.873 | 0.951 | 0.664 | 0.845 |

- **200 PDFs:** [opendataloader-bench](https://github.com/opendataloader-project/opendataloader-bench) with its own evaluator, run by `fixtures/ground_truth.py`. `unpdf` uses this set as a regression check, so it may flatter the result.
- **47 documents:** built by `fixtures/known_source.py`, which prints Markdown in six languages to PDF with Chrome and Word. 98.3% of the words are found, and 73.3% of the lines of code are kept. A few of our layout rules were corrected with this set, so it is not entirely unseen.

Weak spots:

- Tables without lines in two-column pages (0.21).
- Arabic and Hebrew: reading order 0.77, tables 0.32 and 0.18. 81% of the Arabic words are found; in Hebrew, Chinese, Japanese, and Korean nearly all are.
- Words that a PDF stores in logical right-to-left order can come out reversed.
- Bullets stored as code 0x7F, as ReportLab does, are lost, and the list items run together.

## Speed and memory

CLI `export --threads n`, 16 logical cores, release build without LTO, one run each (give or take 20%):

| Threads | 1 | 2 | 4 | 8 | 0 (all 16) | Peak memory |
|---|---|---|---|---|---|---|
| 2000 pages, 45 MB | 13.4 s | 7.8 s | 5.7 s | 5.2 s | 5.1 s | 155 MB |
| `freeculture.pdf`, 352 pages | 3.3 s | 2.6 s | 2.2 s | 2.1 s | 2.1 s | 224–229 MB |
| `tracemonkey.pdf`, 14 pages | 0.42 s | 0.33 s | 0.29 s | 0.25 s | 0.23 s | 28–36 MB |

The output is identical for any number of threads. Reading positions (about 1 ms per page) and packing images is done one page at a time, which limits the gain. Half of the time and most of the memory of `freeculture.pdf` go to one fax-coded scan of 93 megapixels.

The CLI is 9.6 MB.
