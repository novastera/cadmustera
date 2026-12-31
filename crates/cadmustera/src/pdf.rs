//! PDF parser backed by `unpdf`, which finds paragraphs, headings, lists, tables and
//! images. It does not say where they are on the page, so they are matched to the
//! positioned text it made them of ([`crate::layout`]); positions then also tell running
//! headers and footers, listings, and the place of images. No `unpdf` types leave
//! this module.

use crate::assets::{AssetPayload, build_embedded_asset};
use crate::ast::{
    AssetId, AssetSource, BoundingBox, Container, ContainerId, ContainerKind, ContentElement,
    DocumentFormat, DocumentId, DocumentMetadata, ElementId, ElementKind, ExtractedTable,
    ExtractionWarning, TableCell, TableId, TextDirection, detect_text_direction,
};
use crate::engine::{EngineError, ExtractionOptions, ParserAdapter, ParserCapabilities};
use crate::events::{DocumentEvent, EventSink};
use crate::layout::{self, Line, Rect, Span};
use crate::png;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use std::rc::Rc;
use unicode_normalization::UnicodeNormalization;
use unpdf::model::{Block, InlineContent, Page, Paragraph, Table};
use unpdf::parser::TextSpan;
use unpdf::parser::backend::{
    ContentOp, ImageColorSpace, ObjectId, PageBox, PageId, PdfBackend, PdfValue, RawBackend,
    RawXObject, ResourceScope,
};
use unpdf::render::PageSelection;
use unpdf::{PageStreamOptions, ParseEvent, PdfParser};

const ENGINE: &str = "unpdf";

/// Pages read ahead and kept behind, to recognize running headers and footers.
const NEIGHBOURS: usize = 2;

/// Pages read of those whose forms multiply. `unpdf` limits the work for each such page, but
/// it still takes about a second, and a file of 1 MB can have thousands of them.
const MAX_ENDLESS_PAGES: usize = 3;

/// Built-in PDF parser.
#[derive(Debug, Default, Clone)]
pub struct UnpdfAdapter;

fn parse_err(e: unpdf::Error) -> EngineError {
    match e {
        unpdf::Error::Encrypted | unpdf::Error::InvalidPassword => EngineError::Encrypted,
        e => EngineError::ParseError {
            engine: ENGINE.into(),
            message: e.to_string(),
        },
    }
}

impl ParserAdapter for UnpdfAdapter {
    fn capabilities(&self) -> ParserCapabilities {
        ParserCapabilities {
            name: ENGINE.to_owned(),
            supported_formats: vec![DocumentFormat::Pdf],
        }
    }

    fn parse(
        &self,
        input: Cow<'_, [u8]>,
        format: DocumentFormat,
        options: &ExtractionOptions,
        sink: &mut dyn EventSink,
    ) -> Result<(), EngineError> {
        let mut meta = DocumentMetadata::new(&input, format, ENGINE, 0);
        let pdf = PdfParser::from_bytes(&input).map_err(parse_err)?;
        // The parser does not share what it loaded. Loading only indexes the file.
        let backend = RawBackend::load_bytes(&input).map_err(parse_err)?;
        drop(input);
        let total = pdf.page_count();
        options.limits.check_pages(total as usize)?;
        if total == 0 {
            return Err(EngineError::ParseError {
                engine: ENGINE.into(),
                message: "no readable pages".into(),
            });
        }

        let info = backend.metadata();
        let tidy = |value: Option<String>| {
            let text = clean(&value?).trim().to_owned();
            (!text.is_empty()).then_some(text)
        };
        meta.title = tidy(info.title);
        meta.author = tidy(info.author);
        meta.subject = tidy(info.subject);
        meta.keywords = tidy(info.keywords)
            .iter()
            .flat_map(|k| k.split([',', ';']))
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty())
            .collect();
        meta.creator = tidy(info.creator).or_else(|| tidy(info.producer));
        meta.created_at = tidy(info.creation_date);
        meta.modified_at = tidy(info.mod_date);
        meta.container_count = total;
        meta.source_filename = options.filename.clone();
        let doc_id = meta.document_id.clone();
        sink.event(DocumentEvent::Started(meta))?;

        let pages = backend.pages();
        let mut run = Run {
            pdf: &pdf,
            backend: &backend,
            pages: &pages,
            options,
            sink,
            doc_id,
            total,
            page: 0,
            container_id: ContainerId::new(""),
            order: 0,
            tables: 0,
            assets: HashSet::new(),
            mono_chars: 0,
            chars: 0,
            window: VecDeque::new(),
            next: 0,
        };
        let mut result = Ok(());
        let mut endless = Vec::new();
        pdf.for_each_page(stream_options(options.thread_count()), |event| {
            result = match event {
                ParseEvent::PageParsed(page) => {
                    let id = pages.get(&page.number);
                    if page.undecodable_content_streams > 0
                        && id.is_some_and(|id| !Drawing::of(&backend, *id).is_complete())
                    {
                        endless.push(page.number);
                    }
                    run.push(page.number, Ok(page))
                }
                ParseEvent::PageFailed { page, error } => run.push(page, Err(error.to_string())),
                _ => return ControlFlow::Continue(()),
            };
            match result {
                Ok(()) if endless.len() < MAX_ENDLESS_PAGES => ControlFlow::Continue(()),
                _ => ControlFlow::Break(()),
            }
        })
        .map_err(parse_err)?;
        result?;
        if let Some(last) = endless.get(MAX_ENDLESS_PAGES - 1) {
            for (number, _) in pages.range(last + 1..) {
                run.push(*number, Err("forms repeat too often in this file".into()))?;
            }
        }
        while run.next < run.window.len() {
            run.emit_next()?;
        }
        run.sink.event(DocumentEvent::Completed)
    }
}

