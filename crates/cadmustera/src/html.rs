//! HTML parser backed by `html5ever`.
//!
//! `html5ever` builds a tree. This module is the intermediary that turns that
//! tree into headings, lists, tables, images, and the other AST elements.
//! No `html5ever` type leaves this module. Nothing is fetched: an image that
//! is not a `data:` URL is reported and left out.

use crate::assets::{build_embedded_asset, infer_image_dimensions};
use crate::ast::{
    AssetId, AssetSource, Container, ContainerId, ContainerKind, ContentElement, DocumentFormat,
    DocumentId, DocumentMetadata, ElementId, ElementKind, ExtractedTable, ExtractionWarning,
    TableCell, TableId, detect_text_direction,
};
use crate::engine::{EngineError, ExtractionOptions, ParserAdapter, ParserCapabilities};
use crate::events::{DocumentEvent, EventSink};
use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, LocalName, Namespace, QualName, parse_document};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

const ENGINE: &str = "html5ever";
const MAX_NODES: u32 = 200_000;
const MAX_DEPTH: u8 = 64;
/// `html5ever` scans its stack of open elements on many tags, so a nest of
/// unclosed elements is quadratic. The walker already stops at 64; this only
/// bounds that stack. Deeper markup is left unread and reported as a depth warning.
const MAX_PARSE_DEPTH: u32 = 256;
const PARSE_CHUNK: usize = 4096;

/// Built-in HTML parser.
#[derive(Debug, Default, Clone)]
pub struct HtmlAdapter;

impl ParserAdapter for HtmlAdapter {
    fn capabilities(&self) -> ParserCapabilities {
        ParserCapabilities {
            name: ENGINE.to_owned(),
            supported_formats: vec![DocumentFormat::Html],
        }
    }

    fn parse(
        &self,
        input: Cow<'_, [u8]>,
        _format: DocumentFormat,
        options: &ExtractionOptions,
        sink: &mut dyn EventSink,
    ) -> Result<(), EngineError> {
        let text = String::from_utf8_lossy(&input);
        let text = text.trim_start_matches('\u{feff}');
        let parsed = parse_markup(text);
        if parsed.overflow {
            return Err(EngineError::ResourceLimitExceeded {
                limit: "max_decompressed_bytes",
                actual: u64::from(MAX_NODES) + 1,
                max: u64::from(MAX_NODES),
            });
        }

        let meta = read_meta(&parsed.document);
        let document = DocumentMetadata {
            title: meta.title,
            author: meta.author,
            subject: meta.subject,
            keywords: meta.keywords,
            source_filename: options.filename.clone(),
            ..DocumentMetadata::new(&input, DocumentFormat::Html, ENGINE, 1)
        };
        let doc_id = document.document_id.clone();
        sink.event(DocumentEvent::Started(document))?;

        let container_id = ContainerId::new("section_1");
        sink.event(DocumentEvent::ContainerStarted(Container {
            id: container_id.clone(),
            kind: ContainerKind::Section,
            number: 1,
            title: None,
            width: None,
            height: None,
        }))?;

        let mut run = Run {
            sink,
            options,
            doc_id,
            container_id,
            order: 0,
            tables: 0,
            emitted: HashSet::new(),
            header: 0,
            footer: 0,
            depth_warned: false,
            last_heading: None,
        };
        if let Some(body) =
            find_tag(&parsed.document, "body").or_else(|| find_tag(&parsed.document, "html"))
        {
            run.walk(&body, 0)?;
        }
        run.sink.event(DocumentEvent::ContainerCompleted {
            container_id: run.container_id.clone(),
            number: 1,
            total: 1,
        })?;
        run.sink.event(DocumentEvent::Completed)
    }
}

struct Meta {
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    keywords: Vec<String>,
}

