//! OpenDocument parser (ODT, ODS, ODP, and flat XML) backed by `extend-odf`.
//!
//! `extend-odf` already returns paragraphs, lists, tables, slides, and drawings.
//! This module maps those values onto the AST. No `extend-odf` type leaves here.

use crate::assets::{build_embedded_asset, infer_image_dimensions};
use crate::ast::{
    AssetId, AssetSource, Container, ContainerId, ContainerKind, ContentElement, DocumentFormat,
    DocumentId, DocumentMetadata, ElementId, ElementKind, ExtractedTable, ExtractionWarning,
    TableCell, TableId, detect_text_direction,
};
use crate::engine::{EngineError, ExtractionOptions, ParserAdapter, ParserCapabilities};
use crate::events::{DocumentEvent, EventSink};
use extend_odf::draw::{Shape, ShapeKind};
use extend_odf::style::{ListLabel, Scope, StyleSheet};
use extend_odf::text::{Block, Inline, List, Paragraph, Table as OdfTable};
use extend_odf::{Body, OdfDocument, OdfError, OdfFamily, OdfKind};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

const ENGINE: &str = "extend-odf";

/// Most work that embedded objects may make for `extend-odf`, see [`check_objects`]. An
/// ordinary formula in a flat file costs about 5 KB of it.
const MAX_OBJECT_WORK: u64 = 64 << 20;

/// Built-in OpenDocument parser.
#[derive(Debug, Default, Clone)]
pub struct OdfAdapter;

impl ParserAdapter for OdfAdapter {
    fn capabilities(&self) -> ParserCapabilities {
        ParserCapabilities {
            name: ENGINE.to_owned(),
            supported_formats: vec![
                DocumentFormat::Odt,
                DocumentFormat::Ods,
                DocumentFormat::Odp,
            ],
        }
    }

    fn parse(
        &self,
        input: Cow<'_, [u8]>,
        _format: DocumentFormat,
        options: &ExtractionOptions,
        sink: &mut dyn EventSink,
    ) -> Result<(), EngineError> {
        let limits = extend_odf::Limits {
            max_input_bytes: usize_cap(options.limits.max_input_bytes),
            max_entry_bytes: usize_cap(options.limits.max_decompressed_bytes),
            max_total_uncompressed_bytes: usize_cap(options.limits.max_decompressed_bytes),
            ..extend_odf::Limits::default()
        };
        check_package(&input, &limits)?;
        let parsed = OdfDocument::parse(&input, &limits).map_err(map_err)?;
        let extend_odf::OdfDocument {
            kind: odf_kind,
            metadata,
            styles,
            body,
            binaries,
            objects,
            footers,
            warnings,
            ..
        } = parsed;
        let (format, kind) = document_kind(odf_kind, &body);
        let total = container_count(&body);
        options.limits.check_pages(total)?;
        let identity = DocumentMetadata::new(&input, format.clone(), ENGINE, total as u32);
        let meta = DocumentMetadata {
            title: nonempty(metadata.title),
            author: nonempty(metadata.creator).or_else(|| nonempty(metadata.initial_creator)),
            subject: nonempty(metadata.subject).or_else(|| nonempty(metadata.description)),
            keywords: metadata.keywords,
            creator: nonempty(metadata.generator),
            created_at: nonempty(metadata.created),
            modified_at: nonempty(metadata.modified),
            source_filename: options.filename.clone(),
            ..identity.clone()
        };
        sink.event(DocumentEvent::Started(meta))?;
        let header = styles
            .master_pages
            .first()
            .and_then(|page| page.header.clone().or_else(|| page.header_first.clone()));
        let footer = styles
            .master_pages
            .first()
            .and_then(|page| page.footer.clone().or_else(|| page.footer_first.clone()));

        let mut run = Run {
            sink,
            options,
            styles: &styles,
            binaries: &binaries,
            objects: &objects,
            footers: &footers,
            doc_id: identity.document_id,
            container_id: ContainerId::new(""),
            number: 0,
            total: total as u32,
            order: 0,
            tables: 0,
            notes: 0,
            emitted: HashSet::new(),
            assets: BTreeMap::new(),
            last_heading: None,
            embed_depth: 0,
            kind,
            limits,
        };

        match body {
            Body::Text(blocks) => {
                run.open(None)?;
                if let Some(header) = &header {
                    run.blocks(header, Mode::Header)?;
                }
                run.blocks(&blocks, Mode::Flow)?;
                if let Some(footer) = &footer {
                    run.blocks(footer, Mode::Footer)?;
                }
                run.close()?;
            }
            Body::Pages(pages) => {
                // extend-odf 0.4.0 collects presentation:notes children as shapes, but a
                // notes page is a draw:page, so those frames never arrive. Read the
                // notes text from content.xml until the library does.
                let fallback_notes = slide_notes(&input, &limits);
                for (index, page) in pages.iter().enumerate() {
                    run.open(page.name.clone())?;
                    for shape in &page.shapes {
                        run.shape(shape)?;
                    }
                    if page.notes.is_empty() {
                        if let Some(text) = fallback_notes.get(index) {
                            run.flow(ElementKind::SpeakerNotes, text.clone())?;
                        }
                    } else {
                        for shape in &page.notes {
                            run.shape(shape)?;
                        }
                    }
                    let footer = page
                        .footer_name
                        .as_deref()
                        .and_then(|name| run.footers.get(name).cloned());
                    if let Some(text) = footer {
                        run.flow(ElementKind::Footer, text)?;
                    }
                    run.close()?;
                }
            }
            Body::Spreadsheet(tables) => {
                for table in &tables {
                    run.open(table.name.clone())?;
                    run.table(table, false)?;
                    run.close()?;
                }
            }
            Body::Chart(chart) => {
                run.open(None)?;
                run.chart(&chart)?;
                run.close()?;
            }
            Body::Other => {
                run.open(None)?;
                run.warn(
                    "odf_unsupported_body",
                    "this OpenDocument body has no text model",
                )?;
                run.close()?;
            }
        }
        for message in &warnings {
            let code = if message.contains("missing") {
                "odf_missing_part"
            } else {
                "odf_notice"
            };
            run.warn(code, message)?;
        }
        run.sink.event(DocumentEvent::Completed)
    }
}