fn stream_options(threads: usize) -> PageStreamOptions {
    PageStreamOptions {
        parallel: threads > 1,
        // Counts pages being read, waiting, or handled by us, so no more cores are busy.
        // ponytail: images are still read one page at a time; give them to workers too if
        // that matters.
        window_size: threads,
        keep_text_spans: true,
        min_image_dimension: 0,
        ..PageStreamOptions::default()
    }
}

/// Replaces glyph variants (`ﬁ`, positional Arabic letters) by the letters they
/// stand for, so text can be searched and embedded, and drops control characters.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c as u32 {
            0xFB00..=0xFDFF | 0xFE70..=0xFEFE => out.extend(c.nfkc()),
            0xAD | 0x200B | 0xFEFF => {}
            0x0A => out.push('\n'),
            _ if c.is_control() => out.push(' '),
            _ => out.push(c),
        }
    }
    // unpdf 0.65 writes some right-to-left brackets mirrored (`)MSRC(`) and leaves
    // others logical (`w(0)`). Restore only the mirrored pairs.
    if matches!(
        detect_text_direction(&out),
        Some(TextDirection::Rtl | TextDirection::Mixed)
    ) {
        restore_mirrored_brackets(&out)
    } else {
        out
    }
}

fn restore_mirrored_brackets(text: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for (open, close) in [('(', ')'), ('[', ']'), ('{', '}'), ('«', '»'), ('‹', '›')] {
        restore_bracket_pair(&mut chars, open, close);
    }
    chars.into_iter().collect()
}

fn restore_bracket_pair(chars: &mut [char], open: char, close: char) {
    let mut logical = 0usize;
    let mut mirrored = Vec::new();
    for i in 0..chars.len() {
        if chars[i] == open {
            if let Some(j) = mirrored.pop() {
                chars[j] = open;
                chars[i] = close;
            } else {
                logical += 1;
            }
        } else if chars[i] == close {
            if logical > 0 {
                logical -= 1;
            } else {
                mirrored.push(i);
            }
        }
    }
}

/// What was read of one page.
struct PageText {
    number: u32,
    page: Result<Page, String>,
    /// The page as it is shown: cropped and turned.
    visible: PageBox,
    lines: Vec<Line>,
    /// Lines near the top and bottom edge: text without digits, and height.
    edges: Vec<(String, f32)>,
}

