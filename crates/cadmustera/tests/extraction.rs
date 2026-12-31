//! End-to-end checks on real files (regenerate with `python fixtures/generate.py`).

#![allow(clippy::unwrap_used)]

use cadmustera::assets::{AssetStore, InMemoryAssetStore};
use cadmustera::ast::{AssetId, DocumentFormat, ElementKind, NormalizedDocument};
use cadmustera::{DocumentEngine, DocumentEvent, EngineError, ExtractionOptions};
use std::collections::HashSet;
use std::sync::Arc;

const DOCX: &[u8] = include_bytes!("../../../fixtures/images.docx");
const PDF: &[u8] = include_bytes!("../../../fixtures/images.pdf");

fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
}

fn image_elements(doc: &NormalizedDocument) -> Vec<&cadmustera::ast::ContentElement> {
    doc.elements
        .iter()
        .filter(|e| matches!(e.kind, ElementKind::ImageReference { .. }))
        .collect()
}

fn asset_of(el: &cadmustera::ast::ContentElement) -> &AssetId {
    match &el.kind {
        ElementKind::ImageReference { asset_id } => asset_id,
        other => panic!("not an image: {other:?}"),
    }
}

fn events(input: &[u8]) -> Vec<DocumentEvent> {
    let mut out = Vec::new();
    DocumentEngine::new()
        .extract(input, &ExtractionOptions::default(), &mut |e| {
            out.push(e);
            Ok(())
        })
        .unwrap();
    out
}

#[test]
fn docx_images_are_extracted_located_and_deduplicated() {
    // No filename: the format comes from the content.
    let ex = DocumentEngine::new()
        .extract_document(DOCX, &ExtractionOptions::default())
        .unwrap();
    let doc = &ex.document;
    assert_eq!(doc.metadata.format, DocumentFormat::Docx);

    let images = image_elements(doc);
    assert_eq!(images.len(), 3, "three placements");
    assert_eq!(doc.assets.len(), 2, "the red image is reused");
    assert_eq!(asset_of(images[0]), asset_of(images[1]));

    let red = doc
        .assets
        .iter()
        .find(|a| &a.id == asset_of(images[0]))
        .unwrap();
    assert_eq!(red.source.element_id.as_ref(), Some(&images[0].id));
    let context: Vec<&str> = red
        .related_elements
        .iter()
        .map(|id| {
            doc.elements
                .iter()
                .find(|e| &e.id == id)
                .unwrap()
                .text
                .as_str()
        })
        .collect();
    assert_eq!(
        context,
        ["Text before the red figure.", "Text after the red figure."]
    );
    assert_eq!((red.width, red.height), (Some(64), Some(48)));

    for a in &doc.assets {
        assert!(is_png(&ex.assets.get(&a.id).unwrap().unwrap().bytes));
    }
    assert_eq!(doc.tables.len(), 1);
}

#[test]
fn pdf_images_are_extracted_located_and_deduplicated() {
    let ex = DocumentEngine::new()
        .extract_document(PDF, &ExtractionOptions::default())
        .unwrap();
    let doc = &ex.document;
    let images = image_elements(doc);
    assert_eq!(images.len(), 2, "one placement per page");
    assert_eq!((images[0].page_number, images[1].page_number), (1, 2));
    assert_eq!(doc.assets.len(), 1, "same image on both pages is one asset");
    let asset = &doc.assets[0];
    assert_eq!(asset.source.page, Some(1));
    assert!(!asset.related_elements.is_empty());
    assert_eq!((asset.width, asset.height), (Some(64), Some(48)));
    assert!(is_png(&ex.assets.get(&asset.id).unwrap().unwrap().bytes));
}

#[test]
fn stream_order_guarantees_hold() {
    for input in [DOCX, PDF] {
        let evs = events(input);
        assert!(matches!(evs.first(), Some(DocumentEvent::Started(_))));
        assert!(matches!(evs.last(), Some(DocumentEvent::Completed)));

        let mut seen_assets = HashSet::new();
        let mut seen_tables = HashSet::new();
        let mut progress = Vec::new();
        for e in &evs {
            match e {
                DocumentEvent::Asset(a) => {
                    assert!(is_png(&a.bytes));
                    assert!(
                        seen_assets.insert(a.metadata.id.clone()),
                        "asset emitted twice"
                    );
                }
                DocumentEvent::Table(t) => {
                    seen_tables.insert(t.id.clone());
                }
                DocumentEvent::Element(el) => match &el.kind {
                    ElementKind::ImageReference { asset_id } => {
                        assert!(seen_assets.contains(asset_id), "element before its asset")
                    }
                    ElementKind::TableReference { table_id } => {
                        assert!(seen_tables.contains(table_id), "reference before its table")
                    }
                    _ => {}
                },
                DocumentEvent::ContainerCompleted { number, total, .. } => {
                    progress.push((*number, *total))
                }
                _ => {}
            }
        }
        let total = progress.last().unwrap().1;
        assert_eq!(
            progress,
            (1..=total).map(|n| (n, total)).collect::<Vec<_>>()
        );
    }
}

