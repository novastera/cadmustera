//! Microsoft Office parser (DOCX, XLSX, PPTX, DOC, XLS, PPT) backed by `undoc`.
//! No `undoc` types leave this module.

use crate::assets::{build_embedded_asset, infer_image_dimensions};
use crate::ast::{
    AssetId, AssetSource, Container, ContainerId, ContainerKind, ContentElement, DocumentFormat,
    DocumentId, DocumentMetadata, ElementId, ElementKind, ExtractedTable, ExtractionWarning,
    TableCell, TableId, ZipDirectory, detect_text_direction,
};
use crate::engine::{EngineError, ExtractionOptions, ParserAdapter, ParserCapabilities, check};
use crate::events::{DocumentEvent, EventSink};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use undoc::model::RevisionType;

const ENGINE: &str = "undoc";

/// Built-in Office parser.
#[derive(Debug, Default, Clone)]
pub struct UndocAdapter;

impl ParserAdapter for UndocAdapter {
    fn capabilities(&self) -> ParserCapabilities {
        ParserCapabilities {
            name: ENGINE.to_owned(),
            supported_formats: vec![
                DocumentFormat::Docx,
                DocumentFormat::Xlsx,
                DocumentFormat::Pptx,
                DocumentFormat::Doc,
                DocumentFormat::Xls,
                DocumentFormat::Ppt,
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
        // undoc refuses parts that expand more than 100 times, but not their sum.
        let unpacked = ZipDirectory::read(&input).map_or(0, |zip| zip.uncompressed);
        let max = options.limits.max_decompressed_bytes;
        check("max_decompressed_bytes", unpacked, max)?;

        let parsed = undoc::parse_bytes(&input).map_err(|e| match e {
            undoc::Error::Encrypted => EngineError::Encrypted,
            e => EngineError::ParseError {
                engine: ENGINE.into(),
                message: e.to_string(),
            },
        })?;
        let total = parsed.sections.len();
        options.limits.check_pages(total)?;

        // undoc re-detects the concrete type (e.g. OLE2 sniffed as Doc may be Xls).
        let (format, container_kind) = match parsed.format {
            undoc::FormatType::Docx => (DocumentFormat::Docx, ContainerKind::Section),
            undoc::FormatType::Doc => (DocumentFormat::Doc, ContainerKind::Section),
            undoc::FormatType::Xlsx => (DocumentFormat::Xlsx, ContainerKind::Worksheet),
            undoc::FormatType::Xls => (DocumentFormat::Xls, ContainerKind::Worksheet),
            undoc::FormatType::Pptx => (DocumentFormat::Pptx, ContainerKind::Slide),
            undoc::FormatType::Ppt => (DocumentFormat::Ppt, ContainerKind::Slide),
        };

        let m = parsed.metadata;
        let meta = DocumentMetadata {
            title: m.title.filter(|t| !t.trim().is_empty()),
            author: m.author.filter(|a| !a.trim().is_empty()),
            subject: m.subject.filter(|s| !s.trim().is_empty()),
            keywords: m.keywords,
            creator: m.application,
            created_at: m.created,
            modified_at: m.modified,
            source_filename: options.filename.clone(),
            ..DocumentMetadata::new(&input, format, ENGINE, total as u32)
        };
        let prompts = match parsed.format {
            undoc::FormatType::Pptx => template_prompts(input.into_owned()),
            _ => HashSet::new(),
        };
        let doc_id = meta.document_id.clone();
        sink.event(DocumentEvent::Started(meta))?;

        let mut run = Run {
            sink,
            options,
            resources: parsed.resources,
            doc_id,
            container_id: ContainerId::new(""),
            number: 0,
            order: 0,
            tables: 0,
            asset_ids: HashMap::new(),
            emitted: HashSet::new(),
            last_heading: None,
        };

        // Consumed one by one, so each section is freed once it is delivered.
        for (idx, section) in parsed.sections.into_iter().enumerate() {
            run.number = idx as u32 + 1;
            run.order = 0;
            run.container_id = ContainerId::new(format!("section_{}", run.number));
            run.last_heading = None;
            run.sink.event(DocumentEvent::ContainerStarted(Container {
                id: run.container_id.clone(),
                kind: container_kind,
                number: run.number,
                title: section.name,
                width: None,
                height: None,
            }))?;

            for p in section.header.iter().flatten() {
                run.text(ElementKind::Header, plain_text(p))?;
            }
            // Lines of a listing, which Word keeps as one paragraph each.
            let mut code: Vec<String> = Vec::new();
            for block in &section.content {
                match block {
                    undoc::Block::Paragraph(p) if p.code_block && p.images.is_empty() => {
                        code.push(plain_text(p));
                        continue;
                    }
                    _ => run.code(&mut code)?,
                }
                match block {
                    undoc::Block::Paragraph(p) if prompts.contains(&letters(&plain_text(p))) => {}
                    undoc::Block::Paragraph(p) => run.paragraph(p)?,
                    undoc::Block::Table(table) if options.extract_tables => run.table(table)?,
                    undoc::Block::Image {
                        resource_id,
                        alt_text,
                        ..
                    } => run.image(resource_id, alt_text.as_deref())?,
                    undoc::Block::Note { label, content } => {
                        let label = label.clone();
                        run.text(ElementKind::Note { label }, joined(content))?;
                    }
                    _ => {}
                }
            }
            run.code(&mut code)?;
            let notes = section.notes.as_deref().unwrap_or_default();
            run.text(ElementKind::SpeakerNotes, joined(notes))?;
            for p in section.footer.iter().flatten() {
                run.text(ElementKind::Footer, plain_text(p))?;
            }

            run.sink.event(DocumentEvent::ContainerCompleted {
                container_id: run.container_id.clone(),
                number: run.number,
                total: total as u32,
            })?;
        }

        // Images never placed in the body (backgrounds, shapes undoc skips): still
        // part of the document, emitted without a location.
        if options.extract_assets {
            let unplaced: Vec<String> = run.resources.keys().cloned().collect();
            for res_id in unplaced {
                run.asset(&res_id, None)?;
            }
        }
        run.sink.event(DocumentEvent::Completed)
    }
}

/// Text of a paragraph as the document reads now: without tracked deletions, and
/// without the rule undoc draws for a page break.
fn plain_text(p: &undoc::Paragraph) -> String {
    let mut text = String::new();
    for run in p
        .runs
        .iter()
        .filter(|r| r.revision != RevisionType::Deleted)
    {
        text.push_str(&run.text);
        if let Some(label) = &run.note {
            text.push_str(&format!("[^{label}]"));
        }
        if run.line_break || run.page_break {
            text.push('\n');
        }
    }
    text.truncate(text.trim_end().len());
    text
}

/// Prompts of slide templates, such as "Click to edit Master text styles", as `letters`.
/// `undoc` fills boxes with them that a slide leaves empty; PowerPoint does not show them.
/// Leaves out what a slide says itself, so that no text of the document is lost.
fn template_prompts(input: Vec<u8>) -> HashSet<String> {
    let Ok(zip) = undoc::OoxmlContainer::from_bytes(input) else {
        return HashSet::new();
    };
    let texts = |dir: &str| -> HashSet<String> {
        let parts = zip.list_files_with_prefix(dir).into_iter();
        parts
            .filter(|name| name.ends_with(".xml"))
            .filter_map(|name| zip.read_xml(&name).ok())
            .flat_map(|xml| drawing_paragraphs(&xml))
            .collect()
    };
    let mut prompts = texts("ppt/slideLayouts/");
    prompts.extend(texts("ppt/slideMasters/"));
    prompts.remove("");
    if !prompts.is_empty() {
        let own = texts("ppt/slides/");
        prompts.retain(|p| !own.contains(p));
    }
    prompts
}

/// `letters` of each paragraph in a slide's XML.
fn drawing_paragraphs(xml: &str) -> Vec<String> {
    let paragraph = |xml: &str| -> String {
        let runs = xml.split("<a:t").skip(1).filter_map(|rest| {
            // Not `<a:tbl>` and the like, nor the empty `<a:t/>`.
            let (tag, text) = rest.split_once('>')?;
            let is_text = tag.is_empty() || tag.starts_with(' ') && !tag.ends_with('/');
            is_text.then(|| text.split("</a:t>").next()).flatten()
        });
        runs.flat_map(|text| {
            // What follows an `&` up to its `;` is the name of a character.
            text.split('&').enumerate().map(|(i, part)| match i {
                0 => letters(part),
                _ => letters(part.split_once(';').map_or(part, |(_, rest)| rest)),
            })
        })
        .collect()
    };
    xml.split("</a:p>").map(paragraph).collect()
}

/// Letters and digits only, to compare texts that differ in spaces and escapes.
fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn joined(paragraphs: &[undoc::Paragraph]) -> String {
    let texts: Vec<String> = paragraphs.iter().map(plain_text).collect();
    texts.join("\n").trim().to_owned()
}

/// Depth of a paragraph in Word's built-in styles `List Bullet`, `List Number 2`…
/// Their numbering is defined by the style, which undoc does not look into, so the
/// number itself is not known.
fn list_style_depth(p: &undoc::Paragraph) -> Option<u8> {
    let name = p.style_name.as_deref()?;
    let rest = ["List Bullet", "List Number"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))?;
    Some(rest.trim().parse::<u8>().map_or(0, |n| n.saturating_sub(1)))
}

/// State for one parse: the current container and running counters.
struct Run<'a> {
    sink: &'a mut dyn EventSink,
    options: &'a ExtractionOptions,
    /// Images not emitted yet; taken out as they are.
    resources: BTreeMap<String, undoc::Resource>,
    doc_id: DocumentId,
    container_id: ContainerId,
    number: u32,
    order: u32,
    tables: u32,
    /// Resource id -> emitted asset (None: skipped, already warned).
    asset_ids: HashMap<String, Option<AssetId>>,
    emitted: HashSet<AssetId>,
    last_heading: Option<ElementId>,
}

