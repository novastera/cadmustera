//! Canonical, format- and editor-independent document representation.
//!
//! Preserves structure, reading order, positions, and the links between images,
//! tables and the text around them. Results that applications add later (OCR,
//! vision models) are kept apart from what was read from the file, see
//! [`DerivedAnnotation`].
//!
//! In JSON, empty and default fields are left out.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

pub const SCHEMA_VERSION: &str = "0.1.0";

macro_rules! id_newtype {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_newtype!(DocumentId, "Identifies a source document by its content.");
id_newtype!(
    ContainerId,
    "Identifies a page, slide, worksheet, or section within its document."
);
id_newtype!(
    ElementId,
    "Identifies a content element within its document."
);
id_newtype!(TableId, "Identifies a table within its document.");
id_newtype!(
    AssetId,
    "Identifies an image or other asset by its content."
);

/// Document format. `Other` carries the lowercase file extension of anything
/// without a built-in parser; a custom [`crate::ParserAdapter`] can claim it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentFormat {
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    Doc,
    Xls,
    Ppt,
    /// HTML, including XHTML served as HTML.
    Html,
    /// OpenDocument text (`.odt`, `.fodt`).
    Odt,
    /// OpenDocument spreadsheet (`.ods`, `.fods`).
    Ods,
    /// OpenDocument presentation or drawing (`.odp`, `.odg`).
    Odp,
    Other(String),
}

impl DocumentFormat {
    /// Format for a filename extension (case-insensitive, leading dot allowed).
    pub fn from_extension(ext: &str) -> Self {
        let ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        match ext.as_str() {
            "pdf" => Self::Pdf,
            "docx" => Self::Docx,
            "xlsx" => Self::Xlsx,
            "pptx" => Self::Pptx,
            "doc" => Self::Doc,
            "xls" => Self::Xls,
            "ppt" => Self::Ppt,
            "html" | "htm" | "xhtml" => Self::Html,
            "odt" | "ott" | "fodt" => Self::Odt,
            "ods" | "ots" | "fods" => Self::Ods,
            "odp" | "otp" | "fodp" | "odg" | "otg" | "fodg" => Self::Odp,
            _ => Self::Other(ext),
        }
    }

    /// Recognizes PDF, Office, HTML, and OpenDocument files from their content.
    pub fn from_magic_bytes(bytes: &[u8]) -> Option<Self> {
        // Readers accept junk before the header, within the first KiB.
        if bytes[..bytes.len().min(1024)]
            .windows(5)
            .any(|w| w == b"%PDF-")
        {
            return Some(Self::Pdf);
        }
        // Legacy OLE2 Compound Document Binary Format (DOC/XLS/PPT). The Office
        // parser re-detects the concrete type, so `Doc` only routes to it.
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            return Some(Self::Doc);
        }
        // OOXML is a ZIP. The folder of its main part identifies the document type;
        // the name of that part varies (`word/document2.xml` in Word Online).
        if bytes.starts_with(b"PK\x03\x04") {
            if let Some(format) = odf_stored_mimetype(bytes) {
                return Some(format);
            }
            let zip = ZipDirectory::read(bytes)?;
            if let Some(format) = zip.names.iter().find_map(|n| {
                match n.split(|b| matches!(b, b'/' | b'\\')).next()? {
                    b"word" => Some(Self::Docx),
                    b"xl" => Some(Self::Xlsx),
                    b"ppt" => Some(Self::Pptx),
                    _ => None,
                }
            }) {
                return Some(format);
            }
            // An OpenDocument package whose mimetype entry is compressed still
            // carries content.xml. The parser reads the real family from the file.
            if zip.names.iter().any(|name| *name == b"content.xml") {
                return Some(Self::Odt);
            }
            return None;
        }
        markup_format(bytes)
    }
}

/// OpenDocument files store their media type in the first ZIP entry, uncompressed.
fn odf_stored_mimetype(bytes: &[u8]) -> Option<DocumentFormat> {
    let name_len = u16::from_le_bytes(bytes.get(26..28)?.try_into().ok()?) as usize;
    let extra = u16::from_le_bytes(bytes.get(28..30)?.try_into().ok()?) as usize;
    let method = u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?);
    let size = u32::from_le_bytes(bytes.get(18..22)?.try_into().ok()?) as usize;
    if method != 0 || name_len > 256 || size > 256 {
        return None;
    }
    let name_at = 30;
    if bytes.get(name_at..name_at + name_len)? != b"mimetype" {
        return None;
    }
    let start = name_at + name_len + extra;
    let mime = std::str::from_utf8(bytes.get(start..start + size)?).ok()?;
    odf_media_type(mime)
}

