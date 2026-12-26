# PDF Benchmarks

Measured on 2026-12-26 with `unpdf` 0.65.0 on Windows 11, default `ExtractionOptions`.

## Accuracy

1 is best.

| | Overall | Reading order | Tables | Headings |
|---|---|---|---|---|
| 200 PDFs with hand-checked Markdown | 0.904 | 0.928 | 0.880 | 0.847 |
| 47 documents with known text | 0.880 | 0.955 | 0.662 | 0.859 |

- **200 PDFs:** [opendataloader-bench](https://github.com/opendataloader-project/opendataloader-bench) with its own evaluator, run by `fixtures/ground_truth.py`. `unpdf` uses this set as a regression check, so it may flatter the result.
- **47 documents:** built by `fixtures/known_source.py`, which prints Markdown in six languages to PDF with Chrome and Word. 99.4% of the words are found, and 73.0% of the lines of code are kept. A few of our layout rules were corrected with this set, so it is not entirely unseen.

Weak spots:

- Tables without lines in two-column pages (0.20).
- Arabic and Hebrew: reading order 0.80 and 0.77, tables 0.32 and 0.18. 97% of the Arabic words are found; in Hebrew, Chinese, Japanese, and Korean nearly all are.
- Words that a PDF stores in logical right-to-left order can come out reversed.

## Speed and memory

CLI `export --threads n`, 16 logical cores, release build without LTO, one run each (give or take 20%):

| Threads | 1 | 2 | 4 | 8 | 0 (all 16) | Peak memory |
|---|---|---|---|---|---|---|
| 2000 pages, 45 MB | 8.1 s | 4.9 s | 3.4 s | 2.9 s | 2.5 s | 148 MB |
| `freeculture.pdf`, 352 pages | 1.9 s | 1.6 s | 1.4 s | 1.3 s | 1.2 s | 213–220 MB |
| `tracemonkey.pdf`, 14 pages | 0.26 s | 0.20 s | 0.13 s | 0.19 s | 0.14 s | 21–26 MB |

The output is identical for any number of threads. Packing images is done one page at a time, which limits the gain. Half of the time and most of the memory of `freeculture.pdf` go to one fax-coded scan of 93 megapixels.

The CLI is 9.6 MB.