impl Run<'_> {
    fn next_id(&self) -> ElementId {
        ElementId::new(format!("el_{}_{}", self.number, self.order))
    }

    /// Emits an element, linked under the last heading unless it is one itself or
    /// outside the text flow.
    fn element(&mut self, kind: ElementKind, text: String) -> Result<(), EngineError> {
        let id = self.next_id();
        self.order += 1;
        let parent_id = match kind {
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

    fn text(&mut self, kind: ElementKind, text: String) -> Result<(), EngineError> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.element(kind, text)
    }

    fn code(&mut self, lines: &mut Vec<String>) -> Result<(), EngineError> {
        let text = std::mem::take(lines).join("\n");
        self.text(ElementKind::CodeBlock, text.trim_end().to_owned())
    }

    fn paragraph(&mut self, p: &undoc::Paragraph) -> Result<(), EngineError> {
        let kind = if p.heading.is_heading() {
            ElementKind::Heading {
                level: p.heading.level(),
            }
        } else if let Some(li) = &p.list_info {
            let numbered = matches!(li.list_type, undoc::ListType::Numbered);
            ElementKind::ListItem {
                depth: li.level,
                marker: li
                    .marker_text
                    .clone()
                    .or_else(|| numbered.then(|| format!("{}.", li.number.unwrap_or(1)))),
            }
        } else if let Some(depth) = list_style_depth(p) {
            ElementKind::ListItem {
                depth,
                marker: None,
            }
        } else if p.code_block {
            ElementKind::CodeBlock
        } else {
            ElementKind::Paragraph
        };
        self.text(kind, plain_text(p))?;
        for img in &p.images {
            self.image(&img.resource_id, img.alt_text.as_deref())?;
        }
        Ok(())
    }

    fn image(&mut self, res_id: &str, alt_text: Option<&str>) -> Result<(), EngineError> {
        if !self.options.extract_assets {
            return Ok(());
        }
        let Some(asset_id) = self.asset(res_id, Some(self.next_id()))? else {
            return Ok(());
        };
        let kind = ElementKind::ImageReference { asset_id };
        self.element(kind, alt_text.unwrap_or_default().trim().to_owned())
    }

    /// Emits a resource as an asset the first time it is seen, located at
    /// `element` when given. Returns its id, or None if it was skipped.
    fn asset(
        &mut self,
        res_id: &str,
        element_id: Option<ElementId>,
    ) -> Result<Option<AssetId>, EngineError> {
        if let Some(known) = self.asset_ids.get(res_id) {
            return Ok(known.clone());
        }
        let Some(res) = self
            .resources
            .remove(res_id)
            .filter(|r| r.role == undoc::ResourceRole::Primary && !r.data.is_empty())
        else {
            self.asset_ids.insert(res_id.to_owned(), None);
            return Ok(None);
        };
        let mime = res
            .mime_type
            .unwrap_or_else(|| "application/octet-stream".to_owned());
        let page = element_id.as_ref().map(|_| self.number);
        let size = infer_image_dimensions(&res.data, &mime).or(res.width.zip(res.height));
        if let Some((w, h)) = size
            && !self.options.limits.allows_image(w, h)
        {
            self.asset_ids.insert(res_id.to_owned(), None);
            self.sink.event(DocumentEvent::Warning(ExtractionWarning {
                code: "image_dimension_limit".into(),
                message: format!("skipped oversized image {res_id} ({w}x{h})"),
                page,
            }))?;
            return Ok(None);
        }
        let source = AssetSource {
            document_id: self.doc_id.clone(),
            page,
            element_id,
        };
        let mut payload = build_embedded_asset(mime, res.data, source);
        (payload.metadata.width, payload.metadata.height) = size.unzip();
        let id = payload.metadata.id.clone();
        self.asset_ids.insert(res_id.to_owned(), Some(id.clone()));
        // Distinct resource ids can hold identical bytes: one asset per content.
        if self.emitted.insert(id.clone()) {
            self.sink.event(DocumentEvent::Asset(payload))?;
        }
        Ok(Some(id))
    }

    fn table(&mut self, table: &undoc::Table) -> Result<(), EngineError> {
        if table.rows.is_empty() {
            return Ok(());
        }
        self.tables += 1;
        let table_id = TableId::new(format!("table_{}", self.tables));
        let columns = table.cell_columns();
        let mut cells = Vec::new();
        let mut nested = Vec::new();
        let mut images = Vec::new();
        for (r, (row, cols)) in table.rows.iter().zip(&columns).enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                let text = joined(&cell.content);
                if !text.is_empty() {
                    cells.push(TableCell {
                        row: r as u32,
                        col: cols.get(c).copied().unwrap_or(c) as u32,
                        row_span: cell.row_span.max(1),
                        col_span: cell.col_span.max(1),
                        text,
                        is_header: row.is_header || cell.is_header,
                    });
                }
                nested.extend(&cell.nested_tables);
                images.extend(cell.content.iter().flat_map(|p| &p.images));
            }
        }
        if !cells.is_empty() {
            self.sink.event(DocumentEvent::Table(ExtractedTable {
                id: table_id.clone(),
                container_id: self.container_id.clone(),
                page_number: self.number,
                rows: table.rows.len() as u32,
                cols: table.column_count() as u32,
                cells,
                bbox: None,
            }))?;
            let caption = table.caption.clone().unwrap_or_default();
            self.element(ElementKind::TableReference { table_id }, caption)?;
        }
        for img in images {
            self.image(&img.resource_id, img.alt_text.as_deref())?;
        }
        for t in nested {
            self.table(t)?;
        }
        Ok(())
    }
}