fn odf_media_type(mime: &str) -> Option<DocumentFormat> {
    let name = mime
        .trim()
        .strip_prefix("application/vnd.oasis.opendocument.")?;
    let name = name.strip_suffix("-flat-xml").unwrap_or(name);
    let name = name
        .split(|c: char| c == ';' || c.is_whitespace())
        .next()
        .unwrap_or(name);
    Some(match name {
        "spreadsheet" | "spreadsheet-template" => DocumentFormat::Ods,
        "presentation" | "presentation-template" | "graphics" | "graphics-template" => {
            DocumentFormat::Odp
        }
        _ => DocumentFormat::Odt,
    })
}

/// HTML, or a single-file OpenDocument (flat XML), from the start of the file.
fn markup_format(bytes: &[u8]) -> Option<DocumentFormat> {
    let head = &bytes[..bytes.len().min(4096)];
    let head = head
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(head)
        .trim_ascii_start();
    let lower = head.to_ascii_lowercase();
    if let Some(at) = find_slice(&lower, b"office:mimetype=\"")
        && let Some(mime) = head.get(at + b"office:mimetype=\"".len()..)
        && let Some(end) = mime.iter().position(|b| *b == b'"')
        && let Ok(mime) = std::str::from_utf8(&mime[..end])
        && let Some(format) = odf_media_type(mime)
    {
        return Some(format);
    }
    let looks_html = lower.starts_with(b"<!doctype html")
        || lower.starts_with(b"<html")
        || (lower.starts_with(b"<?xml") && find_slice(&lower, b"<html").is_some());
    looks_html.then_some(DocumentFormat::Html)
}

fn find_slice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The list of files at the end of a ZIP archive.
pub(crate) struct ZipDirectory<'a> {
    pub names: Vec<&'a [u8]>,
    /// Sum of the uncompressed sizes the archive declares.
    pub uncompressed: u64,
}

impl<'a> ZipDirectory<'a> {
    /// `None` when `bytes` has no readable central directory.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let u16_at = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        // End record: 22 bytes plus a comment of up to 64 KiB.
        let tail = bytes.len().saturating_sub(22 + 0xFFFF);
        let end = tail + bytes[tail..].windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let mut at = u32_at(end + 16)? as usize;
        let mut dir = Self {
            names: Vec::new(),
            uncompressed: 0,
        };
        while bytes.get(at..at.checked_add(4)?) == Some(b"PK\x01\x02") {
            dir.uncompressed += u64::from(u32_at(at + 24)?);
            let name = usize::from(u16_at(at + 28)?);
            dir.names.push(bytes.get(at + 46..at + 46 + name)?);
            at += 46 + name + usize::from(u16_at(at + 30)?) + usize::from(u16_at(at + 32)?);
        }
        Some(dir)
    }
}

/// Reading direction of a text, when it isn't plain left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextDirection {
    Rtl,
    /// Both right-to-left and left-to-right letters.
    Mixed,
}

/// Direction of `text` from its letters: `None` for left to right.
pub fn detect_text_direction(text: &str) -> Option<TextDirection> {
    let mut has_rtl = false;
    let mut has_ltr = false;
    for ch in text.chars() {
        if matches!(ch as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE) {
            has_rtl = true;
        } else if ch.is_alphabetic() {
            has_ltr = true;
        }
        if has_rtl && has_ltr {
            return Some(TextDirection::Mixed);
        }
    }
    has_rtl.then_some(TextDirection::Rtl)
}

/// Position on a page, in PDF points with the origin at the bottom left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoundingBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Document-level metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMetadata {
    pub document_id: DocumentId,
    pub format: DocumentFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// Application that wrote the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    /// ISO 8601 for Office files; PDF dates are kept as written (`D:2024…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
    /// Number of pages, slides, worksheets or sections.
    pub container_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_filename: Option<String>,
    pub source_size_bytes: u64,
    pub sha256: String,
    /// Parser that read the file.
    pub parser: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

