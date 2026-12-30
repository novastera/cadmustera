# Canonical Document AST

`cadmustera::ast` is the format- and editor-independent representation of a document. Parsers produce it; Markdown, JSON, and applications (chunking, embeddings, editors) read from it. Rust, WebAssembly, and React Native share the same types.

## Design rules

- **Editor-independent**: editor formats are produced by converters, never stored as the canonical form.
- **Assets stay outside**: the AST holds metadata and ids; bytes live in an `AssetStore`, in files, or in the event stream.
- **Compact**: empty and default fields are left out of the JSON. A missing `row_span` is 1, a missing `text` is empty.
- **Versioned**: each document carries `schema_version`, so a stored AST can be chunked or embedded again without the file.

## Structure

`NormalizedDocument` has these lists:

| Field | Content |
|---|---|
| `metadata` | format, title, author, dates, `container_count`, source name and size, SHA-256, parser |
| `containers` | pages, slides, worksheets, or sections, with number, title, and page size |
| `elements` | the content, in reading order |
| `tables` | cells by row and column; merged cells once, empty cells left out |
| `assets` | images: MIME type, SHA-256, dimensions, `storage_uri`, first placement, nearby text |
| `annotations` | OCR or vision results added by the application |
| `warnings` | what could not be read, with a stable `code` |

Element kinds: `heading` (level), `paragraph`, `list_item` (depth, marker), `table_reference`, `image_reference`, `note` (footnote or endnote, referenced as `[^label]`), `speaker_notes`, `code_block`, `header`, `footer`. New kinds may be added.

Each element has the number of its page, its heading as `parent_id`, the text direction when it isn't left to right, and for PDF its `bbox` in points, with the origin at the bottom left of the page as it is shown (cropped and turned).

## Ids

`DocumentId` and `AssetId` come from the content (SHA-256): the same file or image always has the same id. `ElementId`, `ContainerId`, and `TableId` are positions within the document. They are the same each time the same version of the engine reads the same file, but a later version may split text differently.

## What is guessed

PDF files rarely say what is a heading or a table. Heading levels come from font size relative to the body text, code from monospaced fonts, and tables from lines or alignment. Office, HTML, and OpenDocument files declare these, and they are taken as declared.

## What is hidden

Hidden sheets, slides, rows, columns, and text of Office files are read like the rest, with the warning `hidden_content` for their page. Its message says what is hidden, and how much. PDF text on layers that are switched off is left out, with the warning `pdf_hidden_layer`. A reader of the document sees neither, so check before showing hidden text or giving it to a model.

## Derived content

Results from OCR or vision models belong in `DerivedAnnotation`, marked `ocr_generated` or `vlm_derived`. The engine never produces them, so everything else in the document was read from the file.
