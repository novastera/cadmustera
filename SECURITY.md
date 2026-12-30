# Security Policy

## Threat Model

All documents processed by Cadmustera are treated as **untrusted input**. Parsers and asset extractors must guard against:

- Decompression bombs (ZIP/XML/stream expansion attacks)
- Deeply nested or recursive PDF/Office object graphs
- Malformed fonts, character maps, and image headers
- Excessive memory allocation and unbounded buffering
- Path traversal or script execution from embedded macros/hyperlinks/JavaScript

The core engine performs **no implicit network requests**, executes **no embedded scripts**, and collects **no telemetry**.

## Resource Limits

Configure `cadmustera::ResourceLimits` (via `ExtractionOptions::limits`) when processing untrusted documents:

- `max_input_bytes`
- `max_pages` (pages, slides, or worksheets)
- `max_image_width` / `max_image_height` / `max_image_pixels`
- `max_decompressed_bytes` (what an Office or OpenDocument file may unpack to, and quota for asset files written to disk)
- HTML trees stop at 200,000 nodes, and parsing stops past 256 nested elements
- OpenDocument repeated rows and columns are kept to 32 copies. A sheet stops after 5,000 rows, and a column past index 256 is dropped
- OpenDocument files are refused when cutting out their embedded formulas and documents would mean reading more than 64 MB of the tags around them

A panic inside a parser is returned as an error on native and mobile targets rather than aborting the host. On `wasm32`, a panic traps the instance; recreate the Web Worker.

## Known Gaps

- **A stack overflow or running out of memory cannot be caught** and ends the process. No file is known to cause a stack overflow, but servers that accept files from strangers should extract in a separate process with a memory limit.
- **No time limit.** Use a `CancellationToken`, which is checked before every event, or a process with a timeout. Small files can take seconds: 60 nested Word tables in 16 KB take about 2 seconds, a PDF page with 200,000 pieces of text in 1 MB about 6.
- **No memory limit** besides the ones above. A PDF needs roughly three times its file size at peak. An image is unpacked before its size can be checked: 0.7 MB can take 550 MB.
- **No concurrency limit.** Each extraction keeps up to `ExtractionOptions::threads` cores busy (1 by default), and nothing limits how many extractions run at once. Put them in a queue; see [CPU cores](docs/architecture.md#cpu-cores).
- Password-protected files are rejected with `EngineError::Encrypted`; there is no way to pass a password.

## Reporting a Vulnerability

Please report security vulnerabilities privately to the repository maintainers via GitHub Security Advisories (or email `info@novastera.com` if private advisory reporting is unavailable) rather than opening a public issue. Include:

- Affected crate(s) and version
- Minimal reproduction document or test case (if safe to share)
- Observed behavior (panic, OOM, infinite loop, crash, etc.)