/// A page number in digits or roman numerals becomes `#`, so that running lines
/// compare equal from page to page.
fn running_key(line: &str) -> String {
    line.split_whitespace()
        .map(|w| {
            let roman = w.chars().all(|c| matches!(c, 'i' | 'v' | 'x' | 'l' | 'c'));
            if roman {
                "#".to_owned()
            } else {
                w.chars()
                    .map(|c| if c.is_numeric() { '#' } else { c })
                    .collect::<String>()
                    .replace("##", "#")
                    .replace("##", "#")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `12`, `F-12`, `xii`, `- 12 -`, `Page 12`: a number and hardly anything else.
fn is_page_number(line: &str) -> bool {
    line.split_whitespace().count() <= 3 && running_key(line).contains('#')
}

fn is_edge(r: &Rect, page: &PageBox) -> bool {
    let margin = 0.12 * page.height();
    r.y0 > page.ury - margin || r.y1 < page.lly + margin
}

/// Content of a page, ready to be emitted.
struct Item {
    kind: ItemKind,
    text: String,
    rect: Option<Rect>,
}

enum ItemKind {
    Text(ElementKind),
    Table(ExtractedTable),
    Image(AssetPayload),
}

struct Run<'a> {
    pdf: &'a PdfParser,
    backend: &'a RawBackend,
    pages: &'a BTreeMap<u32, PageId>,
    options: &'a ExtractionOptions,
    sink: &'a mut dyn EventSink,
    doc_id: DocumentId,
    total: u32,
    page: u32,
    container_id: ContainerId,
    order: u32,
    tables: u32,
    assets: HashSet<AssetId>,
    /// Characters seen, and those of them in monospaced fonts.
    chars: usize,
    mono_chars: usize,
    /// The page to emit next, at `next`, and its neighbours.
    window: VecDeque<PageText>,
    next: usize,
}

impl Run<'_> {
    fn push(&mut self, number: u32, page: Result<Page, String>) -> Result<(), EngineError> {
        let text = self.read_text(number, page);
        self.window.push_back(text);
        if self.next + NEIGHBOURS < self.window.len() {
            self.emit_next()?;
        }
        Ok(())
    }

    fn emit_next(&mut self) -> Result<(), EngineError> {
        self.page(self.next)?;
        self.next += 1;
        if self.next > NEIGHBOURS {
            self.window.pop_front();
            self.next -= 1;
        }
        Ok(())
    }

    fn read_text(&mut self, number: u32, page: Result<Page, String>) -> PageText {
        let mut out = PageText {
            number,
            page,
            visible: PageBox::LETTER,
            lines: Vec::new(),
            edges: Vec::new(),
        };
        let Some(id) = self.pages.get(&number) else {
            return out;
        };
        (out.visible, _) = shown(self.backend, *id);
        let Ok(page) = &mut out.page else {
            return out;
        };
        let spans = std::mem::take(&mut page.text_spans);
        let mono = self.monospaced_fonts(*id);
        let (upright, turned): (Vec<_>, Vec<_>) = spans
            .into_iter()
            .map(|s| {
                let is_even = |pitch: &f32| {
                    let chars = s.text.chars().count() as f32;
                    let pitch = pitch + s.letter_spacing / 1000.0;
                    s.width_measured && (s.width / (chars * s.font_size) - pitch).abs() < 0.02
                };
                let mono = s.is_monospace || mono.get(&s.font_name).is_some_and(is_even);
                (s.is_rotated(), span(s, mono))
            })
            .partition(|(is_rotated, _)| !is_rotated);
        out.lines = layout::lines(upright.into_iter().map(|(_, s)| s).collect());
        for (_, s) in turned {
            out.lines.append(&mut layout::lines(vec![s]));
        }
        for line in &out.lines {
            let chars = line.text.chars().count();
            self.chars += chars;
            self.mono_chars += if line.mono.is_some() { chars } else { 0 };
        }
        out.edges = out
            .lines
            .iter()
            .filter(|l| is_edge(&l.rect, &out.visible))
            .map(|l| (running_key(&l.text), l.rect.y0))
            .collect();
        out
    }

    /// Fonts of the page that seem to have equally wide characters, though they do not
    /// say so (neither Word's nor LaTeX's do), and that width in em. It may also be the
    /// width a font gives for characters it lacks, so it has to fit the text as well.
    fn monospaced_fonts(&self, page: PageId) -> HashMap<String, f32> {
        let scope = ResourceScope::page(page);
        let printable: Vec<u8> = (b'!'..=b'~').collect();
        let pitch = |name: &[u8]| {
            let advances = self.backend.glyph_advances(scope, name, &printable)?;
            let mut widths = advances.iter().map(|a| a.width).filter(|w| *w > 0.0);
            let first = widths.next()?;
            // Several characters are equally wide in ordinary fonts too, but not this many.
            // Fonts with codes of two bytes, such as Chinese ones, make fewer of these bytes.
            let is_simple = advances.len() == printable.len();
            let is_mono = widths.clone().count() > 10 && widths.all(|w| (w - first).abs() < 2.0);
            (is_simple && is_mono).then_some(first / 1000.0)
        };
        self.backend
            .page_fonts(scope)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|f| Some((f.base_font, pitch(&f.name)?)))
            .collect()
    }

    fn page(&mut self, at: usize) -> Result<(), EngineError> {
        let running = running_lines(&self.window, at);
        let this = &mut self.window[at];
        self.page = this.number;
        self.order = 0;
        self.container_id = ContainerId::new(format!("page_{}", self.page));
        let visible = this.visible;
        let lines = std::mem::take(&mut this.lines);
        let page = std::mem::replace(&mut this.page, Err(String::new()));
        self.sink.event(DocumentEvent::ContainerStarted(Container {
            id: self.container_id.clone(),
            kind: ContainerKind::Page,
            number: self.page,
            title: None,
            width: Some(visible.width()),
            height: Some(visible.height()),
        }))?;
        match page {
            Ok(page) => self.content(page, &lines, running, &visible)?,
            Err(e) => self.warn("pdf_page_error", e)?,
        }
        self.sink.event(DocumentEvent::ContainerCompleted {
            container_id: self.container_id.clone(),
            number: self.page,
            total: self.total,
        })
    }

    fn content(
        &mut self,
        mut page: Page,
        lines: &[Line],
        mut running: Vec<bool>,
        visible: &PageBox,
    ) -> Result<(), EngineError> {
        self.report_losses(&page)?;
        let blocks = std::mem::take(&mut page.elements);
        let texts: Vec<String> = blocks.iter().map(block_text).collect();
        let of_line = layout::assign(lines, &texts);
        let mut of_block: Vec<Vec<usize>> = vec![Vec::new(); blocks.len()];
        for (line, block) in of_line.iter().enumerate() {
            if let Some(block) = block {
                of_block[*block].push(line);
            }
        }
        // A page of nothing but typewriter text is not a listing.
        let has_listings = 2 * self.mono_chars < self.chars;

        let mut items: Vec<Item> = Vec::new();
        // Lines of the listing at the end of `items`.
        let mut listing: Vec<&Line> = Vec::new();
        for ((block, text), own) in blocks.into_iter().zip(texts).zip(&of_block) {
            if !own.is_empty() && own.iter().all(|l| running[*l]) {
                continue;
            }
            // Part of a paragraph after all.
            own.iter().for_each(|l| running[*l] = false);
            let own: Vec<&Line> = own.iter().map(|l| &lines[*l]).collect();
            let rect = layout::around(own.iter().map(|l| l.rect));

            let goes_on = listing.last().zip(own.first()).is_some_and(|(a, b)| {
                (-0.5..2.0).contains(&((a.rect.y0 - b.rect.y1) / b.rect.height()))
            });
            let is_code = match &block {
                Block::Code { .. } => true,
                Block::Paragraph(p) if p.is_heading() => false,
                Block::Table(_) if page.ruled_tables > 0 => false,
                _ => has_listings && (goes_on || is_program(&text)) && layout::code(&own).is_some(),
            };
            if is_code {
                if goes_on {
                    items.pop();
                } else {
                    listing.clear();
                }
                listing.extend(&own);
                items.push(Item {
                    kind: ItemKind::Text(ElementKind::CodeBlock),
                    text: layout::code(&listing).unwrap_or(text),
                    rect: layout::around(listing.iter().map(|l| l.rect)),
                });
                continue;
            }
            listing.clear();
            let (kind, text) = match block {
                Block::Paragraph(p) => (
                    ItemKind::Text(paragraph_kind(&p, &text)),
                    join_hyphenated(paragraph_text(&p), &own),
                ),
                Block::Table(t) if self.options.extract_tables => {
                    let caption = t.caption.as_deref().map(clean).unwrap_or_default();
                    (ItemKind::Table(self.table(&t, rect)), caption)
                }
                Block::Table(_) | Block::Raw { .. } => {
                    (ItemKind::Text(ElementKind::Paragraph), text)
                }
                _ => continue,
            };
            if !text.trim().is_empty() || matches!(kind, ItemKind::Table(_)) {
                items.push(Item { kind, text, rect });
            }
        }
        if items.is_empty() && (page.image_op_count > 0 || page.fill_op_count > 10) {
            self.warn("no_text", "the page has graphics but no text; it needs OCR")?;
        }
        for (rect, asset) in self.images(&page)? {
            let at = image_position(&items, rect);
            items.insert(
                at,
                Item {
                    kind: ItemKind::Image(asset),
                    text: String::new(),
                    rect,
                },
            );
        }

        // Lines at the edges that belong to nothing are page numbers. Where the text ends early,
        // the number stands right under it, far from the edge, and `unpdf` leaves it out.
        let last_row = lines.iter().map(|l| l.row).max();
        let (mut headers, mut footers) = (Vec::new(), Vec::new());
        for (i, line) in lines.iter().enumerate() {
            let at_edge = is_edge(&line.rect, visible);
            let is_last = Some(line.row) == last_row && is_page_number(&line.text);
            if running[i] || of_line[i].is_none() && (at_edge || is_last) {
                let is_top = at_edge && line.rect.y0 > (visible.lly + visible.ury) / 2.0;
                if is_top { &mut headers } else { &mut footers }.push(line);
            }
        }
        self.running(ElementKind::Header, &headers)?;
        let mut heading: Option<ElementId> = None;
        for item in items {
            self.item(item, &mut heading)?;
        }
        self.running(ElementKind::Footer, &footers)
    }

    /// Emits running lines; parts at the same height are one element.
    fn running(&mut self, kind: ElementKind, lines: &[&Line]) -> Result<(), EngineError> {
        for row in lines.chunk_by(|a, b| a.row == b.row) {
            let text: Vec<&str> = row.iter().map(|l| l.text.as_str()).collect();
            let rect = layout::around(row.iter().map(|l| l.rect));
            self.element(kind.clone(), text.join(" "), rect, None)?;
        }
        Ok(())
    }

    fn item(&mut self, item: Item, heading: &mut Option<ElementId>) -> Result<(), EngineError> {
        let Item { kind, text, rect } = item;
        match kind {
            ItemKind::Text(kind @ ElementKind::Heading { .. }) => {
                *heading = Some(self.element(kind, text, rect, None)?);
            }
            ItemKind::Text(kind) => {
                self.element(kind, text, rect, heading.clone())?;
            }
            ItemKind::Table(table) => {
                let table_id = table.id.clone();
                self.sink.event(DocumentEvent::Table(table))?;
                let kind = ElementKind::TableReference { table_id };
                self.element(kind, text, rect, heading.clone())?;
            }
            ItemKind::Image(mut asset) => {
                let asset_id = asset.metadata.id.clone();
                // The same image placed twice is one asset, emitted once.
                if self.assets.insert(asset_id.clone()) {
                    asset.metadata.source.element_id = Some(self.next_id());
                    self.sink.event(DocumentEvent::Asset(asset))?;
                }
                let kind = ElementKind::ImageReference { asset_id };
                self.element(kind, text, rect, heading.clone())?;
            }
        }
        Ok(())
    }

    fn warn(&mut self, code: &str, message: impl Into<String>) -> Result<(), EngineError> {
        self.sink.event(DocumentEvent::Warning(ExtractionWarning {
            code: code.into(),
            message: message.into(),
            page: Some(self.page),
        }))
    }

    /// Warns about content the parser had to leave out.
    fn report_losses(&mut self, page: &Page) -> Result<(), EngineError> {
        if page.undecodable_content_streams > 0 {
            self.warn("pdf_damaged_content", "part of the page is damaged")?;
        }
        if !page.unreadable_fonts.is_empty() {
            let mut fonts: Vec<&str> = page
                .unreadable_fonts
                .iter()
                .map(|f| f.name.as_str())
                .collect();
            fonts.dedup();
            let fonts = fonts.join(", ");
            self.warn(
                "pdf_unreadable_font",
                format!("text without a known meaning, in {fonts}"),
            )?;
        }
        if !page.damaged_fonts.is_empty() {
            let fonts = page.damaged_fonts.join(", ");
            let message = format!("text may be wrong or missing, in {fonts}");
            self.warn("pdf_damaged_font", message)?;
        }
        if page.hidden_layer_text_chars > 0 {
            let message = format!(
                "left out {} characters on layers that are switched off",
                page.hidden_layer_text_chars
            );
            self.warn("pdf_hidden_layer", message)?;
        }
        if page.ocr_text_suppressed {
            self.warn("pdf_unreadable_ocr", "dropped an OCR layer without words")?;
        }
        Ok(())
    }

    fn element(
        &mut self,
        kind: ElementKind,
        text: String,
        rect: Option<Rect>,
        parent_id: Option<ElementId>,
    ) -> Result<ElementId, EngineError> {
        let id = self.next_id();
        self.order += 1;
        self.sink.event(DocumentEvent::Element(ContentElement {
            id: id.clone(),
            container_id: self.container_id.clone(),
            page_number: self.page,
            kind,
            direction: detect_text_direction(&text),
            text,
            bbox: rect.map(bounding_box),
            parent_id,
        }))?;
        Ok(id)
    }

    fn next_id(&self) -> ElementId {
        ElementId::new(format!("el_{}_{}", self.page, self.order))
    }

    fn table(&mut self, table: &Table, rect: Option<Rect>) -> ExtractedTable {
        self.tables += 1;
        let cols = table.column_count() as u32;
        let mut cells = Vec::new();
        for (row, (r, columns)) in table.rows.iter().zip(table.cell_columns()).enumerate() {
            for (c, col) in r.cells.iter().zip(columns) {
                let text: Vec<String> = c.content.iter().map(paragraph_text).collect();
                let text = text.join("\n").trim().to_owned();
                if !text.is_empty() {
                    cells.push(TableCell {
                        row: row as u32,
                        col: col as u32,
                        row_span: u32::from(c.rowspan.max(1)),
                        col_span: u32::from(c.colspan.max(1)),
                        text,
                        is_header: row < usize::from(table.header_rows),
                    });
                }
            }
        }
        // `unpdf` counts columns from the left; these tables start at the right.
        let rtl = cells.iter().filter(|c| c.text.contains(layout::is_rtl));
        if 2 * rtl.count() > cells.len() {
            for c in &mut cells {
                c.col = cols.saturating_sub(c.col + c.col_span);
            }
            cells.sort_by_key(|c| (c.row, c.col));
        }
        ExtractedTable {
            id: TableId::new(format!("table_{}", self.tables)),
            container_id: self.container_id.clone(),
            page_number: self.page,
            rows: table.rows.len() as u32,
            cols,
            cells,
            bbox: rect.map(bounding_box),
        }
    }

    /// The images of a page, one entry for each place they are shown at.
    fn images(&mut self, page: &Page) -> Result<Vec<(Option<Rect>, AssetPayload)>, EngineError> {
        let mut out = Vec::new();
        let id = self.pages.get(&page.number);
        let Some(id) = id.filter(|_| self.options.extract_assets && page.image_op_count > 0) else {
            return Ok(out);
        };
        let mut seen: HashMap<String, Option<AssetPayload>> = HashMap::new();
        // What `unpdf` makes of the images, if one needs it.
        let mut converted: Option<HashMap<String, (String, Vec<u8>)>> = None;
        let drawing = Drawing::of(self.backend, *id);
        if !drawing.is_complete() {
            let message = "forms repeat too often; images may be missing";
            self.warn("pdf_images_incomplete", message)?;
        }
        for drawn in drawing.images {
            let known = drawn.name().and_then(|name| seen.get(name));
            let asset = match known {
                Some(asset) => asset.clone(),
                None => {
                    let asset = self.image(page.number, &drawn, &mut converted)?;
                    if let Some(name) = drawn.name() {
                        seen.insert(name.to_owned(), asset.clone());
                    }
                    asset
                }
            };
            out.extend(asset.map(|asset| (Some(drawn.rect), asset)));
        }
        Ok(out)
    }

    fn image(
        &mut self,
        page: u32,
        drawn: &DrawnImage,
        converted: &mut Option<HashMap<String, (String, Vec<u8>)>>,
    ) -> Result<Option<AssetPayload>, EngineError> {
        let image = match &drawn.source {
            ImageSource::Named { key, .. } => self.backend.image_xobject(drawn.scope, key),
            ImageSource::Inline(body) => self.backend.inline_image(drawn.scope, body),
        };
        let Some(image) = image else {
            // Neither an image nor a form.
            return Ok(None);
        };
        let (w, h) = (image.width.unwrap_or(0), image.height.unwrap_or(0));
        if !self.options.limits.allows_image(w, h) {
            self.warn(
                "image_dimension_limit",
                format!("skipped oversized image ({w}x{h})"),
            )?;
            return Ok(None);
        }
        let encoded = encode_image(image).or_else(|| {
            let all = converted.get_or_insert_with(|| self.convert_images(page));
            all.remove(drawn.name()?)
        });
        let Some((mime, bytes)) = encoded else {
            self.warn(
                "pdf_image_error",
                format!("could not decode an image ({w}x{h})"),
            )?;
            return Ok(None);
        };
        let source = AssetSource {
            document_id: self.doc_id.clone(),
            page: Some(self.page),
            element_id: None,
        };
        let mut asset = build_embedded_asset(&mime, bytes, source);
        asset.metadata.width = Some(w);
        asset.metadata.height = Some(h);
        Ok(Some(asset))
    }

    /// The images of a page as `unpdf` converts them, by name: slower, and one bit
    /// becomes eight, but it knows every color space and codec.
    fn convert_images(&self, page: u32) -> HashMap<String, (String, Vec<u8>)> {
        let mut out = HashMap::new();
        let options = PageStreamOptions {
            extract_text: false,
            extract_resources: true,
            pages: PageSelection::Pages(vec![page]),
            ..stream_options(1)
        };
        // An error leaves images missing, which is reported for each.
        let _ = self.pdf.for_each_page(options, |event| {
            if let ParseEvent::PageParsed(page) = event {
                for (id, image) in page.images {
                    // `page3_Im0.png`: page and extension are added to the name in the file.
                    let name = id.split_once('_').and_then(|(_, n)| n.rsplit_once('.'));
                    if let Some((name, _)) = name {
                        out.insert(name.to_owned(), (image.mime_type, image.data));
                    }
                }
            }
            ControlFlow::Continue(())
        });
        out
    }
}

/// An image as a file, without converting its pixels; `None` when that isn't possible.
fn encode_image(image: RawXObject) -> Option<(String, Vec<u8>)> {
    match image.filter.as_deref() {
        Some("DCTDecode") => return Some(("image/jpeg".into(), image.data)),
        Some("JPXDecode") => return Some(("image/jp2".into(), image.data)),
        Some(_) => return None,
        None => {}
    }
    let mut samples = image.data;
    let mut bits = image.bits_per_component.unwrap_or(1);
    let is_indexed = matches!(image.color, Some(ImageColorSpace::Indexed { .. }));
    match image.decode.as_deref() {
        None => {}
        Some([0.0, 1.0] | [0.0, 1.0, 0.0, 1.0, 0.0, 1.0]) if !is_indexed => {}
        Some([1.0, 0.0] | [1.0, 0.0, 1.0, 0.0, 1.0, 0.0]) if !is_indexed => {
            samples.iter_mut().for_each(|b| *b = !*b);
        }
        // The default for a palette, spelled out.
        Some([0.0, max]) if is_indexed && *max == f32::from((1u16 << bits.min(15)) - 1) => {}
        Some(_) => return None,
    }
    let palette: Vec<u8>;
    let color = match image.color {
        // A stencil: what it paints is black, as on the page in most cases.
        _ if image.image_mask => {
            bits = 1;
            png::Color::Gray
        }
        Some(ImageColorSpace::Gray) => png::Color::Gray,
        Some(ImageColorSpace::Rgb) => png::Color::Rgb,
        Some(ImageColorSpace::Indexed { base, lookup, .. }) => {
            palette = match *base {
                ImageColorSpace::Rgb => lookup,
                ImageColorSpace::Gray => lookup.iter().flat_map(|v| [*v; 3]).collect(),
                _ => return None,
            };
            png::Color::Palette(&palette)
        }
        _ => return None,
    };
    let size = (image.width?, image.height?);
    Some((
        "image/png".into(),
        png::encode(size, bits, color, &samples)?,
    ))
}

/// The visible part of a page after turning it, and the matrix that turns it.
fn shown(backend: &RawBackend, page: PageId) -> (PageBox, [f32; 6]) {
    let raw = backend.crop_box(page);
    let (w, h, x, y) = (raw.width(), raw.height(), raw.llx, raw.lly);
    let at_origin = |urx, ury| PageBox {
        llx: 0.0,
        lly: 0.0,
        urx,
        ury,
    };
    match backend.page_rotation(page) % 360 {
        90 => (at_origin(h, w), [0.0, -1.0, 1.0, 0.0, -y, w + x]),
        180 => (at_origin(w, h), [-1.0, 0.0, 0.0, -1.0, w + x, h + y]),
        270 => (at_origin(h, w), [0.0, 1.0, -1.0, 0.0, h + y, -x]),
        _ => (at_origin(w, h), [1.0, 0.0, 0.0, 1.0, -x, -y]),
    }
}

fn span(s: TextSpan, mono: bool) -> Span {
    let size = s.font_size;
    let rect = if s.is_rotated() {
        // Only the start is known; the length is an estimate.
        let length = 0.5 * size * s.text.chars().count() as f32 * s.direction[1];
        Rect::new(s.x, s.y, s.width, length)
    } else {
        let width = s.ink_width.unwrap_or(s.width);
        Rect::new(s.x, s.y - 0.2 * size, width, size)
    };
    Span {
        text: clean(&s.text),
        rect,
        size,
        mono,
    }
}

/// An image, and where it is drawn.
struct DrawnImage {
    source: ImageSource,
    scope: ResourceScope,
    rect: Rect,
}

enum ImageSource {
    Named {
        key: Vec<u8>,
        /// `key` after those of the forms it is in, joined by `_`.
        path: String,
    },
    /// Written into the drawing commands.
    Inline(Vec<u8>),
}

impl DrawnImage {
    fn name(&self) -> Option<&str> {
        match &self.source {
            ImageSource::Named { path, .. } => Some(path),
            ImageSource::Inline(_) => None,
        }
    }
}

/// What a form draws, after moving it by a matrix.
type Form = ([f32; 6], Vec<ContentOp>);

/// Runs the drawing commands of a page and of the forms it uses, as far as they place
/// images.
struct Drawing<'a> {
    backend: &'a RawBackend,
    forms: HashMap<ObjectId, Rc<Form>>,
    images: Vec<DrawnImage>,
    /// Commands in forms that may still be run.
    budget: usize,
}