fn read_meta(document: &Handle) -> Meta {
    let mut meta = Meta {
        title: None,
        author: None,
        subject: None,
        keywords: Vec::new(),
    };
    let Some(head) = find_tag(document, "head") else {
        return meta;
    };
    for child in children(&head) {
        match tag(&child).as_deref() {
            Some("title") => meta.title = nonempty(collapse(&raw_text(&child))),
            Some("meta") => {
                let name = attr(&child, "name")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let content = attr(&child, "content").unwrap_or_default();
                if content.trim().is_empty() {
                    continue;
                }
                match name.as_str() {
                    "author" => meta.author = nonempty(content),
                    "description" => meta.subject = nonempty(content),
                    "keywords" => {
                        meta.keywords = content
                            .split(',')
                            .map(|k| k.trim().to_owned())
                            .filter(|k| !k.is_empty())
                            .collect();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    meta
}

struct Run<'a> {
    sink: &'a mut dyn EventSink,
    options: &'a ExtractionOptions,
    doc_id: DocumentId,
    container_id: ContainerId,
    order: u32,
    tables: u32,
    emitted: HashSet<AssetId>,
    header: u8,
    footer: u8,
    depth_warned: bool,
    last_heading: Option<ElementId>,
}

impl Run<'_> {
    fn walk(&mut self, node: &Handle, depth: u8) -> Result<(), EngineError> {
        if depth > MAX_DEPTH {
            if !self.depth_warned {
                self.depth_warned = true;
                self.warn(
                    "html_depth_limit",
                    "skipped HTML nested more than 64 elements deep",
                )?;
            }
            return Ok(());
        }
        for child in children(node) {
            self.one(&child, depth)?;
        }
        Ok(())
    }

    fn one(&mut self, node: &Handle, depth: u8) -> Result<(), EngineError> {
        let Some(name) = tag(node) else {
            if let NodeData::Text(text) = &node.data {
                let text = collapse(&text.borrow());
                self.flow(&text)?;
            }
            return Ok(());
        };
        match name.as_str() {
            "script" | "style" | "noscript" | "template" | "iframe" | "object" | "embed"
            | "svg" | "math" | "head" | "link" | "meta" => Ok(()),
            "h1" => self.heading(1, node),
            "h2" => self.heading(2, node),
            "h3" => self.heading(3, node),
            "h4" => self.heading(4, node),
            "h5" => self.heading(5, node),
            "h6" => self.heading(6, node),
            "header" => self.banner(true, node, depth),
            "footer" => self.banner(false, node, depth),
            "ul" => self.list(node, depth, false),
            "ol" => self.list(node, depth, true),
            "table" => self.table(node),
            "pre" => self.code(node),
            "img" => self.image_el(node),
            "p" | "blockquote" | "figcaption" | "address" | "dt" | "dd" | "li" => {
                self.paragraph(node)
            }
            "span" | "a" | "b" | "i" | "em" | "strong" | "small" | "code" | "abbr" | "time"
            | "label" | "sup" | "sub" | "u" | "s" | "mark" => self.paragraph(node),
            _ => self.walk(node, depth.saturating_add(1)),
        }
    }

    fn banner(&mut self, header: bool, node: &Handle, depth: u8) -> Result<(), EngineError> {
        if header {
            self.header = self.header.saturating_add(1);
        } else {
            self.footer = self.footer.saturating_add(1);
        }
        self.walk(node, depth.saturating_add(1))?;
        if header {
            self.header = self.header.saturating_sub(1);
        } else {
            self.footer = self.footer.saturating_sub(1);
        }
        Ok(())
    }

    fn heading(&mut self, level: u8, node: &Handle) -> Result<(), EngineError> {
        let (text, images) = inline_of(node);
        self.emit(ElementKind::Heading { level }, text)?;
        self.images(images)
    }

    fn paragraph(&mut self, node: &Handle) -> Result<(), EngineError> {
        let (text, images) = inline_of(node);
        self.flow(&text)?;
        self.images(images)
    }

    fn code(&mut self, node: &Handle) -> Result<(), EngineError> {
        let mut text = String::new();
        raw_into(node, &mut text);
        let text = text.trim_matches(['\n', '\r']).to_owned();
        self.emit(ElementKind::CodeBlock, text)
    }

    fn flow(&mut self, text: &str) -> Result<(), EngineError> {
        let kind = if self.header > 0 {
            ElementKind::Header
        } else if self.footer > 0 {
            ElementKind::Footer
        } else {
            ElementKind::Paragraph
        };
        self.emit(kind, text.to_owned())
    }

    fn list(&mut self, node: &Handle, depth: u8, ordered: bool) -> Result<(), EngineError> {
        let mut number = attr(node, "start")
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(1);
        for child in children(node) {
            match tag(&child).as_deref() {
                Some("li") => {
                    self.item(&child, depth, ordered.then_some(number))?;
                    if ordered {
                        number = number.saturating_add(1);
                    }
                }
                Some("ul") => self.list(&child, depth.saturating_add(1), false)?,
                Some("ol") => self.list(&child, depth.saturating_add(1), true)?,
                _ => self.one(&child, depth)?,
            }
        }
        Ok(())
    }

    fn item(&mut self, node: &Handle, depth: u8, number: Option<u32>) -> Result<(), EngineError> {
        let mut text = String::new();
        let mut images = Vec::new();
        let mut nested = Vec::new();
        let mut rest = Vec::new();
        let mut took_text = false;
        for child in children(node) {
            match tag(&child).as_deref() {
                Some("ul" | "ol") => nested.push(child),
                Some("p" | "div") if !took_text => {
                    let (line, imgs) = inline_of(&child);
                    push_piece(&mut text, &line);
                    images.extend(imgs);
                    took_text = true;
                }
                None => {
                    if let NodeData::Text(piece) = &child.data {
                        push_piece(&mut text, &collapse(&piece.borrow()));
                        took_text = true;
                    }
                }
                Some("span" | "a" | "b" | "i" | "em" | "strong" | "code" | "br" | "img")
                    if !took_text =>
                {
                    inline_into(&child, &mut text, &mut images);
                    took_text = true;
                }
                _ => rest.push(child),
            }
        }
        let marker = number.map(|n| format!("{n}."));
        self.emit(ElementKind::ListItem { depth, marker }, collapse(&text))?;
        self.images(images)?;
        for child in rest {
            self.one(&child, depth)?;
        }
        for child in nested {
            let ordered = tag(&child).as_deref() == Some("ol");
            self.list(&child, depth.saturating_add(1), ordered)?;
        }
        Ok(())
    }

    fn table(&mut self, node: &Handle) -> Result<(), EngineError> {
        let mut caption = String::new();
        let mut rows = Vec::new();
        let mut nested = Vec::new();
        collect_table(node, false, &mut caption, &mut rows, &mut nested);
        if rows.is_empty() {
            return self.images_and_tables(Vec::new(), nested);
        }
        self.tables += 1;
        let table_id = TableId::new(format!("table_{}", self.tables));
        let mut cells = Vec::new();
        let mut images = Vec::new();
        let mut cols = 0u32;
        for (r, row) in rows.iter().enumerate() {
            let mut col = 0u32;
            for cell in row {
                if !cell.text.is_empty() {
                    cells.push(TableCell {
                        row: r as u32,
                        col,
                        row_span: cell.row_span,
                        col_span: cell.col_span,
                        text: cell.text.clone(),
                        is_header: cell.header,
                    });
                }
                images.extend(cell.images.iter().cloned());
                col = col.saturating_add(cell.col_span);
            }
            cols = cols.max(col);
        }
        if !cells.is_empty() {
            self.sink.event(DocumentEvent::Table(ExtractedTable {
                id: table_id.clone(),
                container_id: self.container_id.clone(),
                page_number: 1,
                rows: rows.len() as u32,
                cols,
                cells,
                bbox: None,
            }))?;
            self.emit(ElementKind::TableReference { table_id }, caption)?;
        }
        self.images_and_tables(images, nested)
    }

    fn images_and_tables(
        &mut self,
        images: Vec<(String, String)>,
        nested: Vec<Handle>,
    ) -> Result<(), EngineError> {
        self.images(images)?;
        for table in nested {
            self.table(&table)?;
        }
        Ok(())
    }

    fn images(&mut self, images: Vec<(String, String)>) -> Result<(), EngineError> {
        for (src, alt) in images {
            self.image_src(&src, &alt)?;
        }
        Ok(())
    }

    fn image_el(&mut self, node: &Handle) -> Result<(), EngineError> {
        let src = attr(node, "src").unwrap_or_default();
        let alt = attr(node, "alt").unwrap_or_default();
        self.image_src(&src, &alt)
    }

    fn image_src(&mut self, src: &str, alt: &str) -> Result<(), EngineError> {
        if !self.options.extract_assets {
            return Ok(());
        }
        let src = src.trim();
        if src.is_empty() {
            return Ok(());
        }
        let Some((mime, bytes)) = data_image(src) else {
            return self.warn(
                "html_external_image",
                "skipped an image that is not embedded in the file",
            );
        };
        if bytes.len() as u64 > self.options.limits.max_decompressed_bytes {
            return self.warn(
                "html_image_skipped",
                "skipped an image larger than the unpack limit",
            );
        }
        let size = infer_image_dimensions(&bytes, &mime);
        if let Some((w, h)) = size
            && !self.options.limits.allows_image(w, h)
        {
            return self.warn(
                "image_dimension_limit",
                &format!("skipped oversized image ({w}x{h})"),
            );
        }
        let element_id = self.next_id();
        let mut payload = build_embedded_asset(
            mime,
            bytes,
            AssetSource {
                document_id: self.doc_id.clone(),
                page: Some(1),
                element_id: Some(element_id.clone()),
            },
        );
        if let Some((w, h)) = size {
            payload.metadata.width = Some(w);
            payload.metadata.height = Some(h);
        }
        let id = payload.metadata.id.clone();
        if self.emitted.insert(id.clone()) {
            self.sink.event(DocumentEvent::Asset(payload))?;
        }
        self.emit_id(
            element_id,
            ElementKind::ImageReference { asset_id: id },
            alt.trim().to_owned(),
        )
    }

    fn emit(&mut self, kind: ElementKind, text: String) -> Result<(), EngineError> {
        if text.trim().is_empty() && !matches!(kind, ElementKind::TableReference { .. }) {
            return Ok(());
        }
        self.emit_id(self.next_id(), kind, text)
    }

    fn emit_id(
        &mut self,
        id: ElementId,
        kind: ElementKind,
        text: String,
    ) -> Result<(), EngineError> {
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
            page_number: 1,
            kind,
            direction: detect_text_direction(&text),
            text,
            bbox: None,
            parent_id,
        }))
    }

    fn next_id(&self) -> ElementId {
        ElementId::new(format!("el_1_{}", self.order))
    }

    fn warn(&mut self, code: &str, message: &str) -> Result<(), EngineError> {
        self.sink.event(DocumentEvent::Warning(ExtractionWarning {
            code: code.to_owned(),
            message: message.to_owned(),
            page: Some(1),
        }))
    }
}