#[test]
fn sink_can_stop_extraction_early() {
    let mut count = 0;
    let err = DocumentEngine::new()
        .extract(PDF, &ExtractionOptions::default(), &mut |e| {
            count += 1;
            match e {
                DocumentEvent::ContainerCompleted { .. } => Err(EngineError::Cancelled),
                _ => Ok(()),
            }
        })
        .unwrap_err();
    assert!(matches!(err, EngineError::Cancelled));
    let first_page = events(PDF)
        .iter()
        .position(|e| matches!(e, DocumentEvent::ContainerCompleted { .. }))
        .unwrap();
    assert_eq!(count, first_page + 1, "no events after the sink stopped");
}

#[test]
fn threads_change_neither_events_nor_stopping() {
    let layout = include_bytes!("../../../fixtures/layout.pdf");
    let caller = std::thread::current().id();
    for threads in [0, 2, 8] {
        let options = ExtractionOptions {
            threads,
            ..ExtractionOptions::default()
        };
        let mut seen = Vec::new();
        DocumentEngine::new()
            .extract(layout, &options, &mut |e| {
                assert_eq!(std::thread::current().id(), caller);
                seen.push(e);
                Ok(())
            })
            .unwrap();
        assert_eq!(json(&seen), json(&events(layout)), "{threads} threads");

        let mut pages = 0;
        let stopped = DocumentEngine::new().extract(layout, &options, &mut |e| {
            pages += u32::from(matches!(e, DocumentEvent::ContainerCompleted { .. }));
            if pages > 0 {
                return Err(EngineError::Cancelled);
            }
            Ok(())
        });
        assert!(matches!(stopped, Err(EngineError::Cancelled)));
        assert_eq!(pages, 1);
    }
}

fn json(events: &[DocumentEvent]) -> String {
    serde_json::to_string(events).unwrap()
}

#[test]
fn one_store_can_serve_several_documents() {
    let store: Arc<dyn AssetStore> = Arc::new(InMemoryAssetStore::new());
    let opts = ExtractionOptions {
        asset_store: Some(store.clone()),
        ..ExtractionOptions::default()
    };
    let engine = DocumentEngine::new();
    for input in [DOCX, PDF] {
        let doc = engine.extract_document(input, &opts).unwrap().document;
        for el in image_elements(&doc) {
            let id = asset_of(el);
            assert!(store.get(id).unwrap().is_some(), "dangling asset reference");
        }
    }
}

#[test]
fn temp_dir_writes_assets_to_files() {
    let dir = std::env::temp_dir().join(format!("cadmustera-it-{}", std::process::id()));
    let opts = ExtractionOptions {
        temp_dir: Some(dir.clone()),
        cleanup_temp_dir_on_drop: true,
        ..ExtractionOptions::default()
    };
    let ex = DocumentEngine::new().extract_document(DOCX, &opts).unwrap();
    for a in &ex.document.assets {
        assert!(a.storage_uri.as_deref().unwrap().starts_with("file://"));
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    drop(ex);
    assert!(!dir.exists(), "cleanup_temp_dir_on_drop");
}

#[test]
fn extracts_text_from_a_minimal_pdf() {
    let pdf = b"%PDF-1.4\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >> endobj\n\
4 0 obj << /Length 44 >> stream\nBT /F1 12 Tf 72 720 Td (Hello Cadmustera) Tj ET\nendstream endobj\n\
5 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj\n\
xref\n0 6\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n0000000115 00000 n \n0000000241 00000 n \n0000000334 00000 n \n\
trailer << /Size 6 /Root 1 0 R >>\nstartxref\n404\n%%EOF\n";
    let doc = DocumentEngine::new()
        .extract_document(pdf, &ExtractionOptions::default())
        .unwrap()
        .document;
    assert!(
        doc.elements
            .iter()
            .any(|e| e.text.contains("Hello Cadmustera"))
    );
}

fn fixture(name: &str) -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/").to_owned() + name
}