fn usize_cap(n: u64) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

fn map_err(error: OdfError) -> EngineError {
    match error {
        OdfError::Encrypted => EngineError::Encrypted,
        other => EngineError::ParseError {
            engine: ENGINE.into(),
            message: other.to_string(),
        },
    }
}

fn document_kind(kind: OdfKind, body: &Body) -> (DocumentFormat, ContainerKind) {
    match kind.family {
        OdfFamily::Spreadsheet => (DocumentFormat::Ods, ContainerKind::Worksheet),
        OdfFamily::Presentation | OdfFamily::Graphics => {
            (DocumentFormat::Odp, ContainerKind::Slide)
        }
        _ => match body {
            Body::Spreadsheet(_) => (DocumentFormat::Ods, ContainerKind::Worksheet),
            Body::Pages(_) => (DocumentFormat::Odp, ContainerKind::Slide),
            _ => (DocumentFormat::Odt, ContainerKind::Section),
        },
    }
}

fn container_count(body: &Body) -> usize {
    match body {
        Body::Pages(pages) => pages.len().max(1),
        Body::Spreadsheet(tables) => tables.len().max(1),
        _ => 1,
    }
}

fn nonempty(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Flow,
    Header,
    Footer,
    Title,
    Subtitle,
    Notes,
}

struct Run<'a> {
    sink: &'a mut dyn EventSink,
    options: &'a ExtractionOptions,
    styles: &'a StyleSheet,
    binaries: &'a BTreeMap<String, Vec<u8>>,
    objects: &'a BTreeMap<String, extend_odf::EmbeddedObject>,
    footers: &'a BTreeMap<String, String>,
    doc_id: DocumentId,
    container_id: ContainerId,
    number: u32,
    total: u32,
    order: u32,
    tables: u32,
    notes: u32,
    emitted: HashSet<AssetId>,
    assets: BTreeMap<String, AssetId>,
    last_heading: Option<ElementId>,
    embed_depth: u8,
    kind: ContainerKind,
    limits: extend_odf::Limits,
}