impl<'a> Drawing<'a> {
    fn of(backend: &'a RawBackend, page: PageId) -> Self {
        let mut drawing = Self {
            backend,
            forms: HashMap::new(),
            images: Vec::new(),
            budget: 1_000_000,
        };
        let content = backend.page_content(page).unwrap_or_default();
        let commands = backend.decode_content(&content).unwrap_or_default();
        let (_, turn) = shown(backend, page);
        drawing.run(
            &commands,
            ResourceScope::page(page),
            "",
            turn,
            &mut Vec::new(),
        );
        drawing
    }

    fn is_complete(&self) -> bool {
        self.budget > 0
    }

    /// `inside` are the forms being run: one that uses itself is not run again.
    fn run(
        &mut self,
        commands: &[ContentOp],
        scope: ResourceScope,
        path: &str,
        base: [f32; 6],
        inside: &mut Vec<ObjectId>,
    ) {
        if scope.form.is_some() {
            self.budget = self.budget.saturating_sub(commands.len() + 1);
        }
        let mut at = base;
        let mut saved = Vec::new();
        for command in commands {
            if !self.is_complete() {
                return;
            }
            let source = match (command.operator.as_ref(), command.operands.as_ref()) {
                ("q", _) => {
                    saved.push(at);
                    continue;
                }
                ("Q", _) => {
                    at = saved.pop().unwrap_or(at);
                    continue;
                }
                ("cm", m) => {
                    at = matrix(m).map_or(at, |m| multiply(m, at));
                    continue;
                }
                ("BI", [PdfValue::Str(body), ..]) => ImageSource::Inline(body.clone()),
                ("Do", [PdfValue::Name(name), ..]) => {
                    let path = format!("{path}{}", String::from_utf8_lossy(name));
                    if let Some(id) = self.backend.form_xobject_id(scope, name) {
                        if inside.len() < 32 && !inside.contains(&id) {
                            let form = self.form(id);
                            let scope = ResourceScope::form(scope.page, id);
                            inside.push(id);
                            let at = multiply(form.0, at);
                            self.run(&form.1, scope, &format!("{path}_"), at, inside);
                            inside.pop();
                        }
                        continue;
                    }
                    let key = name.clone();
                    ImageSource::Named { key, path }
                }
                _ => continue,
            };
            // An image fills the unit square.
            let [a, b, c, d, e, f] = at;
            let (x, y) = (e + a.min(0.0) + c.min(0.0), f + b.min(0.0) + d.min(0.0));
            self.images.push(DrawnImage {
                source,
                scope,
                rect: Rect::new(x, y, a.abs() + c.abs(), b.abs() + d.abs()),
            });
        }
    }