impl DocumentMetadata {
    /// Identity of `input`, with every descriptive field empty.
    pub fn new(
        input: &[u8],
        format: DocumentFormat,
        parser: impl Into<String>,
        container_count: u32,
    ) -> Self {
        let sha256 = crate::assets::sha256_hex(input);
        Self {
            document_id: DocumentId::new(format!("doc_{}", &sha256[..16])),
            format,
            title: None,
            author: None,
            subject: None,
            keywords: Vec::new(),
            creator: None,
            created_at: None,
            modified_at: None,
            container_count,
            source_filename: None,
            source_size_bytes: input.len() as u64,
            sha256,
            parser: parser.into(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerKind {
    Page,
    Slide,
    Worksheet,
    Section,
}

/// A page, slide, worksheet, or document section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Container {
    pub id: ContainerId,
    pub kind: ContainerKind,
    /// 1-based page/slide/sheet number.
    pub number: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Page size in points (PDF).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
}

/// Kind of content element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ElementKind {
    Heading {
        level: u8,
    },
    Paragraph,
    ListItem {
        /// Nesting depth, from 0.
        depth: u8,
        /// The bullet or number as written, when known. Not part of the text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        marker: Option<String>,
    },
    TableReference {
        table_id: TableId,
    },
    ImageReference {
        asset_id: AssetId,
    },
    /// Footnote or endnote; its references appear as `[^label]` in the text.
    Note {
        label: String,
    },
    SpeakerNotes,
    CodeBlock,
    /// Running page header, or page number at the top.
    Header,
    /// Running page footer, or page number at the bottom.
    Footer,
}

/// A content element, in reading order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContentElement {
    pub id: ElementId,
    pub container_id: ContainerId,
    /// Number of the page, slide, worksheet or section it is on.
    pub page_number: u32,
    pub kind: ElementKind,
    /// Alternative text for images, caption for tables.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<TextDirection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<BoundingBox>,
    /// The heading this element is under, in the same container.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<ElementId>,
}

/// Cell of a table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub row: u32,
    pub col: u32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub row_span: u32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub col_span: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_header: bool,
}

fn one() -> u32 {
    1
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

/// A table. Merged cells appear once, at their top-left position; empty cells are
/// left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedTable {
    pub id: TableId,
    pub container_id: ContainerId,
    pub page_number: u32,
    pub rows: u32,
    pub cols: u32,
    pub cells: Vec<TableCell>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<BoundingBox>,
}

/// Where an asset first appears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetSource {
    pub document_id: DocumentId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_id: Option<ElementId>,
}

/// Describes an embedded image or other binary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetMetadata {
    pub id: AssetId,
    pub mime_type: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// `file://` URI when the bytes were written to disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_uri: Option<String>,
    pub source: AssetSource,
    /// Text just before and after the first placement: context for a vision model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_elements: Vec<ElementId>,
}

/// Who produced a [`DerivedAnnotation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentOrigin {
    OcrGenerated,
    VlmDerived,
}

/// Text an application derived from an image or element with OCR or a vision
/// model. Never produced by the engine, and never mixed with extracted content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DerivedAnnotation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_element_id: Option<ElementId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_asset_id: Option<AssetId>,
    pub origin: ContentOrigin,
    /// Name and version of the OCR engine or model.
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    pub content: String,
}

/// Something that could not be read; extraction went on without it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractionWarning {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
}

/// A whole document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalizedDocument {
    pub schema_version: String,
    pub metadata: DocumentMetadata,
    pub containers: Vec<Container>,
    /// In reading order.
    pub elements: Vec<ContentElement>,
    pub tables: Vec<ExtractedTable>,
    pub assets: Vec<AssetMetadata>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<DerivedAnnotation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<ExtractionWarning>,
}

impl NormalizedDocument {
    pub fn new(metadata: DocumentMetadata) -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_owned(),
            metadata,
            containers: Vec::new(),
            elements: Vec::new(),
            tables: Vec::new(),
            assets: Vec::new(),
            annotations: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Fills `related_elements` of every asset with the text elements just before
    /// and after its first placement, in the same container.
    pub fn link_assets_to_elements(&mut self) {
        let mut first: HashMap<&AssetId, usize> = HashMap::new();
        for (i, e) in self.elements.iter().enumerate() {
            if let ElementKind::ImageReference { asset_id } = &e.kind {
                first.entry(asset_id).or_insert(i);
            }
        }
        for asset in &mut self.assets {
            let Some(&i) = first.get(&asset.id) else {
                continue;
            };
            let here = &self.elements[i].container_id;
            let is_text = |e: &&ContentElement| {
                !e.text.trim().is_empty()
                    && !matches!(
                        e.kind,
                        ElementKind::ImageReference { .. }
                            | ElementKind::TableReference { .. }
                            | ElementKind::Header
                            | ElementKind::Footer
                    )
            };
            let same = |e: &&ContentElement| &e.container_id == here;
            let before = self.elements[..i]
                .iter()
                .rev()
                .take_while(same)
                .find(is_text);
            let after = self.elements[i + 1..].iter().take_while(same).find(is_text);
            asset.related_elements = before
                .into_iter()
                .chain(after)
                .map(|e| e.id.clone())
                .collect();
        }
    }