impl Run<'_> {
    fn open(&mut self, title: Option<String>) -> Result<(), EngineError> {
        self.number += 1;
        self.order = 0;
        self.last_heading = None;
        self.container_id = ContainerId::new(format!("section_{}", self.number));
        self.sink.event(DocumentEvent::ContainerStarted(Container {
            id: self.container_id.clone(),
            kind: self.kind,
            number: self.number,
            title: nonempty(title),
            width: None,
            height: None,
        }))
    }

    fn close(&mut self) -> Result<(), EngineError> {
        self.sink.event(DocumentEvent::ContainerCompleted {
            container_id: self.container_id.clone(),
            number: self.number,
            total: self.total,
        })
    }

    fn blocks(&mut self, blocks: &[Block], mode: Mode) -> Result<(), EngineError> {
        if mode == Mode::Notes {
            return self.flow(
                ElementKind::SpeakerNotes,
                extend_odf::text::plain_text(blocks),
            );
        }
        for block in blocks {
            match block {
                Block::Paragraph(p) => self.paragraph(p, mode)?,
                Block::List(list) => self.list(list, 0, None)?,
                Block::Table(table) => self.table(table, true)?,
                Block::Section(section) => self.blocks(&section.blocks, mode)?,
                Block::Shape(shape) => self.shape(shape)?,
            }
        }
        Ok(())
    }

    fn paragraph(&mut self, paragraph: &Paragraph, mode: Mode) -> Result<(), EngineError> {
        let mut text = String::new();
        let mut extra = Vec::new();
        inlines(&paragraph.inlines, &mut text, &mut extra, &mut self.notes);
        let text = text.trim().to_owned();
        let kind = if is_preformatted(&paragraph.style) && mode == Mode::Flow {
            ElementKind::CodeBlock
        } else if let Some(level) = heading_level(paragraph) {
            let level = match mode {
                Mode::Title => 1,
                Mode::Subtitle => 2,
                _ => level,
            };
            ElementKind::Heading { level }
        } else {
            match mode {
                Mode::Header => ElementKind::Header,
                Mode::Footer => ElementKind::Footer,
                Mode::Title => ElementKind::Heading { level: 1 },
                Mode::Subtitle => ElementKind::Heading { level: 2 },
                Mode::Notes => ElementKind::SpeakerNotes,
                Mode::Flow => ElementKind::Paragraph,
            }
        };
        self.flow(kind, text)?;
        for item in extra {
            match item {
                Extra::Note { label, blocks } => {
                    self.flow(
                        ElementKind::Note { label },
                        extend_odf::text::plain_text(&blocks),
                    )?;
                }
                Extra::Shape(shape) => self.shape(&shape)?,
            }
        }
        Ok(())
    }

    fn list(&mut self, list: &List, depth: u8, inherited: Option<&str>) -> Result<(), EngineError> {
        let style_name = list.style.as_deref().or(inherited);
        let mut number = list_start(self.styles, style_name, depth.saturating_add(1));
        let style_owned = style_name.map(str::to_owned);
        for item in &list.items {
            if let Some(start) = item.start_value {
                number = start;
            }
            let marker = if item.header {
                None
            } else {
                list_marker(
                    self.styles,
                    style_owned.as_deref(),
                    depth.saturating_add(1),
                    number,
                )
            };
            let mut text = String::new();
            let mut extras = Vec::new();
            let mut rest = Vec::new();
            for (i, block) in item.blocks.iter().enumerate() {
                if i == 0
                    && let Block::Paragraph(p) = block
                {
                    inlines(&p.inlines, &mut text, &mut extras, &mut self.notes);
                    continue;
                }
                rest.push(block);
            }
            self.flow(
                ElementKind::ListItem { depth, marker },
                text.trim().to_owned(),
            )?;
            for extra in extras {
                match extra {
                    Extra::Shape(shape) => self.shape(&shape)?,
                    Extra::Note { label, blocks } => {
                        self.flow(
                            ElementKind::Note { label },
                            extend_odf::text::plain_text(&blocks),
                        )?;
                    }
                }
            }
            for block in rest {
                match block {
                    Block::List(nested) => {
                        self.list(nested, depth.saturating_add(1), style_owned.as_deref())?
                    }
                    other => self.blocks(std::slice::from_ref(other), Mode::Flow)?,
                }
            }
            if !item.header {
                number = number.saturating_add(1);
            }
        }
        Ok(())
    }

    fn table(&mut self, table: &OdfTable, caption: bool) -> Result<(), EngineError> {
        let trimmed = table.trimmed();
        let mut cells = Vec::new();
        let mut row_index = 0u32;
        let mut truncated = false;
        for row in &trimmed.rows {
            let repeats = row.repeated.clamp(1, 32);
            if row.repeated > repeats {
                truncated = true;
            }
            for _ in 0..repeats {
                let mut col = 0u32;
                for cell in &row.cells {
                    let span = cell.column_span.max(1);
                    let times = cell.repeated.max(1);
                    let emit = times.min(32);
                    if times > emit {
                        truncated = true;
                    }
                    if cell.covered {
                        col = col.saturating_add(emit);
                        continue;
                    }
                    let text = cell_text(cell);
                    for i in 0..emit {
                        let at = col.saturating_add(span.saturating_mul(i));
                        if at > 256 {
                            truncated = true;
                            break;
                        }
                        if !text.is_empty() {
                            cells.push(TableCell {
                                row: row_index,
                                col: at,
                                row_span: cell.row_span.max(1),
                                col_span: span,
                                text: text.clone(),
                                is_header: row.header,
                            });
                        }
                    }
                    col = col.saturating_add(span.saturating_mul(emit));
                }
                row_index = row_index.saturating_add(1);
                if row_index > 5_000 {
                    truncated = true;
                    break;
                }
            }
            if row_index > 5_000 {
                break;
            }
        }
        if truncated {
            self.warn(
                "odf_repeat_truncated",
                "repeated rows or columns were cut at 32 copies",
            )?;
        }
        if !cells.is_empty() {
            self.tables += 1;
            let table_id = TableId::new(format!("table_{}", self.tables));
            let cols = cells
                .iter()
                .map(|c| c.col.saturating_add(c.col_span))
                .max()
                .unwrap_or(0);
            self.sink.event(DocumentEvent::Table(ExtractedTable {
                id: table_id.clone(),
                container_id: self.container_id.clone(),
                page_number: self.number,
                rows: row_index,
                cols,
                cells,
                bbox: None,
            }))?;
            let name = if caption {
                table.name.clone().unwrap_or_default()
            } else {
                String::new()
            };
            self.flow(ElementKind::TableReference { table_id }, name)?;
        }
        for shape in &table.shapes {
            self.shape(shape)?;
        }
        for row in &trimmed.rows {
            for cell in &row.cells {
                self.cell_extras(&cell.blocks)?;
            }
        }
        Ok(())
    }

    fn cell_extras(&mut self, blocks: &[Block]) -> Result<(), EngineError> {
        for block in blocks {
            match block {
                Block::Table(table) => self.table(table, true)?,
                Block::Shape(shape) => self.shape(shape)?,
                Block::Section(section) => self.cell_extras(&section.blocks)?,
                Block::List(list) => {
                    for item in &list.items {
                        self.cell_extras(&item.blocks)?;
                    }
                }
                Block::Paragraph(p) => {
                    for inline in &p.inlines {
                        if let Inline::Shape(shape) = inline {
                            self.shape(shape)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn shape(&mut self, shape: &Shape) -> Result<(), EngineError> {
        if shape.placeholder {
            return Ok(());
        }
        let mode = match shape.class.as_deref() {
            Some("title") => Mode::Title,
            Some("subtitle") => Mode::Subtitle,
            Some("notes") => Mode::Notes,
            _ => Mode::Flow,
        };
        self.blocks(&shape.text, mode)?;
        let alt = shape
            .title
            .as_deref()
            .or(shape.description.as_deref())
            .unwrap_or("");
        match &shape.kind {
            ShapeKind::Image { href, .. } => self.image(href, alt)?,
            ShapeKind::Table(table) => self.table(table, true)?,
            ShapeKind::Group(shapes) => {
                for child in shapes {
                    self.shape(child)?;
                }
            }
            ShapeKind::Object {
                href,
                math,
                replacement,
            } => {
                if let Some(math) = math {
                    self.flow(ElementKind::CodeBlock, math.trim().to_owned())?;
                }
                if let Some(href) = replacement {
                    self.image(href, alt)?;
                }
                if let Some(href) = href {
                    self.embedded(href)?;
                }
            }
            ShapeKind::Media { .. } => {
                self.warn(
                    "odf_media_skipped",
                    "skipped a media object that is not an image",
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    fn chart(&mut self, chart: &extend_odf::chart::Chart) -> Result<(), EngineError> {
        if let Some(title) = nonempty(chart.title.clone()) {
            self.flow(ElementKind::Heading { level: 2 }, title)?;
        }
        if chart.categories.is_empty() && chart.series.is_empty() {
            return Ok(());
        }
        self.tables += 1;
        let table_id = TableId::new(format!("table_{}", self.tables));
        let mut cells = Vec::new();
        cells.push(TableCell {
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
            text: String::new(),
            is_header: true,
        });
        for (i, series) in chart.series.iter().enumerate() {
            cells.push(TableCell {
                row: 0,
                col: i as u32 + 1,
                row_span: 1,
                col_span: 1,
                text: series.name.clone().unwrap_or_default(),
                is_header: true,
            });
        }
        let rows = chart.categories.len().max(
            chart
                .series
                .iter()
                .map(|s| s.raw_values.len())
                .max()
                .unwrap_or(0),
        );
        for r in 0..rows {
            if let Some(category) = chart.categories.get(r) {
                cells.push(TableCell {
                    row: r as u32 + 1,
                    col: 0,
                    row_span: 1,
                    col_span: 1,
                    text: category.clone(),
                    is_header: false,
                });
            }
            for (c, series) in chart.series.iter().enumerate() {
                let text = series
                    .raw_values
                    .get(r)
                    .and_then(|v| v.clone())
                    .or_else(|| series.values.get(r).and_then(|v| v.map(|n| n.to_string())))
                    .unwrap_or_default();
                if !text.is_empty() {
                    cells.push(TableCell {
                        row: r as u32 + 1,
                        col: c as u32 + 1,
                        row_span: 1,
                        col_span: 1,
                        text,
                        is_header: false,
                    });
                }
            }
        }
        cells.retain(|c| !c.text.is_empty());
        if cells.is_empty() {
            return Ok(());
        }
        self.sink.event(DocumentEvent::Table(ExtractedTable {
            id: table_id.clone(),
            container_id: self.container_id.clone(),
            page_number: self.number,
            rows: rows as u32 + 1,
            cols: chart.series.len() as u32 + 1,
            cells,
            bbox: None,
        }))?;
        self.flow(ElementKind::TableReference { table_id }, String::new())
    }

    fn embedded(&mut self, href: &str) -> Result<(), EngineError> {
        if self.embed_depth > 0 {
            return Ok(());
        }
        let Some(object) = self.objects.get(href) else {
            return Ok(());
        };
        let parts = [&object.content, &object.styles];
        if let Err(error) = parts
            .into_iter()
            .flatten()
            .try_for_each(|x| check_objects(x))
        {
            return self.warn("odf_object_skipped", &error.to_string());
        }
        self.embed_depth += 1;
        match object.document(&self.limits) {
            Ok(doc) => match doc.body {
                Body::Chart(chart) => self.chart(&chart)?,
                Body::Text(blocks) => self.blocks(&blocks, Mode::Flow)?,
                Body::Spreadsheet(tables) => {
                    for table in &tables {
                        self.table(table, true)?;
                    }
                }
                _ => {}
            },
            Err(error) => self.warn("odf_object_skipped", &error.to_string())?,
        }
        self.embed_depth -= 1;
        Ok(())
    }

    fn image(&mut self, href: &str, alt: &str) -> Result<(), EngineError> {
        if !self.options.extract_assets {
            return Ok(());
        }
        if href.contains("://") {
            return self.warn(
                "odf_external_image",
                "skipped an image that is not in the package",
            );
        }
        if let Some(id) = self.assets.get(href) {
            return self.flow(
                ElementKind::ImageReference {
                    asset_id: id.clone(),
                },
                alt.trim().to_owned(),
            );
        }
        let Some(bytes) = self.binaries.get(href) else {
            return self.warn("odf_missing_image", &format!("missing image {href}"));
        };
        let mime = image_mime(href, bytes);
        let size = infer_image_dimensions(bytes, &mime);
        if let Some((w, h)) = size
            && !self.options.limits.allows_image(w, h)
        {
            return self.warn(
                "image_dimension_limit",
                &format!("skipped oversized image {href} ({w}x{h})"),
            );
        }
        let element_id = self.next_id();
        let mut payload = build_embedded_asset(
            mime,
            bytes.clone(),
            AssetSource {
                document_id: self.doc_id.clone(),
                page: Some(self.number),
                element_id: Some(element_id.clone()),
            },
        );
        if let Some((w, h)) = size {
            payload.metadata.width = Some(w);
            payload.metadata.height = Some(h);
        }
        let id = payload.metadata.id.clone();
        self.assets.insert(href.to_owned(), id.clone());
        if self.emitted.insert(id.clone()) {
            self.sink.event(DocumentEvent::Asset(payload))?;
        }
        self.emit(
            element_id,
            ElementKind::ImageReference { asset_id: id },
            alt.trim().to_owned(),
        )
    }

    fn flow(&mut self, kind: ElementKind, text: String) -> Result<(), EngineError> {
        if text.trim().is_empty()
            && !matches!(
                kind,
                ElementKind::TableReference { .. } | ElementKind::ImageReference { .. }
            )
        {
            return Ok(());
        }
        self.emit(self.next_id(), kind, text)
    }

    fn emit(&mut self, id: ElementId, kind: ElementKind, text: String) -> Result<(), EngineError> {
        self.order += 1;
        let parent_id = match &kind {
            ElementKind::Heading { .. } => {
                self.last_heading = Some(id.clone());
                None
            }
            ElementKind::Header | ElementKind::Footer => None,
            _ => self.last_heading.clone(),
        };
        self.sink.event(DocumentEvent::Element(ContentElement {
            id,
            container_id: self.container_id.clone(),
            page_number: self.number,
            kind,
            direction: detect_text_direction(&text),
            text,
            bbox: None,
            parent_id,
        }))
    }

    fn next_id(&self) -> ElementId {
        ElementId::new(format!("el_{}_{}", self.number, self.order))
    }

    fn warn(&mut self, code: &str, message: &str) -> Result<(), EngineError> {
        self.sink.event(DocumentEvent::Warning(ExtractionWarning {
            code: code.to_owned(),
            message: message.to_owned(),
            page: Some(self.number),
        }))
    }
}

enum Extra {
    Note { label: String, blocks: Vec<Block> },
    Shape(Box<Shape>),
}

fn inlines(items: &[Inline], out: &mut String, extra: &mut Vec<Extra>, notes: &mut u32) {
    for item in items {
        match item {
            Inline::Text(text) => out.push_str(text),
            // The reading is a pronunciation guide, not the text of the document.
            Inline::Ruby { base, .. } => inlines(base, out, extra, notes),
            Inline::Span { children, .. } | Inline::Link { children, .. } => {
                let start = out.len();
                inlines(children, out, extra, notes);
                if let Inline::Link { href, .. } = item
                    && out.len() == start
                    && !href.is_empty()
                {
                    out.push_str(href);
                }
            }
            Inline::Tab => out.push('\t'),
            Inline::LineBreak | Inline::SoftPageBreak => out.push('\n'),
            Inline::Field { text, .. } => out.push_str(text),
            Inline::Note(note) => {
                let label = if note.citation.trim().is_empty() {
                    *notes += 1;
                    format!("n{notes}")
                } else {
                    note.citation.trim().to_owned()
                };
                out.push_str(&format!("[^{label}]"));
                extra.push(Extra::Note {
                    label,
                    blocks: note.blocks.clone(),
                });
            }
            Inline::Annotation(note) => {
                *notes += 1;
                let label = format!("c{notes}");
                let body = extend_odf::text::plain_text(&note.blocks);
                let text = match note
                    .author
                    .as_deref()
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                {
                    Some(author) => format!("{author}: {body}"),
                    None => body,
                };
                out.push_str(&format!("[^{label}]"));
                extra.push(Extra::Note {
                    label,
                    blocks: vec![Block::Paragraph(Paragraph {
                        inlines: vec![Inline::Text(text)],
                        ..Paragraph::default()
                    })],
                });
            }
            Inline::Shape(shape) => extra.push(Extra::Shape(shape.clone())),
            Inline::AnnotationEnd(_) | Inline::Bookmark(_) => {}
        }
    }
}

fn heading_level(paragraph: &Paragraph) -> Option<u8> {
    if let Some(level) = paragraph.outline_level {
        return Some(level.clamp(1, 6));
    }
    let name = extend_odf::decode_style_name(paragraph.style.as_deref()?);
    name.strip_prefix("Heading ")
        .and_then(|n| n.parse().ok())
        .map(|n: u8| n.clamp(1, 6))
}

fn is_preformatted(style: &Option<String>) -> bool {
    let Some(style) = style.as_deref() else {
        return false;
    };
    let name = extend_odf::decode_style_name(style).to_ascii_lowercase();
    name.contains("preformatted") || name.contains("source text")
}

fn list_style<'a>(styles: &'a StyleSheet, name: &str) -> Option<&'a extend_odf::style::ListStyle> {
    styles
        .list_style(Scope::Content, name)
        .or_else(|| styles.list_style(Scope::Styles, name))
}

fn list_start(styles: &StyleSheet, name: Option<&str>, level: u8) -> u32 {
    let Some(name) = name else { return 1 };
    let Some(list) = list_style(styles, name) else {
        return 1;
    };
    match list.levels.get(&level).map(|l| &l.label) {
        Some(ListLabel::Number { start, .. }) => *start,
        _ => 1,
    }
}

fn list_marker(styles: &StyleSheet, name: Option<&str>, level: u8, number: u32) -> Option<String> {
    let list = list_style(styles, name?)?;
    let level = list.levels.get(&level)?;
    Some(match &level.label {
        ListLabel::Bullet(bullet) => bullet.clone(),
        ListLabel::Image(_) => "•".to_owned(),
        ListLabel::Number { format, .. } => {
            format!(
                "{}{}{}",
                level.prefix,
                format_number(format, number),
                level.suffix
            )
        }
    })
}

fn format_number(format: &str, number: u32) -> String {
    match format {
        "a" => alpha(number, false),
        "A" => alpha(number, true),
        "i" => roman(number, false),
        "I" => roman(number, true),
        "" => String::new(),
        _ => number.to_string(),
    }
}

fn alpha(mut number: u32, upper: bool) -> String {
    if number == 0 || number > 26 * 26 {
        return number.to_string();
    }
    let mut out = Vec::new();
    let base = if upper { b'A' } else { b'a' };
    while number > 0 {
        number -= 1;
        out.push((base + (number % 26) as u8) as char);
        number /= 26;
    }
    out.iter().rev().collect()
}

fn roman(number: u32, upper: bool) -> String {
    if number == 0 || number > 3999 {
        return number.to_string();
    }
    let digits = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut n = number;
    let mut out = String::new();
    for (value, roman) in digits {
        while n >= value {
            out.push_str(roman);
            n -= value;
        }
    }
    if upper { out.to_ascii_uppercase() } else { out }
}

fn cell_text(cell: &extend_odf::text::TableCell) -> String {
    let text = extend_odf::text::plain_text(&cell.blocks);
    let text = text.trim();
    if !text.is_empty() {
        return text.to_owned();
    }
    cell.value.clone().unwrap_or_default()
}

/// [`check_objects`] for the parts of a file that can hold objects. A file that cannot be
/// read passes: the parser says what is wrong with it.
fn check_package(bytes: &[u8], limits: &extend_odf::Limits) -> Result<(), EngineError> {
    let Ok(package) = extend_odf::OdfPackage::open(bytes, limits) else {
        return Ok(());
    };
    if let Some(flat) = package.flat_xml() {
        return check_objects(flat);
    }
    for part in ["content.xml", "styles.xml"] {
        if let Ok(Some(xml)) = package.xml(part) {
            check_objects(&xml)?;
        }
    }
    Ok(())
}

/// Refuses XML whose embedded objects take too much to cut out. For each formula or document
/// inside another one, `extend-odf` 0.4.0 reads the start tags of all elements around it again
/// and copies their namespaces, so 600 KB with a long namespace took 1.5 GB of memory. The
/// work is counted in bytes of those start tags.
fn check_objects(xml: &str) -> Result<(), EngineError> {
    // Work of the open elements, each with those around it.
    let mut open: Vec<u64> = Vec::new();
    let mut total = 0u64;
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
            .into_iter()
            .find(|(start, _)| rest.starts_with(start));
        if let Some((start, end)) = skipped {
            let Some(length) = rest[start.len()..].find(end) else {
                break;
            };
            rest = &rest[start.len() + length + end.len()..];
            continue;
        }
        let Some(length) = tag_length(rest) else {
            break;
        };
        let tag = &rest[1..length - 1];
        rest = &rest[length..];
        if tag.starts_with('/') {
            open.pop();
            continue;
        }
        let around = open.last().copied().unwrap_or(0);
        let work = around.saturating_add(length as u64);
        let name = tag
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        if matches!(name.rsplit(':').next(), Some("math" | "document")) {
            total = total.saturating_add(work);
            if total > MAX_OBJECT_WORK {
                return Err(map_err(OdfError::Limit("embedded objects".into())));
            }
        }
        if !tag.ends_with('/') {
            open.push(work);
        }
    }
    Ok(())
}

/// Bytes of the tag that `xml` starts with. `None` if it does not end.
fn tag_length(xml: &str) -> Option<usize> {
    let mut quote = None;
    for (at, byte) in xml.bytes().enumerate() {
        match (quote, byte) {
            (Some(open), _) if open == byte => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'>') => return Some(at + 1),
            _ => {}
        }
    }
    None
}

/// Notes text of each slide, in slide order. Empty when the slide has none.
fn slide_notes(bytes: &[u8], limits: &extend_odf::Limits) -> Vec<String> {
    let Ok(package) = extend_odf::OdfPackage::open(bytes, limits) else {
        return Vec::new();
    };
    let xml = if let Some(flat) = package.flat_xml() {
        flat.to_owned()
    } else {
        match package.xml("content.xml") {
            Ok(Some(xml)) => xml,
            _ => return Vec::new(),
        }
    };
    notes_from_content(&xml)
}

fn notes_from_content(xml: &str) -> Vec<String> {
    let bytes = xml.as_bytes();
    let mut notes = Vec::new();
    let mut page_notes = String::new();
    let mut in_slide = false;
    let mut notes_depth = 0u32;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            if notes_depth > 0 {
                let start = i;
                while i < bytes.len() && bytes[i] != b'<' {
                    i += 1;
                }
                if let Ok(text) = std::str::from_utf8(&bytes[start..i]) {
                    push_note_text(&mut page_notes, &decode_xml(text));
                }
            } else {
                // Body text is the common case. Jump to the next tag instead of
                // looking at every byte of a long slide.
                let Some(rel) = bytes[i + 1..].iter().position(|b| *b == b'<') else {
                    break;
                };
                i += rel + 1;
            }
            continue;
        }
        if bytes.get(i..).is_some_and(|rest| rest.starts_with(b"<!--")) {
            i += 4;
            while i + 3 <= bytes.len() && &bytes[i..i + 3] != b"-->" {
                i += 1;
            }
            i = i.saturating_add(3);
            continue;
        }
        let start = i + 1;
        let closing = bytes.get(start) == Some(&b'/');
        let name_at = start + usize::from(closing);
        let mut end = name_at;
        while end < bytes.len() && bytes[end] != b'>' {
            end += 1;
        }
        let tag = &bytes[name_at..end.min(bytes.len())];
        let local = tag
            .split(|b| *b == b' ' || *b == b'/' || *b == b'\t' || *b == b'\n' || *b == b'\r')
            .next()
            .unwrap_or(tag);
        let local = local.rsplit(|b| *b == b':').next().unwrap_or(local);
        let self_closing = tag.last() == Some(&b'/');
        if local == b"page" && notes_depth == 0 {
            if closing {
                if in_slide {
                    notes.push(page_notes.trim().to_owned());
                    page_notes.clear();
                    in_slide = false;
                }
            } else if !self_closing {
                if in_slide {
                    notes.push(page_notes.trim().to_owned());
                    page_notes.clear();
                }
                in_slide = true;
            }
        } else if local == b"notes" && in_slide {
            if closing {
                notes_depth = notes_depth.saturating_sub(1);
            } else if !self_closing {
                notes_depth = notes_depth.saturating_add(1);
            }
        } else if local == b"p"
            && notes_depth > 0
            && !closing
            && !page_notes.is_empty()
            && !page_notes.ends_with('\n')
        {
            page_notes.push('\n');
        }
        i = end.saturating_add(1);
        if notes.len() > 5_000 || page_notes.len() > 1_000_000 {
            break;
        }
    }
    if in_slide {
        notes.push(page_notes.trim().to_owned());
    }
    notes
}

fn push_note_text(out: &mut String, text: &str) {
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
}

fn decode_xml(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|end| *end <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        match entity {
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "amp" => out.push('&'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                if let Ok(value) = u32::from_str_radix(&entity[2..], 16)
                    && let Some(ch) = char::from_u32(value)
                {
                    out.push(ch);
                }
            }
            _ if entity.starts_with('#') => {
                if let Ok(value) = entity[1..].parse::<u32>()
                    && let Some(ch) = char::from_u32(value)
                {
                    out.push(ch);
                }
            }
            _ => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn image_mime(href: &str, bytes: &[u8]) -> String {
    if bytes.starts_with(b"\x89PNG") {
        return "image/png".into();
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return "image/jpeg".into();
    }
    if bytes.starts_with(b"GIF8") {
        return "image/gif".into();
    }
    let lower = href.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match lower.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "image/png",
    }
    .to_owned()
}
