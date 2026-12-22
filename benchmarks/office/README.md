# Office Benchmarks

Measured on 2026-12-22 with `undoc` 0.32.0, default `ExtractionOptions`. 1 is best, except for extra words.

29 documents with known text (9 English, 6 Chinese, 6 Japanese, 2 Korean, 3 Arabic, 3 Hebrew), the same as in the [PDF benchmark](../pdf/README.md). Microsoft Word saved them as DOCX and DOC; the PPTX files were made with `python-pptx`, one slide per heading.

| | Words found | Extra words | Reading order | Tables | Headings |
|---|---|---|---|---|---|
| DOCX | 1.000 | 0.000 | 0.997 | 0.994 | 0.991 |
| DOC | 1.000 | 0.000 | 0.995 | 0.994 | 0.987 |
| PPTX | 0.999 | 0.000 | 0.961 | 0.994 | 0.897 |

At least 99.6% of the words are found in every language and format. The PPTX heading score is lower because every slide title is a first-level heading, while the reference has several levels.

Not measured this way: XLSX, XLS, PPT, and other languages. Test files cover them with single examples.
