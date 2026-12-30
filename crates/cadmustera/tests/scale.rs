//! Edge cases, size, and budgets for HTML and OpenDocument.
//!
//! The files are built in memory. A phone or a browser worker runs one thread
//! and has little RAM, so a repeated sheet or a deep tree has to stay small,
//! and a document of a few hundred kilobytes has to finish quickly.
//!
//! Time limits below are for the debug test profile, which is much slower than
//! the release build a phone runs. They exist so a blow-up fails `cargo test`.
//! Release numbers are in `benchmarks/markup/README.md`.

#![allow(clippy::unwrap_used)]

use cadmustera::ast::{DocumentFormat, ElementKind, NormalizedDocument};
use cadmustera::{DocumentEngine, EngineError, ExtractionOptions};
use std::time::{Duration, Instant};

const NS: &str = concat!(
    r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
    r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
    r#"xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" "#,
    r#"xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" "#,
    r#"xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0""#,
);

/// One sentence used so size tests have real text, not a single repeated token.
const SENTENCE: &str = "The quick brown fox jumps over the lazy dog. ";

fn engine() -> DocumentEngine {
    DocumentEngine::new()
}

fn named(filename: &str) -> ExtractionOptions {
    ExtractionOptions {
        filename: Some(filename.to_owned()),
        threads: 1,
        ..ExtractionOptions::default()
    }
}

fn extract(bytes: &[u8], options: &ExtractionOptions) -> Result<NormalizedDocument, EngineError> {
    engine()
        .extract_document(bytes, options)
        .map(|extraction| extraction.document)
}

fn within<T>(limit: Duration, label: &str, body: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let value = body();
    let elapsed = started.elapsed();
    if std::env::var_os("CADMUSTERA_BUDGET").is_some() {
        eprintln!(
            "budget {label} us={} ms={}",
            elapsed.as_micros(),
            elapsed.as_millis()
        );
    }
    assert!(
        elapsed <= limit,
        "{label} took {elapsed:?}, budget is {limit:?}"
    );
    value
}

fn retained(doc: &NormalizedDocument) -> usize {
    let mut bytes = 0usize;
    for element in &doc.elements {
        bytes += element.text.len();
    }
    for table in &doc.tables {
        for cell in &table.cells {
            bytes += cell.text.len();
        }
    }
    bytes
}

fn warn_codes(doc: &NormalizedDocument) -> Vec<&str> {
    doc.warnings
        .iter()
        .map(|warning| warning.code.as_str())
        .collect()
}

struct ZipEntry<'a> {
    name: &'a str,
    data: &'a [u8],
    /// Size written into the ZIP headers. Larger than `data` for a declared bomb.
    declared: u32,
}

fn zip_stored(entries: &[ZipEntry<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = u32::try_from(out.len()).unwrap();
        let name = entry.name.as_bytes();
        let mut header = Vec::with_capacity(26);
        header.extend_from_slice(&20u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        header.extend_from_slice(&u32::try_from(entry.data.len()).unwrap().to_le_bytes());
        header.extend_from_slice(&entry.declared.to_le_bytes());
        header.extend_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&header);
        out.extend_from_slice(name);
        out.extend_from_slice(entry.data);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&header);
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let start = u32::try_from(out.len()).unwrap();
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 4]);
    let count = u16::try_from(entries.len()).unwrap();
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&u32::try_from(central.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn package(mime: &str, content: &str) -> Vec<u8> {
    zip_stored(&[
        ZipEntry {
            name: "mimetype",
            data: mime.as_bytes(),
            declared: u32::try_from(mime.len()).unwrap(),
        },
        ZipEntry {
            name: "content.xml",
            data: content.as_bytes(),
            declared: u32::try_from(content.len()).unwrap(),
        },
    ])
}

fn content(family: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {NS}><office:body><office:{family}>{body}</office:{family}></office:body></office:document-content>"#
    )
}