    /// The document as Markdown. Images link to `asset://<id>`.
    pub fn to_markdown(&self) -> String {
        self.to_markdown_with(|asset| format!("asset://{}", asset.id))
    }

    /// The document as Markdown, with image links made by `link`. A header or
    /// footer that repeats on every page is written the first time only.
    pub fn to_markdown_with(&self, link: impl Fn(&AssetMetadata) -> String) -> String {
        let tables: HashMap<_, _> = self.tables.iter().map(|t| (&t.id, t)).collect();
        let assets: HashMap<_, _> = self.assets.iter().map(|a| (&a.id, a)).collect();
        let sheets: HashMap<_, _> = self
            .containers
            .iter()
            .filter(|c| c.kind == ContainerKind::Worksheet)
            .filter_map(|c| Some((&c.id, c.title.as_deref()?)))
            .collect();

        let mut out = String::new();
        let title = self.metadata.title.as_deref().unwrap_or("").trim();
        let is_title = |e: &ContentElement| {
            matches!(e.kind, ElementKind::Heading { .. })
                && e.text.trim().eq_ignore_ascii_case(title)
        };
        if !title.is_empty() && !self.elements.iter().any(is_title) {
            out += &format!("# {title}\n\n");
        }

        let mut container = None;
        let mut in_list = false;
        let mut running: HashSet<String> = HashSet::new();
        for el in &self.elements {
            if container != Some(&el.container_id) {
                container = Some(&el.container_id);
                if let Some(name) = sheets.get(&el.container_id) {
                    out += &format!("## {name}\n\n");
                }
            }
            let is_list = matches!(el.kind, ElementKind::ListItem { .. });
            if in_list && !is_list {
                out.push('\n');
            }
            in_list = is_list;

            let text = el.text.trim();
            match &el.kind {
                ElementKind::Heading { level } => {
                    let hashes = "#".repeat((*level).clamp(1, 6).into());
                    out += &format!("{hashes} {}\n\n", text.replace('\n', " "));
                }
                ElementKind::ListItem { depth, marker } => {
                    let number = marker
                        .as_deref()
                        .filter(|m| m.contains(char::is_alphanumeric));
                    let indent = "  ".repeat((*depth).into());
                    out += &format!("{indent}{} {text}\n", number.unwrap_or("-"));
                }
                ElementKind::TableReference { table_id } => {
                    if let Some(table) = tables.get(table_id) {
                        if !text.is_empty() {
                            out += &format!("{text}\n\n");
                        }
                        write_table(&mut out, table);
                    }
                }
                ElementKind::ImageReference { asset_id } => {
                    if let Some(asset) = assets.get(asset_id) {
                        let alt = text.replace(['[', ']', '\n'], " ");
                        out += &format!("![{}]({})\n\n", alt.trim(), link(asset));
                    }
                }
                ElementKind::CodeBlock => out += &format!("```\n{}\n```\n\n", el.text),
                ElementKind::Note { label } => out += &format!("[^{label}]: {text}\n\n"),
                ElementKind::Header | ElementKind::Footer => {
                    // Page numbers alone say nothing here; the rest differ by them.
                    let key: String = text.chars().filter(|c| !c.is_numeric()).collect();
                    if key.contains(char::is_alphabetic) && running.insert(key) {
                        out += &format!("{text}\n\n");
                    }
                }
                ElementKind::Paragraph | ElementKind::SpeakerNotes => {
                    if !text.is_empty() {
                        out += &format!("{text}\n\n");
                    }
                }
            }
        }
        out.truncate(out.trim_end().len());
        out.push('\n');
        out
    }
}