struct HtmlCell {
    text: String,
    header: bool,
    col_span: u32,
    row_span: u32,
    images: Vec<(String, String)>,
}

fn collect_table(
    node: &Handle,
    header: bool,
    caption: &mut String,
    rows: &mut Vec<Vec<HtmlCell>>,
    nested: &mut Vec<Handle>,
) {
    for child in children(node) {
        match tag(&child).as_deref() {
            Some("caption") if caption.is_empty() => *caption = collapse(&raw_text(&child)),
            Some("thead") => collect_table(&child, true, caption, rows, nested),
            Some("tbody" | "tfoot") => collect_table(&child, false, caption, rows, nested),
            Some("tr") => {
                let mut row = Vec::new();
                for cell in children(&child) {
                    let name = tag(&cell);
                    let Some(name) = name.as_deref() else {
                        continue;
                    };
                    if name != "td" && name != "th" {
                        continue;
                    }
                    let (text, images) = inline_of(&cell);
                    find_tables(&cell, nested);
                    row.push(HtmlCell {
                        text,
                        header: header || name == "th",
                        col_span: span(&cell, "colspan"),
                        row_span: span(&cell, "rowspan"),
                        images,
                    });
                }
                if !row.is_empty() {
                    rows.push(row);
                }
            }
            Some("table") => nested.push(child),
            Some(_) => collect_table(&child, header, caption, rows, nested),
            None => {}
        }
    }
}