/// Broken tags, scripts, a huge colspan, and an image past the unpack cap.
#[test]
fn html_edges_keep_text_and_drop_what_a_page_must_not_run() {
    let html = "\
<!DOCTYPE html><html><body>
<p>kept &amp; shown</p>
<script>password = \"hunter2\"</script>
<style>body { color: red }</style>
<!-- secret-token -->
<noscript>enable javascript</noscript>
<p>one<br>two</p>
<ol start=\"3\"><li>third</li></ol>
<table><tr><td colspan=\"5000\">wide</td></tr></table>
<p>中文</p>
<img alt=\"remote\" src=\"https://example.invalid/a.png\">
<img alt=\"big\" src=\"data:image/png;base64,QUJDQUJDQUJDQUJD\">
</body></html>";
    let mut options = named("page.html");
    options.limits.max_decompressed_bytes = 8;
    let doc = extract(html.as_bytes(), &options).unwrap();
    let text = doc
        .elements
        .iter()
        .map(|element| element.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("kept & shown"));
    assert!(text.contains("one two"));
    assert!(text.contains("中文"));
    assert!(!text.contains("hunter2"));
    assert!(!text.contains("secret-token"));
    assert!(!text.contains("enable javascript"));
    assert!(!text.contains("color"));
    assert!(doc.elements.iter().any(|element| {
        matches!(
            &element.kind,
            ElementKind::ListItem { marker: Some(marker), .. } if marker == "3."
        ) && element.text == "third"
    }));
    let table = doc.tables.first().unwrap();
    assert_eq!(table.cells.len(), 1);
    assert_eq!(table.cells[0].col_span, 1000);
    assert_eq!(table.cols, 1000);
    assert!(warn_codes(&doc).contains(&"html_external_image"));
    assert!(warn_codes(&doc).contains(&"html_image_skipped"));
    assert!(doc.assets.is_empty());

    let mut tiny = named("page.html");
    tiny.limits.max_input_bytes = 32;
    let err = extract(&[b'x'; 64], &tiny).unwrap_err();
    assert!(matches!(
        err,
        EngineError::ResourceLimitExceeded {
            limit: "max_input_bytes",
            ..
        }
    ));
}

/// Nesting past the walk limit is cut. The outer text stays.
#[test]
fn html_deep_tree_is_cut_at_64() {
    let mut html = String::from("<!DOCTYPE html><html><body><p>kept</p>");
    for _ in 0..80 {
        html.push_str("<div>");
    }
    html.push_str("<p>buried</p>");
    for _ in 0..80 {
        html.push_str("</div>");
    }
    html.push_str("</body></html>");
    let doc = extract(html.as_bytes(), &named("deep.html")).unwrap();
    let text = doc
        .elements
        .iter()
        .map(|element| element.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("kept"));
    assert!(!text.contains("buried"));
    assert!(warn_codes(&doc).contains(&"html_depth_limit"));
}

/// More elements than the tree sink allows is an error, and it stays fast.
/// Siblings, so this measures the node cap and not nesting.
#[test]
fn html_node_bomb_stops_at_the_cap() {
    let mut html = String::with_capacity(200_001 * 11 + 32);
    html.push_str("<!DOCTYPE html><html><body>");
    for _ in 0..200_001 {
        html.push_str("<div></div>");
    }
    html.push_str("</body></html>");
    let err = within(Duration::from_secs(15), "html node bomb", || {
        extract(html.as_bytes(), &named("bomb.html")).unwrap_err()
    });
    assert!(
        matches!(
            err,
            EngineError::ResourceLimitExceeded {
                limit: "max_decompressed_bytes",
                ..
            }
        ),
        "{err:?}"
    );
}

/// Tens of thousands of unclosed tags used to make the parser scan its open
/// stack on every tag. The outer text stays, the buried text does not.
#[test]
fn html_unclosed_nest_stops_quickly() {
    let mut html = String::from("<!DOCTYPE html><html><body><p>kept</p>");
    for _ in 0..50_000 {
        html.push_str("<div>");
    }
    html.push_str("buried");
    let doc = within(Duration::from_secs(1), "html nest bomb", || {
        extract(html.as_bytes(), &named("nest.html")).unwrap()
    });
    let text = doc
        .elements
        .iter()
        .map(|element| element.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("kept"));
    assert!(!text.contains("buried"));
    assert!(warn_codes(&doc).contains(&"html_depth_limit"));
}

/// A long article: every paragraph is kept, and the result is not larger than the file.
#[test]
fn html_article_stays_within_a_phone_budget() {
    const PARAS: usize = 6_000;
    let mut html = String::with_capacity(PARAS * 90);
    html.push_str("<!DOCTYPE html><html><body>");
    for index in 0..PARAS {
        html.push_str("<p>");
        html.push_str(SENTENCE);
        html.push_str(&index.to_string());
        html.push_str("</p>");
    }
    html.push_str("<table>");
    for row in 0..40 {
        html.push_str("<tr>");
        for col in 0..6 {
            html.push_str("<td>");
            html.push_str(&format!("{row}-{col}"));
            html.push_str("</td>");
        }
        html.push_str("</tr>");
    }
    html.push_str("</table></body></html>");
    let input = html.len();
    let doc = within(Duration::from_secs(2), "html article", || {
        extract(html.as_bytes(), &named("article.html")).unwrap()
    });
    if std::env::var_os("CADMUSTERA_BUDGET").is_some() {
        eprintln!(
            "size html article input={input} retained={}",
            retained(&doc)
        );
    }
    let paragraphs = doc
        .elements
        .iter()
        .filter(|element| matches!(element.kind, ElementKind::Paragraph))
        .count();
    assert_eq!(paragraphs, PARAS);
    assert!(doc.elements[0].text.starts_with(SENTENCE));
    assert!(doc.elements[PARAS - 1].text.ends_with("5999"));
    assert_eq!(doc.tables[0].cells.len(), 40 * 6);
    assert!(retained(&doc) < input);
    assert_eq!(doc.metadata.format, DocumentFormat::Html);
}

