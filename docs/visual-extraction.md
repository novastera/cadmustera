# Images & Assets

Embedded images are extracted with their **original bytes** (JPEG stays JPEG, JPEG 2000 stays JPEG 2000; other PDF image data, including JBIG2 and CCITT fax, becomes PNG), MIME type, SHA-256, and pixel dimensions.

## Identity and deduplication

An asset's id is `asset_<first 16 hex of sha256>`. The same image placed several times is one asset with several `ImageReference` elements. The same image in two documents has the same id, so one `AssetStore` can safely serve many documents.

## Location and context

- `AssetMetadata.source` records the first placement: page and element.
- `AssetMetadata.related_elements` has the text elements just before and after that placement, useful as context for a vision model or as alt text.
- Every placement is an `ImageReference` element with its own `bbox` (PDF), `parent_id` (nearest heading), and alt text (Office).

## Limits

Images larger than `ResourceLimits::max_image_width`, `max_image_height`, or `max_image_pixels` are skipped with an `image_dimension_limit` warning.

## OCR and vision models

These run in the application, not in the engine. A page with graphics but no text gets a `no_text` warning: that is the signal to run OCR on it. Store their results as `DerivedAnnotation`s with `ContentOrigin::OcrGenerated` or `ContentOrigin::VlmDerived`, so generated text is never mixed with original content.

## Known limitations

- Vector graphics, charts drawn as paths, and Office shapes are not rasterized. The engine does not render pages. Text inside Office shapes, the data of PowerPoint charts, and comments on Word text, slides, and worksheet cells are extracted; text in SmartArt is not.
- WMF and EMF images are passed on as they are; browsers and vision models usually cannot read them.
- A full-page image behind text (a scan with a text layer) comes before the text of its page.