fn find_tables(node: &Handle, nested: &mut Vec<Handle>) {
    for child in children(node) {
        if tag(&child).as_deref() == Some("table") {
            nested.push(child);
        } else {
            find_tables(&child, nested);
        }
    }
}

fn span(node: &Handle, name: &str) -> u32 {
    attr(node, name)
        .and_then(|v| v.parse().ok())
        .filter(|n: &u32| *n > 0)
        .unwrap_or(1)
        .min(1000)
}

fn inline_of(node: &Handle) -> (String, Vec<(String, String)>) {
    let mut text = String::new();
    let mut images = Vec::new();
    inline_into(node, &mut text, &mut images);
    (collapse(&text), images)
}

fn inline_into(node: &Handle, text: &mut String, images: &mut Vec<(String, String)>) {
    for child in children(node) {
        match tag(&child).as_deref() {
            None => {
                if let NodeData::Text(piece) = &child.data {
                    push_collapsed(text, &piece.borrow());
                }
            }
            Some("script" | "style" | "noscript" | "template" | "table" | "ul" | "ol") => {}
            Some("br") => text.push('\n'),
            Some("img") => images.push((
                attr(&child, "src").unwrap_or_default(),
                attr(&child, "alt").unwrap_or_default(),
            )),
            Some(_) => inline_into(&child, text, images),
        }
    }
}