/// A million repeated rows, a million spaces, and a ZIP entry that claims to be huge.
#[test]
fn odf_expansion_stays_capped() {
    let body = r#"<text:p>A<text:s text:c="1000000"/>B</text:p>
<table:table table:name="Bomb">
<table:table-row table:number-rows-repeated="1000000">
<table:table-cell table:number-columns-repeated="10000" office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell>
</table:table-row>
</table:table>"#;
    let file = package(
        "application/vnd.oasis.opendocument.text",
        &content("text", body),
    );
    let doc = within(Duration::from_secs(1), "odf repeat bomb", || {
        extract(&file, &named("bomb.odt")).unwrap()
    });
    let paragraph = doc
        .elements
        .iter()
        .find(|element| matches!(element.kind, ElementKind::Paragraph))
        .unwrap();
    let spaces = paragraph.text.chars().filter(|ch| *ch == ' ').count();
    assert!(spaces <= 10_000, "spaces={spaces}");
    assert!(paragraph.text.starts_with('A') && paragraph.text.ends_with('B'));
    let table = &doc.tables[0];
    assert!(table.cells.len() <= 32 * 32, "cells={}", table.cells.len());
    assert!(table.rows <= 32);
    assert!(table.cells.iter().all(|cell| cell.text == "1"));
    assert!(warn_codes(&doc).contains(&"odf_repeat_truncated"));
    assert!(retained(&doc) < 64 * 1024);

    let mime = b"application/vnd.oasis.opendocument.text";
    let payload = b"<office:document-content/>";
    let claimed = zip_stored(&[
        ZipEntry {
            name: "mimetype",
            data: mime,
            declared: u32::try_from(mime.len()).unwrap(),
        },
        ZipEntry {
            name: "content.xml",
            data: payload,
            declared: 8_000_000,
        },
    ]);
    let mut options = named("claimed.odt");
    options.limits.max_decompressed_bytes = 4_096;
    let err = within(Duration::from_secs(1), "odf declared entry", || {
        extract(&claimed, &options).unwrap_err()
    });
    match err {
        EngineError::ParseError { engine, message } => {
            assert_eq!(engine, "extend-odf");
            assert!(message.contains("limit"), "{message}");
        }
        other => panic!("expected a limit error, got {other:?}"),
    }
}

/// Objects are cut out of the XML around them, which costs time and memory for each one.
/// See `check_objects` in `odf.rs`.
#[test]
fn odf_embedded_objects_stay_bounded() {
    const FORMULA: &str = r#"<text:p><draw:frame><draw:object><math:math xmlns:math="http://www.w3.org/1998/Math/MathML"><math:mi>x</math:mi></math:math></draw:object></draw:frame></text:p>"#;
    let mime = "application/vnd.oasis.opendocument.text";
    let attributes =
        |count: usize| -> String { (0..count).map(|i| format!(" a{i}=\"x\"")).collect() };
    let nested = |attributes: &str, depth: usize, formulas: usize| {
        let open = format!("<text:section{attributes}>").repeat(depth);
        let body = open + &FORMULA.repeat(formulas) + &"</text:section>".repeat(depth);
        package(mime, &content("text", &body))
    };

    let ordinary = within(Duration::from_secs(2), "odf formulas", || {
        extract(&nested(&attributes(40), 1, 2_000), &named("formulas.odt")).unwrap()
    });
    let is_formula = |text: &str| text.contains("<math:mi>x</math:mi>");
    let formulas = ordinary.elements.iter().filter(|e| is_formula(&e.text));
    assert_eq!(formulas.count(), 2_000);

    // Quadratic before quick-xml 0.41 (RUSTSEC-2026-0194).
    let crowded = within(Duration::from_secs(1), "odf attributes", || {
        extract(&nested(&attributes(40_000), 1, 1), &named("crowded.odt")).unwrap()
    });
    assert!(crowded.elements.iter().any(|e| is_formula(&e.text)));

    let namespace = format!(" xmlns:z=\"{}\"", "u".repeat(500_000));
    for (label, file) in [
        ("odf nested attributes", nested(&attributes(250), 40, 1_000)),
        ("odf long namespace", nested(&namespace, 1, 1_000)),
    ] {
        let error = within(Duration::from_secs(1), label, || {
            extract(&file, &named("objects.odt")).unwrap_err()
        });
        assert!(error.to_string().contains("embedded objects"), "{error}");
    }
}

