# HTML and OpenDocument

Measured on 2026-12-28 with `html5ever` 0.40.1 and `duke-odf` 0.4.0 (the same code is now called `extend-odf`). Windows 11, Intel Core i5-13400F, 32 GB RAM, `rustc` 1.98.1, release build, one thread, default `ExtractionOptions`. The documents are built by `crates/cadmustera/tests/scale.rs`. Peak memory is the peak working set of that test process.

## Size

| Document | Input | Text kept | Time | Peak memory |
|---|---|---|---|---|
| 6,000 HTML paragraphs and a 40×6 table | 330 KB | 294 KB | 10 ms | 9.8 MB |
| 2,000 ODT paragraphs | 129 KB | 97 KB | 1.8 ms | |
| 500×10 ODS grid | 524 KB | 19 KB | 7.1 ms | |
| 200 slides | 30 KB | 1.7 KB | 0.6 ms | 6.6 MB for the three OpenDocument files |

The OpenDocument peak is the process that extracted the text, the grid, and the slides one after the other. A small HTML page finishes too quickly for a separate reading; the nest and the repeat cases below stay near 5 MB.

## Hostile files

| Case | Result | Time | Peak memory |
|---|---|---|---|
| 200,001 HTML elements | error at 200,000 nodes | 90 ms | 37 MB |
| 50,000 unclosed `<div>` tags | outer text kept, depth warning | 1.6 ms | 5.4 MB |
| A row repeated 1,000,000 times and a cell repeated 10,000 times | at most 32×32 cells, `odf_repeat_truncated` | 0.5 ms | 4.8 MB |
| A ZIP entry that declares 8 MB, with a 4 KB unpack cap | limit error, before the entry is read | under 0.1 ms | |
| `text:s` asking for 1,000,000 spaces | at most 10,000 spaces | included above | |

`cargo test` runs the same cases in the debug profile and fails if one of them takes several times longer than these numbers. A browser worker and a phone run the release build, which is the one measured here. WASM and device timings were not measured.

## What the tests also lock

Broken HTML still yields its text. Script, style, comments, and `noscript` stay out. A `colspan` of 5,000 is stored as 1,000. An image past the unpack cap is skipped with `html_image_skipped`. Nesting past 64 elements drops the buried text and warns `html_depth_limit`. An encrypted OpenDocument package is `EngineError::Encrypted`. A missing or broken `content.xml` is a parse error. Six sheets with `max_pages` 5 are refused. Flat XML keeps the shown cell text. One thread and four threads produce the same HTML and OpenDocument output.