fn raw_into(node: &Handle, out: &mut String) {
    for child in children(node) {
        match tag(&child).as_deref() {
            None => {
                if let NodeData::Text(piece) = &child.data {
                    out.push_str(&piece.borrow());
                }
            }
            Some("br") => out.push('\n'),
            Some("script" | "style") => {}
            Some(_) => raw_into(&child, out),
        }
    }
}

fn raw_text(node: &Handle) -> String {
    let mut out = String::new();
    raw_into(node, &mut out);
    out
}

fn push_piece(out: &mut String, piece: &str) {
    if piece.is_empty() {
        return;
    }
    if !out.is_empty() && !out.ends_with([' ', '\n']) {
        out.push(' ');
    }
    out.push_str(piece);
}

fn push_collapsed(out: &mut String, piece: &str) {
    let mut spaced = out.ends_with([' ', '\n']) || out.is_empty();
    for ch in piece.chars() {
        if ch.is_whitespace() {
            if !spaced && !out.is_empty() {
                out.push(' ');
                spaced = true;
            }
        } else {
            out.push(ch);
            spaced = false;
        }
    }
}

fn collapse(text: &str) -> String {
    let mut out = String::new();
    push_collapsed(&mut out, text);
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn nonempty(text: String) -> Option<String> {
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn data_image(src: &str) -> Option<(String, Vec<u8>)> {
    let rest = src.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    if !meta.split(';').any(|p| p.eq_ignore_ascii_case("base64")) {
        return None;
    }
    let mime = meta
        .split(';')
        .next()
        .unwrap_or("application/octet-stream")
        .trim()
        .to_owned();
    if !mime.starts_with("image/") {
        return None;
    }
    let bytes = decode_base64(data)?;
    (!bytes.is_empty()).then_some((mime, bytes))
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() || byte == b'=' {
            continue;
        }
        acc = (acc << 6) | u32::from(val(byte)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
        if out.len() > 32 * 1024 * 1024 {
            return None;
        }
    }
    Some(out)
}

/// Feeds the parser in chunks and stops once the tree is too large or too deep.
/// Reading the rest would only grow `html5ever`'s open-element stack.
fn parse_markup(text: &str) -> Parsed {
    let mut parser = parse_document(Dom::new(), Default::default());
    let mut at = 0usize;
    while at < text.len() {
        if parser.tokenizer.sink.sink.halted() {
            break;
        }
        let mut end = at.saturating_add(PARSE_CHUNK).min(text.len());
        while end < text.len() && !text.is_char_boundary(end) {
            end += 1;
        }
        parser.process(StrTendril::from(&text[at..end]));
        at = end;
    }
    parser.finish()
}

fn children(node: &Handle) -> Vec<Handle> {
    node.children.borrow().clone()
}

fn tag(node: &Handle) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    }
}