/// Encryption, a missing part, and broken XML fail as errors. Nothing panics.
#[test]
fn odf_encrypted_missing_and_broken_packages_fail() {
    let mime = "application/vnd.oasis.opendocument.text";
    let content_xml = content("text", "<text:p>hidden</text:p>");
    let manifest = b"<manifest:manifest><manifest:encryption-data/></manifest:manifest>";
    let encrypted = zip_stored(&[
        ZipEntry {
            name: "mimetype",
            data: mime.as_bytes(),
            declared: u32::try_from(mime.len()).unwrap(),
        },
        ZipEntry {
            name: "content.xml",
            data: content_xml.as_bytes(),
            declared: u32::try_from(content_xml.len()).unwrap(),
        },
        ZipEntry {
            name: "META-INF/manifest.xml",
            data: manifest,
            declared: u32::try_from(manifest.len()).unwrap(),
        },
    ]);
    assert!(matches!(
        extract(&encrypted, &named("secret.odt")).unwrap_err(),
        EngineError::Encrypted
    ));

    let missing = zip_stored(&[ZipEntry {
        name: "mimetype",
        data: mime.as_bytes(),
        declared: u32::try_from(mime.len()).unwrap(),
    }]);
    assert!(matches!(
        extract(&missing, &named("missing.odt")).unwrap_err(),
        EngineError::ParseError { .. }
    ));

    let broken = package(mime, "<office:document-content>");
    assert!(matches!(
        extract(&broken, &named("broken.odt")).unwrap_err(),
        EngineError::ParseError { .. }
    ));
}

/// More worksheets than `max_pages` is refused before the cells are walked.
#[test]
fn odf_too_many_sheets_hits_the_page_cap() {
    let mut body = String::new();
    for index in 0..6 {
        body.push_str(&format!(
            r#"<table:table table:name="S{index}"><table:table-row><table:table-cell><text:p>{index}</text:p></table:table-cell></table:table-row></table:table>"#
        ));
    }
    let file = package(
        "application/vnd.oasis.opendocument.spreadsheet",
        &content("spreadsheet", &body),
    );
    let mut options = named("sheets.ods");
    options.limits.max_pages = 5;
    let err = extract(&file, &options).unwrap_err();
    assert!(matches!(
        err,
        EngineError::ResourceLimitExceeded {
            limit: "max_pages",
            actual: 6,
            max: 5,
        }
    ));
}

/// Flat XML is a spreadsheet. The shown text wins over `office:value`.
#[test]
fn odf_flat_sheet_keeps_the_shown_value() {
    let flat = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document {NS} office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
<office:body><office:spreadsheet>
<table:table table:name="Flat"><table:table-row>
<table:table-cell office:value-type="float" office:value="9"><text:p></text:p></table:table-cell>
<table:table-cell office:value-type="float" office:value="8"><text:p>shown</text:p></table:table-cell>
</table:table-row></table:table>
</office:spreadsheet></office:body></office:document>"#
    );
    let doc = extract(flat.as_bytes(), &named("flat.fods")).unwrap();
    assert_eq!(doc.metadata.format, DocumentFormat::Ods);
    assert_eq!(doc.containers.len(), 1);
    let texts: Vec<_> = doc.tables[0]
        .cells
        .iter()
        .map(|cell| cell.text.as_str())
        .collect();
    assert_eq!(texts, ["9", "shown"]);
}