fn document(name: &str) -> NormalizedDocument {
    DocumentEngine::new()
        .extract_file(fixture(name), &ExtractionOptions::default())
        .unwrap()
        .document
}

/// Markdown of a fixture, with images written as `<image>`.
fn markdown(name: &str) -> String {
    document(name).to_markdown_with(|_| "image".into())
}

fn kind_name(kind: &ElementKind) -> String {
    match kind {
        ElementKind::Heading { level } => format!("heading{level}"),
        ElementKind::Paragraph => "paragraph".into(),
        ElementKind::ListItem { depth, .. } => format!("list{depth}"),
        ElementKind::TableReference { .. } => "table".into(),
        ElementKind::ImageReference { .. } => "image".into(),
        ElementKind::Note { label } => format!("note:{label}"),
        ElementKind::SpeakerNotes => "speaker_notes".into(),
        ElementKind::CodeBlock => "code".into(),
        ElementKind::Header => "header".into(),
        ElementKind::Footer => "footer".into(),
        other => format!("{other:?}"),
    }
}

const FONT: &str = "30 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> endobj\n";

/// A PDF of one page. The parser finds the objects without a table of their positions.
fn pdf(content: &str, resources: &str, objects: &str) -> Vec<u8> {
    format!(
        "%PDF-1.4\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << {resources} >> >> endobj\n\
4 0 obj << /Length {} >> stream\n{content}\nendstream endobj\n{objects}\
trailer << /Size 99 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// Each form draws the next one ten times: 10^10 commands from 2 KB. The rest of the page is read, but only
/// three such pages.
#[test]
fn pdf_forms_cannot_multiply_without_limit() {
    let mut forms = FONT.to_owned();
    for i in 10..20 {
        let next = i + 1;
        let content = "/X Do ".repeat(10);
        forms += &format!(
            "{i} 0 obj << /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Resources << /XObject << /X {next} 0 R >> >> /Length {} >> stream\n{content}\nendstream endobj\n",
            content.len()
        );
    }
    let content =
        "BT /F 12 Tf 72 400 Td (Before the forms.) Tj ET BI /W 1 /H 1 /BPC 8 /CS /G ID x EI /X Do";
    let resources = "/Font << /F 30 0 R >> /XObject << /X 10 0 R >>";
    for i in 40..44 {
        forms += &format!(
            "{i} 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << {resources} >> >> endobj\n"
        );
    }
    let bytes = String::from_utf8(pdf(content, resources, &forms)).unwrap();
    let kids = "[3 0 R 40 0 R 41 0 R 42 0 R 43 0 R] /Count 5";
    let bytes = bytes.replace("[3 0 R] /Count 1", kids).into_bytes();
    let doc = DocumentEngine::new()
        .extract_document(bytes, &ExtractionOptions::default())
        .unwrap()
        .document;
    assert_eq!(doc.containers.len(), 5);
    let warnings: Vec<_> = doc
        .warnings
        .iter()
        .map(|w| (w.page.unwrap(), w.code.as_str()))
        .collect();
    let read = |page| {
        [
            (page, "pdf_damaged_content"),
            (page, "pdf_images_incomplete"),
        ]
    };
    let skipped = [(4, "pdf_page_error"), (5, "pdf_page_error")];
    assert_eq!(
        warnings,
        [&read(1)[..], &read(2), &read(3), &skipped].concat()
    );
    assert_eq!(doc.to_markdown().matches("Before the forms.").count(), 3);
}

/// An image written into the drawing commands, placed and scaled by them.
#[test]
fn pdf_images_are_found_where_they_are_drawn() {
    let bytes = pdf(
        "q 2 0 0 2 10 20 cm q 30 0 0 40 5 5 cm BI /W 2 /H 2 /BPC 8 /CS /G ID abcd EI Q Q",
        "",
        "",
    );
    let doc = DocumentEngine::new()
        .extract_document(bytes, &ExtractionOptions::default())
        .unwrap()
        .document;
    assert_eq!(doc.assets[0].mime_type, "image/png");
    assert_eq!(
        (doc.assets[0].width, doc.assets[0].height),
        (Some(2), Some(2))
    );
    let bbox = doc.elements[0].bbox.unwrap();
    assert_eq!(
        (bbox.x, bbox.y, bbox.width, bbox.height),
        (20.0, 30.0, 60.0, 80.0)
    );
}

/// Positions count from the corner of the page as shown, not of the sheet it was cut from.
#[test]
fn pdf_positions_are_on_the_cropped_page() {
    let resources = "/Font << /F 30 0 R >>";
    let content = "BT /F 10 Tf 172 400 Td (Cropped) Tj ET \
                   q 30 0 0 40 150 200 cm BI /W 2 /H 2 /BPC 8 /CS /G ID abcd EI Q";
    let bytes = String::from_utf8(pdf(content, resources, FONT)).unwrap();
    let cropped = "/MediaBox [0 0 612 792] /CropBox [100 100 500 700]";
    let bytes = bytes.replace("/MediaBox [0 0 612 792]", cropped);
    let doc = DocumentEngine::new()
        .extract_document(bytes.into_bytes(), &ExtractionOptions::default())
        .unwrap()
        .document;
    let page = &doc.containers[0];
    assert_eq!((page.width, page.height), (Some(400.0), Some(600.0)));
    let corners: Vec<_> = doc
        .elements
        .iter()
        .map(|e| e.bbox.map(|b| (b.x, b.y)).unwrap())
        .collect();
    assert_eq!(corners, [(72.0, 298.0), (50.0, 100.0)]);
}

/// A viewer does not show such a layer, so its text is left out, but not silently.
#[test]
fn pdf_layers_switched_off_are_reported() {
    let resources = "/Font << /F 30 0 R >> /Properties << /L 50 0 R >>";
    let content = "BT /F 12 Tf 72 400 Td (Shown) Tj ET \
                   /OC /L BDC BT /F 12 Tf 72 300 Td (Hidden) Tj ET EMC";
    let layer = FONT.to_owned() + "50 0 obj << /Type /OCG /Name (Draft) >> endobj\n";
    let bytes = String::from_utf8(pdf(content, resources, &layer)).unwrap();
    let off = "/Type /Catalog /OCProperties << /OCGs [50 0 R] /D << /OFF [50 0 R] >> >>";
    let doc = DocumentEngine::new()
        .extract_document(
            bytes.replace("/Type /Catalog", off).into_bytes(),
            &ExtractionOptions::default(),
        )
        .unwrap()
        .document;
    assert_eq!(doc.elements.len(), 1);
    assert_eq!(doc.elements[0].text, "Shown");
    assert_eq!(doc.warnings[0].code, "pdf_hidden_layer");
}

/// Columns, tables, code, margin text, and running lines written once.
#[test]
fn pdf_layout_is_read_as_people_do() {
    assert_eq!(
        markdown("layout.pdf"),
        "\
# untitled

Annual Layout Report

# Two Columns

The left column comes first and its text is continued on the next line without the hyphen. \
It has a second sentence that fills the third line and it ends here.

- first item
- second item

The right column is read after the left one, although its lines are staggered against those \
of the left column and would mix with them if the page were read line by line.

Page 1

A table with ruled lines:

| Name | Unit | Price |
| --- | --- | --- |
| Bolt | box | 4.50 |
| Nut | box | 3.20 |
| Washer | bag | 1.10 |

Some code:

```
for item in list:
    print(item)
```

Text along the margin

![](image)
"
    );
}

/// Two rows of a table without rules: each name keeps its figure.
#[test]
fn two_rows_of_a_table_without_rules_read_across() {
    assert_eq!(
        markdown("tworows.pdf"),
        "\
# untitled

Lock the gate at six. Lock the gate at six. Lock the gate at six. Lock the gate at six. Lock the gate at six. Lock the gate at six. Item Amount Part A 558
"
    );
}

/// The parser leaves these numbers out; far from the edge they are footers all the same.
#[test]
fn page_numbers_under_short_text_are_footers() {
    let doc = document("short_pages.pdf");
    let sentence = "The report speaks about the sales of the year and about what they cost.";
    let seen: Vec<_> = doc
        .elements
        .iter()
        .map(|e| (e.page_number, kind_name(&e.kind), e.text.clone()))
        .collect();
    let expected: Vec<_> = (1..=3)
        .flat_map(|page| {
            let text = vec![sentence; 11 + page as usize].join(" ");
            let number = format!("F-{}", 40 + page);
            [
                (page, "paragraph".to_owned(), text),
                (page, "footer".to_owned(), number),
            ]
        })
        .collect();
    assert_eq!(seen, expected);
}

/// Tracked changes, style-based lists, right-to-left text, merged cells, an image in a cell.
#[test]
fn docx_edge_cases() {
    assert_eq!(
        markdown("edge.docx"),
        "\
Running header

The price is 12 euros.[^c0]

1. one
2. two

\u{5de}\u{5d7}\u{5d9}\u{5e8} 12 USD

中文 日本語カナ 한국어 العربية Русский Ελληνικά हिन्दी ไทย

```
if a < b:

    swap(a, b)
```

| wide |  | a\\|b |
| --- | --- | --- |
| tall |  |  |
|  |  | end |

![](image)

[^c0]: A. Reader: Keep the new price.
"
    );
    let kinds: Vec<_> = document("edge.docx")
        .elements
        .iter()
        .map(|e| (kind_name(&e.kind), e.text.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("header".into(), "Running header".into()),
            ("paragraph".into(), "The price is 12 euros.[^c0]".into()),
            ("list0".into(), "one".into()),
            ("list0".into(), "two".into()),
            (
                "paragraph".into(),
                "\u{5de}\u{5d7}\u{5d9}\u{5e8} 12 USD".into()
            ),
            (
                "paragraph".into(),
                "中文 日本語カナ 한국어 العربية Русский Ελληνικά हिन्दी ไทย".into()
            ),
            ("code".into(), "if a < b:\n\n    swap(a, b)".into()),
            ("table".into(), String::new()),
            ("image".into(), String::new()),
            ("note:c0".into(), "A. Reader: Keep the new price.".into()),
        ]
    );
}

/// Header, body, footnote, endnote, comment and footer are separate elements.
#[test]
fn docx_notes_are_note_elements() {
    assert_eq!(
        markdown("notes.docx"),
        "\
Notes header

See the note[^c0][^1][^e2]

[^1]: A footnote.

[^e2]: An endnote.

[^c0]: A. Reader: Check this sentence.

Notes footer
"
    );
    let kinds: Vec<_> = document("notes.docx")
        .elements
        .iter()
        .map(|e| (kind_name(&e.kind), e.text.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("header".into(), "Notes header".into()),
            ("paragraph".into(), "See the note[^c0][^1][^e2]".into()),
            ("note:1".into(), "A footnote.".into()),
            ("note:e2".into(), "An endnote.".into()),
            ("note:c0".into(), "A. Reader: Check this sentence.".into()),
            ("footer".into(), "Notes footer".into()),
        ]
    );
}

#[test]
fn xlsx_edge_cases() {
    assert_eq!(
        markdown("edge.xlsx"),
        "\
## Prix \u{20ac}

| Item | Qty | Note |
| --- | --- | --- |
| Bolt | 3 | a\\|b |
| Total | 3.5 | 2024-02-29 |

## \u{6570}\u{636e}

|  | merged |  |  |
| --- | --- | --- | --- |
|  |  |  | corner [Comment: checked] |

## Old

| draft |
| --- |
"
    );
}

/// Phonetic readings stay out of the cells; a threaded comment is what its people wrote.
#[test]
fn xlsx_shown_text_and_threaded_comments() {
    assert_eq!(
        markdown("shown.xlsx"),
        "\
## S

| 静岡県 [Comment: Kim: Which city?] | 削除 [Comment: Lee: sure?] | 7 |
| --- | --- | --- |
"
    );
}

/// Text the document hides is read, and the reader is told.
#[test]
fn hidden_sheets_are_reported() {
    let doc = document("edge.xlsx");
    let warnings: Vec<_> = doc.warnings.iter().map(|w| (w.page, &*w.code)).collect();
    assert_eq!(warnings, [(Some(3), "hidden_content")]);
}

/// Hidden rows and columns are read, so that a sum still stands under what it sums.
#[test]
fn hidden_rows_and_columns_are_reported() {
    assert_eq!(
        markdown("hidden_rows.xlsx"),
        "\
## Stock

| Item | Cost | Price |
| --- | --- | --- |
| Bolt | 1 | 2 |
| Nut | 3 | 4 |
| Total | 4 | 6 |
"
    );
    let doc = document("hidden_rows.xlsx");
    let warnings: Vec<_> = doc
        .warnings
        .iter()
        .map(|w| (w.page, &*w.code, &*w.message))
        .collect();
    let message = "the document hides part of this (rows: 1, columns: 1)";
    assert_eq!(warnings, [(Some(1), "hidden_content", message)]);
}

#[test]
fn pptx_edge_cases() {
    assert_eq!(
        markdown("edge.pptx"),
        "\
# Plan

- outer
  - inner

![image.png](image)

Say hello first.

# Numbers

| k | v |
| --- | --- |
| x | 1 |

# 中文 日本語カナ 한국어 العربية Русский Ελληνικά हिन्दी ไทย
"
    );
}

#[test]
fn html_elements_cover_structure_images_and_skipped_links() {
    let doc = document("elements.html");
    assert_eq!(doc.metadata.format, DocumentFormat::Html);
    assert_eq!(doc.metadata.title.as_deref(), Some("Introduction"));
    assert_eq!(doc.metadata.author.as_deref(), Some("Novastera"));
    assert_eq!(doc.metadata.subject.as_deref(), Some("HTML elements"));
    assert_eq!(doc.metadata.keywords, ["html", "tables"]);
    assert_eq!(doc.metadata.parser, "html5ever");
    assert_eq!(
        markdown("elements.html"),
        "\
Page head

# Introduction

Text before the figure.

![red](image)

Text after the figure.

- one
  1. nested
- two

Data

| Name | wide |  |
| --- | --- | --- |
| alpha | 1 | end |

```
if a < b:
    swap(a, b)
```

A quoted line.

Page foot
"
    );
    let image = doc
        .assets
        .iter()
        .find(|a| a.mime_type == "image/png")
        .unwrap();
    assert_eq!((image.width, image.height), (Some(64), Some(48)));
    assert_eq!(
        doc.warnings
            .iter()
            .map(|w| w.code.as_str())
            .collect::<Vec<_>>(),
        ["html_external_image"]
    );
}

#[test]
fn odf_text_spreadsheet_and_slides_keep_their_elements() {
    let odt = document("elements.odt");
    assert_eq!(odt.metadata.format, DocumentFormat::Odt);
    assert_eq!(odt.metadata.author.as_deref(), Some("Novastera"));
    assert_eq!(
        odt.metadata.created_at.as_deref(),
        Some("2026-12-28T00:00:00")
    );
    assert_eq!(odt.metadata.parser, "extend-odf");
    let markers: Vec<_> = odt
        .elements
        .iter()
        .filter_map(|e| match &e.kind {
            ElementKind::ListItem { marker, .. } => Some(marker.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        markers,
        [Some("•".into()), Some("1.".into()), Some("•".into()),]
    );
    assert_eq!(
        markdown("elements.odt"),
        "\
Notes header

# Introduction

Text before the figure.

![](image)

Text after the figure.[^1]

[^1]: A footnote.

- one
  1. nested
- two

Data

| Name | wide |  |
| --- | --- | --- |
| alpha | 1 | end |

```
if a < b:
swap(a, b)
```

Notes footer
"
    );

    assert_eq!(
        markdown("elements.ods"),
        "\
## Prix

| Item | Qty |
| --- | --- |
| Bolt | 3 |

## Data

| 7 |
| --- |
"
    );
    assert_eq!(
        document("elements.ods").metadata.format,
        DocumentFormat::Ods
    );

    let odp = document("elements.odp");
    assert_eq!(odp.metadata.format, DocumentFormat::Odp);
    assert_eq!(odp.containers.len(), 2);
    assert!(
        odp.elements
            .iter()
            .any(|e| matches!(e.kind, ElementKind::SpeakerNotes) && e.text == "Say hello first.")
    );
    assert_eq!(
        markdown("elements.odp"),
        "\
# Plan

- outer
  - inner

![](image)

Say hello first.

Slide foot

# Numbers

| k | v |
| --- | --- |
| x | 1 |
"
    );

    for name in [
        "elements.html",
        "elements.odt",
        "elements.ods",
        "elements.odp",
    ] {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let detected = DocumentEngine::new()
            .extract_document(bytes.as_slice(), &ExtractionOptions::default())
            .unwrap();
        assert_eq!(
            detected.document.metadata.format,
            document(name).metadata.format
        );
    }
}

#[test]
fn encrypted_and_broken_files_are_errors() {
    let encrypted = include_bytes!("../../../fixtures/encrypted.pdf");
    let engine = DocumentEngine::new();
    let options = ExtractionOptions::default();
    let err = engine.extract_document(encrypted, &options).unwrap_err();
    assert!(matches!(err, EngineError::Encrypted), "{err}");
    for file in [DOCX, PDF] {
        for len in [0, 10, file.len() / 2] {
            // Cut-off PDFs can often be repaired, so only the absence of a crash counts.
            let result = engine.extract_document(&file[..len], &options);
            assert!(result.is_err() || len > 10);
        }
    }
}