fn attr(node: &Handle, key: &str) -> Option<String> {
    let NodeData::Element { attrs, .. } = &node.data else {
        return None;
    };
    attrs
        .borrow()
        .iter()
        .find(|a| &*a.name.local == key)
        .map(|a| a.value.to_string())
}

fn find_tag(node: &Handle, want: &str) -> Option<Handle> {
    let mut stack = children(node);
    stack.reverse();
    while let Some(child) = stack.pop() {
        if tag(&child).as_deref() == Some(want) {
            return Some(child);
        }
        let mut kids = children(&child);
        kids.reverse();
        stack.extend(kids);
    }
    None
}

/// Drops a tree without recursing. A nest of tens of thousands of elements
/// would overflow the stack if each `Rc` dropped its children in turn.
fn dismantle(root: &Handle) {
    let mut stack = vec![Rc::clone(root)];
    while let Some(node) = stack.pop() {
        stack.append(&mut node.children.borrow_mut());
    }
}

type Handle = Rc<Node>;

struct Node {
    parent: RefCell<Option<Weak<Node>>>,
    children: RefCell<Vec<Handle>>,
    data: NodeData,
}

enum NodeData {
    Document,
    Text(RefCell<StrTendril>),
    Element {
        name: QualName,
        attrs: RefCell<Vec<Attribute>>,
        template: Option<Handle>,
        mathml_annotation_xml_integration_point: bool,
    },
}

struct Dom {
    document: Handle,
    fallback: QualName,
    dummy: Handle,
    count: Cell<u32>,
    overflow: Cell<bool>,
    depth_capped: Cell<bool>,
}

struct Parsed {
    document: Handle,
    overflow: bool,
}

impl Drop for Parsed {
    fn drop(&mut self) {
        dismantle(&self.document);
    }
}

impl Dom {
    fn new() -> Self {
        let document = Rc::new(Node {
            parent: RefCell::new(None),
            children: RefCell::new(Vec::new()),
            data: NodeData::Document,
        });
        let fallback = QualName::new(
            None,
            Namespace::from("http://www.w3.org/1999/xhtml"),
            LocalName::from("div"),
        );
        let dummy = Rc::new(Node {
            parent: RefCell::new(None),
            children: RefCell::new(Vec::new()),
            data: NodeData::Element {
                name: fallback.clone(),
                attrs: RefCell::new(Vec::new()),
                template: None,
                mathml_annotation_xml_integration_point: false,
            },
        });
        Self {
            document,
            fallback,
            dummy,
            count: Cell::new(0),
            overflow: Cell::new(false),
            depth_capped: Cell::new(false),
        }
    }

    fn halted(&self) -> bool {
        self.overflow.get() || self.depth_capped.get()
    }

    fn too_deep(&self, parent: &Handle) -> bool {
        if element_depth(parent) < MAX_PARSE_DEPTH {
            return false;
        }
        self.depth_capped.set(true);
        true
    }

    fn alloc(&self, data: NodeData) -> Handle {
        let count = self.count.get().saturating_add(1);
        self.count.set(count);
        if count > MAX_NODES {
            self.overflow.set(true);
            return Rc::clone(&self.dummy);
        }
        Rc::new(Node {
            parent: RefCell::new(None),
            children: RefCell::new(Vec::new()),
            data,
        })
    }

    fn stopped(&self, node: &Handle) -> bool {
        self.overflow.get() && Rc::ptr_eq(node, &self.dummy)
    }
}

impl TreeSink for Dom {
    type Handle = Handle;
    type Output = Parsed;
    type ElemName<'a>
        = &'a QualName
    where
        Self: 'a;