    fn form(&mut self, id: ObjectId) -> Rc<Form> {
        if let Some(form) = self.forms.get(&id) {
            return Rc::clone(form);
        }
        let form = self.backend.form_xobject(id);
        let matrix = form
            .as_ref()
            .map_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], |f| f.matrix);
        let content = form.and_then(|f| f.content).unwrap_or_default();
        let commands = self.backend.decode_content(&content).unwrap_or_default();
        let form = Rc::new((matrix, commands));
        self.forms.insert(id, Rc::clone(&form));
        form
    }
}

fn matrix(operands: &[PdfValue]) -> Option<[f32; 6]> {
    let mut out = [0.0; 6];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = match operands.get(i)? {
            PdfValue::Integer(n) => *n as f32,
            PdfValue::Real(n) => *n,
            _ => return None,
        };
    }
    Some(out)
}

/// `inner`, then `outer`.
fn multiply(m: [f32; 6], n: [f32; 6]) -> [f32; 6] {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

/// Index in `items` an image at `rect` belongs at: after the last thing above it.
fn image_position(items: &[Item], rect: Option<Rect>) -> usize {
    let Some(rect) = rect else {
        return items.len();
    };
    let middle = (rect.y0 + rect.y1) / 2.0;
    let beside = |r: &Rect| r.x0 < rect.x1 && r.x1 > rect.x0;
    let find = |is_above: bool| {
        move |i: &Item| {
            let r = i.rect.as_ref();
            r.is_some_and(|r| beside(r) && ((r.y0 + r.y1) / 2.0 >= middle) == is_above)
        }
    };
    // A page's scan lies behind its text, so it goes first.
    let above = |i: &Item| find(true)(i) && i.rect.is_some_and(|r| r.y0 > middle || r.y1 > rect.y1);
    match items.iter().rposition(above) {
        Some(last) => last + 1,
        None => items.iter().position(find(false)).unwrap_or(items.len()),
    }
}

fn paragraph_kind(p: &Paragraph, text: &str) -> ElementKind {
    // A large ornament is no heading.
    let has_words = text.contains(char::is_alphanumeric);
    if let Some(level) = p.style.heading_level.filter(|_| has_words) {
        return ElementKind::Heading { level };
    }
    match &p.style.list_info {
        Some(list) => ElementKind::ListItem {
            depth: list.level,
            marker: list.marker_text.as_deref().map(clean),
        },
        None => ElementKind::Paragraph,
    }
}

fn paragraph_text(p: &Paragraph) -> String {
    let mut text = String::new();
    for part in &p.content {
        match part {
            InlineContent::Text(run) => text += &run.text,
            InlineContent::Link { text: label, .. } => text += label,
            InlineContent::LineBreak => text.push('\n'),
            InlineContent::Image { .. } => {}
        }
    }
    let lines: Vec<String> = clean(&text)
        .lines()
        .map(|l| compact_dot_leaders(&l.split_whitespace().collect::<Vec<_>>().join(" ")))
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}

/// unpdf 0.65 writes table-of-contents leaders as `. . . .`; keep them as `....`.
fn compact_dot_leaders(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '.' {
            let mut dots = 0;
            let mut j = i;
            while j < chars.len() && chars[j] == '.' {
                dots += 1;
                j += 1;
                if j + 1 < chars.len() && chars[j] == ' ' && chars[j + 1] == '.' {
                    j += 1;
                } else {
                    break;
                }
            }
            if dots >= 4 {
                out.push_str(&".".repeat(dots));
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Whether monospaced text has the signs of a program. Books also set titles in such fonts.
fn is_program(text: &str) -> bool {
    text.contains([
        '{', '}', '[', ']', '<', '>', '=', ';', '$', '_', '|', '\\', '#', '*', '&',
    ])
}

/// All text of a block, to find its lines by.
fn block_text(block: &Block) -> String {
    match block {
        Block::Paragraph(p) => {
            let marker = p
                .style
                .list_info
                .as_ref()
                .and_then(|l| l.marker_text.as_deref());
            clean(marker.unwrap_or_default()) + &paragraph_text(p)
        }
        Block::Table(t) => {
            let cells = t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .flat_map(|c| &c.content);
            cells.map(paragraph_text).collect::<Vec<_>>().join("\n")
        }
        Block::Code { content } | Block::Raw { content } => clean(content),
        _ => String::new(),
    }
}

/// Undoes hyphenation. `unpdf` joins the lines of a paragraph with spaces; only its
/// lines tell `trace- ⏎ ment` from `pre- and postwar`.
fn join_hyphenated(mut text: String, lines: &[&Line]) -> String {
    for line in lines {
        let Some(word) = line.text.rsplit(' ').next().filter(|w| w.ends_with('-')) else {
            continue;
        };
        let broken = format!("{word} ");
        let Some(at) = text.find(&broken) else {
            continue;
        };
        let hyphen = at + word.len() - 1;
        let before = text[..hyphen].chars().next_back();
        let after = text[at + broken.len()..].chars().next();
        if before.is_some_and(char::is_lowercase) && after.is_some_and(char::is_lowercase) {
            text.replace_range(hyphen..hyphen + 2, "");
        }
    }
    text
}

fn bounding_box(r: Rect) -> BoundingBox {
    // Hundredths of a point are far below what a reader can see.
    let round = |v: f32| (v * 100.0).round() / 100.0;
    BoundingBox {
        x: round(r.x0),
        y: round(r.y0),
        width: round(r.width()),
        height: round(r.height()),
    }
}

/// Which lines of a page are running headers and footers, or page numbers: those at
/// its edges that neighbouring pages have too, at the same height.
fn running_lines(window: &VecDeque<PageText>, at: usize) -> Vec<bool> {
    let page = &window[at];
    let others: Vec<&(String, f32)> = window
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != at)
        .flat_map(|(_, other)| &other.edges)
        .collect();
    let repeats = |l: &Line| {
        let key = running_key(&l.text);
        others
            .iter()
            .any(|(k, y)| *k == key && (y - l.rect.y0).abs() < 4.0)
    };
    page.lines
        .iter()
        .map(|l| is_edge(&l.rect, &page.visible) && repeats(l))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_normalized_for_search() {
        assert_eq!(clean("e\u{FB03}cient\u{200B}\u{0}"), "efficient ");
        assert_eq!(clean("\u{FEE3}\u{FEAE}\u{FEA3}\u{FE92}\u{FE8E}"), "مرحبا");
        assert_eq!(clean("see (MSRC) here"), "see (MSRC) here");
        assert_eq!(clean("דווחו )MSRC( במקום"), "דווחו (MSRC) במקום");
        assert_eq!(clean("התחלתיים w(0), ואז"), "התחלתיים w(0), ואז");
        assert_eq!(clean("התחלתיים w)0(, ואז"), "התחלתיים w(0), ואז");
        assert_eq!(clean("כאן ∇E)w( מייצג"), "כאן ∇E(w) מייצג");
        assert_eq!(clean("דווחו )a )b( c( במקום"), "דווחו (a (b) c) במקום");
        assert_eq!(
            clean("ירידת מדרון )gradient descent(, ואז w(0)"),
            "ירידת מדרון (gradient descent), ואז w(0)"
        );
    }

    #[test]
    fn page_numbers_compare_equal() {
        assert_eq!(
            running_key("Report 9 of 120"),
            running_key("Report 10 of 120")
        );
        assert_eq!(running_key("xii PREFACE"), running_key("v PREFACE"));
        assert_ne!(running_key("Chapter one"), running_key("Chapter two"));
        assert!(
            ["12", "F-12", "xii", "- 12 -", "Page 12"]
                .iter()
                .all(|l| is_page_number(l))
        );
        assert!(!is_page_number("the end") && !is_page_number("sold 12 of them"));
    }

    #[test]
    fn only_words_broken_at_a_line_end_are_joined() {
        let span = |text: &str, y: f32| Span {
            text: text.into(),
            rect: Rect::new(0.0, y, 100.0, 10.0),
            size: 10.0,
            mono: false,
        };
        let lines = layout::lines(vec![
            span("pre- and postwar state-", 20.0),
            span("ments", 0.0),
        ]);
        let lines: Vec<&Line> = lines.iter().collect();
        assert_eq!(
            join_hyphenated("pre- and postwar state- ments".into(), &lines),
            "pre- and postwar statements"
        );
    }

    #[test]
    fn toc_leaders_lose_the_spaces_between_dots() {
        assert_eq!(
            compact_dot_leaders("Foreword . . . . . . . xi"),
            "Foreword ....... xi"
        );
        assert_eq!(
            compact_dot_leaders("p0, p1, p2, . . . which"),
            "p0, p1, p2, . . . which"
        );
    }
}