/// A text of a couple thousand paragraphs, a grid, and a deck of slides.
#[test]
fn odf_text_spreadsheet_and_slides_stay_within_a_phone_budget() {
    const PARAS: usize = 2_000;
    let mut text = String::with_capacity(PARAS * 80);
    for index in 0..PARAS {
        text.push_str("<text:p>");
        text.push_str(SENTENCE);
        text.push_str(&index.to_string());
        text.push_str("</text:p>");
    }
    let odt = package(
        "application/vnd.oasis.opendocument.text",
        &content("text", &text),
    );
    let odt_doc = within(Duration::from_secs(2), "odt paragraphs", || {
        extract(&odt, &named("long.odt")).unwrap()
    });
    if std::env::var_os("CADMUSTERA_BUDGET").is_some() {
        eprintln!(
            "size odt input={} retained={}",
            odt.len(),
            retained(&odt_doc)
        );
    }
    assert_eq!(odt_doc.metadata.format, DocumentFormat::Odt);
    assert_eq!(odt_doc.elements.len(), PARAS);
    assert!(odt_doc.elements[0].text.starts_with(SENTENCE));
    assert!(odt_doc.elements[PARAS - 1].text.ends_with("1999"));
    assert!(retained(&odt_doc) < odt.len() * 2);

    const ROWS: usize = 500;
    const COLS: usize = 10;
    let mut sheet = String::from(r#"<table:table table:name="Grid">"#);
    for row in 0..ROWS {
        sheet.push_str("<table:table-row>");
        for col in 0..COLS {
            let value = row * COLS + col;
            sheet.push_str(&format!(
                r#"<table:table-cell office:value-type="float" office:value="{value}"><text:p>{value}</text:p></table:table-cell>"#
            ));
        }
        sheet.push_str("</table:table-row>");
    }
    sheet.push_str("</table:table>");
    let ods = package(
        "application/vnd.oasis.opendocument.spreadsheet",
        &content("spreadsheet", &sheet),
    );
    let ods_doc = within(Duration::from_secs(2), "ods grid", || {
        extract(&ods, &named("grid.ods")).unwrap()
    });
    if std::env::var_os("CADMUSTERA_BUDGET").is_some() {
        eprintln!(
            "size ods input={} retained={}",
            ods.len(),
            retained(&ods_doc)
        );
    }
    assert_eq!(ods_doc.metadata.format, DocumentFormat::Ods);
    assert_eq!(ods_doc.tables.len(), 1);
    assert_eq!(ods_doc.tables[0].cells.len(), ROWS * COLS);
    assert_eq!(ods_doc.tables[0].cells[0].text, "0");
    assert_eq!(
        ods_doc.tables[0].cells.last().unwrap().text,
        (ROWS * COLS - 1).to_string()
    );
    assert!(retained(&ods_doc) < ods.len());

    const SLIDES: usize = 200;
    let mut deck = String::with_capacity(SLIDES * 220);
    for index in 0..SLIDES {
        deck.push_str(&format!(
            r#"<draw:page draw:name="S{index}"><draw:frame presentation:class="title"><draw:text-box><text:p>Slide {index}</text:p></draw:text-box></draw:frame></draw:page>"#
        ));
    }
    let odp = package(
        "application/vnd.oasis.opendocument.presentation",
        &content("presentation", &deck),
    );
    let odp_doc = within(Duration::from_secs(2), "odp slides", || {
        extract(&odp, &named("deck.odp")).unwrap()
    });
    if std::env::var_os("CADMUSTERA_BUDGET").is_some() {
        eprintln!(
            "size odp input={} retained={}",
            odp.len(),
            retained(&odp_doc)
        );
    }
    assert_eq!(odp_doc.metadata.format, DocumentFormat::Odp);
    assert_eq!(odp_doc.containers.len(), SLIDES);
    let headings = odp_doc
        .elements
        .iter()
        .filter(|element| matches!(element.kind, ElementKind::Heading { level: 1 }))
        .count();
    assert_eq!(headings, SLIDES);
    assert_eq!(odp_doc.elements[0].text, "Slide 0");
    assert_eq!(odp_doc.elements[SLIDES - 1].text, "Slide 199");
}

/// More threads do not change HTML or OpenDocument output. The default is one.
#[test]
fn markup_is_the_same_on_one_thread_or_several() {
    let html = b"<!DOCTYPE html><html><body><h1>Title</h1><p>Body</p></body></html>";
    let odt = package(
        "application/vnd.oasis.opendocument.text",
        &content(
            "text",
            "<text:h text:outline-level=\"1\">Title</text:h><text:p>Body</text:p>",
        ),
    );
    for bytes in [html.as_slice(), odt.as_slice()] {
        let mut one = named("file");
        one.threads = 1;
        let mut many = named("file");
        many.threads = 4;
        let left = extract(bytes, &one).unwrap();
        let right = extract(bytes, &many).unwrap();
        let texts = |doc: &NormalizedDocument| {
            doc.elements
                .iter()
                .map(|element| (format!("{:?}", element.kind), element.text.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&left), texts(&right));
        assert_eq!(warn_codes(&left), warn_codes(&right));
    }
}