    fn finish(self) -> Parsed {
        Parsed {
            document: self.document,
            overflow: self.overflow.get(),
        }
    }

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        Rc::clone(&self.document)
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> &'a QualName {
        match &target.data {
            NodeData::Element { name, .. } => name,
            _ => &self.fallback,
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        let template = flags.template.then(|| self.alloc(NodeData::Document));
        self.alloc(NodeData::Element {
            name,
            attrs: RefCell::new(attrs),
            template,
            mathml_annotation_xml_integration_point: flags.mathml_annotation_xml_integration_point,
        })
    }

    fn create_comment(&self, _: StrTendril) -> Handle {
        self.alloc(NodeData::Document)
    }

    fn create_pi(&self, _: StrTendril, _: StrTendril) -> Handle {
        self.alloc(NodeData::Document)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        if self.stopped(parent) || self.too_deep(parent) {
            return;
        }
        match child {
            NodeOrText::AppendText(text) => {
                if let Some(last) = parent.children.borrow().last().cloned()
                    && let NodeData::Text(buf) = &last.data
                {
                    buf.borrow_mut().push_tendril(&text);
                    return;
                }
                let node = self.alloc(NodeData::Text(RefCell::new(text)));
                attach(parent, node);
            }
            NodeOrText::AppendNode(node) => attach(parent, node),
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        if element.parent.borrow().is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &Handle) -> Handle {
        match &target.data {
            NodeData::Element {
                template: Some(contents),
                ..
            } => Rc::clone(contents),
            _ => Rc::clone(&self.dummy),
        }
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        Rc::ptr_eq(x, y)
    }

    fn set_quirks_mode(&self, _: QuirksMode) {}

    fn is_mathml_annotation_xml_integration_point(&self, handle: &Handle) -> bool {
        match &handle.data {
            NodeData::Element {
                mathml_annotation_xml_integration_point,
                ..
            } => *mathml_annotation_xml_integration_point,
            _ => false,
        }
    }

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        let parent = sibling.parent.borrow().as_ref().and_then(Weak::upgrade);
        let Some(parent) = parent else {
            return;
        };
        if self.stopped(&parent) || self.too_deep(&parent) {
            return;
        }
        let node = match child {
            NodeOrText::AppendNode(node) => node,
            NodeOrText::AppendText(text) => self.alloc(NodeData::Text(RefCell::new(text))),
        };
        detach(&node);
        let mut children = parent.children.borrow_mut();
        let Some(pos) = children.iter().position(|c| Rc::ptr_eq(c, sibling)) else {
            drop(children);
            attach(&parent, node);
            return;
        };
        if let NodeData::Text(buf) = &node.data
            && pos > 0
            && let NodeData::Text(prev) = &children[pos - 1].data
        {
            let extra = buf.borrow().clone();
            prev.borrow_mut().push_tendril(&extra);
            return;
        }
        *node.parent.borrow_mut() = Some(Rc::downgrade(&parent));
        children.insert(pos, node);
    }

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        let NodeData::Element { attrs: have, .. } = &target.data else {
            return;
        };
        let mut have = have.borrow_mut();
        for attr in attrs {
            if !have.iter().any(|a| a.name == attr.name) {
                have.push(attr);
            }
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        detach(target);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let kids = std::mem::take(&mut *node.children.borrow_mut());
        for child in kids {
            *child.parent.borrow_mut() = None;
            attach(new_parent, child);
        }
    }
}

fn element_depth(node: &Handle) -> u32 {
    let mut depth = 0u32;
    let mut parent = node.parent.borrow().as_ref().and_then(Weak::upgrade);
    while let Some(current) = parent {
        depth = depth.saturating_add(1);
        if depth > MAX_PARSE_DEPTH {
            return depth;
        }
        parent = current.parent.borrow().as_ref().and_then(Weak::upgrade);
    }
    depth
}

fn attach(parent: &Handle, child: Handle) {
    detach(&child);
    *child.parent.borrow_mut() = Some(Rc::downgrade(parent));
    parent.children.borrow_mut().push(child);
}

fn detach(node: &Handle) {
    let parent = node.parent.borrow_mut().take().and_then(|w| w.upgrade());
    if let Some(parent) = parent {
        parent
            .children
            .borrow_mut()
            .retain(|c| !Rc::ptr_eq(c, node));
    }
}