fn write_table(out: &mut String, table: &ExtractedTable) {
    let mut cells: Vec<&TableCell> = table.cells.iter().collect();
    cells.sort_by_key(|c| (c.row, c.col));
    let mut cells = cells.into_iter().peekable();
    for row in 0..table.rows {
        out.push('|');
        for col in 0..table.cols {
            out.push(' ');
            while let Some(c) = cells.next_if(|c| (c.row, c.col) <= (row, col)) {
                if (c.row, c.col) == (row, col) {
                    let text = c.text.split_whitespace().collect::<Vec<_>>().join(" ");
                    *out += &text.replace('|', "\\|");
                }
            }
            out.push_str(" |");
        }
        out.push('\n');
        if row == 0 {
            *out += &format!("|{}\n", " --- |".repeat(table.cols as usize));
        }
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: &str, kind: ElementKind, text: &str) -> ContentElement {
        ContentElement {
            id: ElementId::new(id),
            container_id: ContainerId::new("page_1"),
            page_number: 1,
            kind,
            text: text.into(),
            direction: detect_text_direction(text),
            bbox: None,
            parent_id: None,
        }
    }

    fn document() -> NormalizedDocument {
        let list = |marker: &str| ElementKind::ListItem {
            depth: 0,
            marker: Some(marker.into()),
        };
        let mut doc =
            NormalizedDocument::new(DocumentMetadata::new(b"x", DocumentFormat::Pdf, "test", 1));
        doc.elements = vec![
            element("1", ElementKind::Header, "Report, page 1"),
            element("2", ElementKind::Heading { level: 2 }, "Title"),
            element("3", list("•"), "one"),
            element("4", list("2."), "two"),
            element(
                "5",
                ElementKind::TableReference {
                    table_id: TableId::new("t"),
                },
                "",
            ),
            element("6", ElementKind::Header, "Report, page 2"),
            element("7", ElementKind::Footer, "17"),
            element("8", ElementKind::Paragraph, "End"),
        ];
        let cell = |row, col, col_span, text: &str| TableCell {
            row,
            col,
            row_span: 1,
            col_span,
            text: text.into(),
            is_header: false,
        };
        doc.tables = vec![ExtractedTable {
            id: TableId::new("t"),
            container_id: ContainerId::new("page_1"),
            page_number: 1,
            rows: 2,
            cols: 2,
            cells: vec![
                cell(0, 0, 2, "wide"),
                cell(1, 0, 1, "a|b"),
                cell(1, 1, 1, "c\nd"),
            ],
            bbox: None,
        }];
        doc
    }

    #[test]
    fn markdown_is_clean() {
        assert_eq!(
            document().to_markdown(),
            "Report, page 1\n\n## Title\n\n- one\n2. two\n\n\
             | wide |  |\n| --- | --- |\n| a\\|b | c d |\n\nEnd\n"
        );
    }

    #[test]
    fn json_round_trips_and_omits_defaults() {
        let doc = document();
        let json = serde_json::to_string(&doc).unwrap();
        assert!(
            !json.contains("null") && !json.contains("row_span"),
            "{json}"
        );
        assert_eq!(
            serde_json::from_str::<NormalizedDocument>(&json).unwrap(),
            doc
        );
    }

    #[test]
    fn formats_come_from_content_or_extension() {
        assert_eq!(
            DocumentFormat::from_magic_bytes(b"junk\n%PDF-1.7"),
            Some(DocumentFormat::Pdf)
        );
        assert_eq!(
            DocumentFormat::from_magic_bytes(b"PK\x03\x04 not really a zip"),
            None
        );
        assert_eq!(
            DocumentFormat::from_extension(".DOCX"),
            DocumentFormat::Docx
        );
        assert_eq!(
            DocumentFormat::from_extension("epub"),
            DocumentFormat::Other("epub".into())
        );
        assert_eq!(DocumentFormat::from_extension("HTML"), DocumentFormat::Html);
        assert_eq!(DocumentFormat::from_extension("fodt"), DocumentFormat::Odt);
        assert_eq!(
            DocumentFormat::from_magic_bytes(b"\xef\xbb\xbf<!DOCTYPE html><p>"),
            Some(DocumentFormat::Html)
        );
        assert_eq!(
            DocumentFormat::from_magic_bytes(
                br#"<?xml version="1.0"?><office:document office:mimetype="application/vnd.oasis.opendocument.spreadsheet-flat-xml">"#
            ),
            Some(DocumentFormat::Ods)
        );
        let mut odt = vec![0u8; 30];
        odt[..4].copy_from_slice(b"PK\x03\x04");
        let mime = b"application/vnd.oasis.opendocument.text";
        odt[18..22].copy_from_slice(&(mime.len() as u32).to_le_bytes());
        odt[26..28].copy_from_slice(&8u16.to_le_bytes());
        odt.extend_from_slice(b"mimetype");
        odt.extend_from_slice(mime);
        assert_eq!(
            DocumentFormat::from_magic_bytes(&odt),
            Some(DocumentFormat::Odt)
        );
    }
}
