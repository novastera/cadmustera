//! Engine: format detection, parser selection, resource limits, and the
//! extraction entry points.

use crate::assets::{
    AssetStore, AssetStoreError, DiskAssetStore, InMemoryAssetStore, asset_file_name,
};
use crate::ast::{AssetMetadata, DocumentFormat, NormalizedDocument};
use crate::events::{CancellationToken, DocumentBuilder, DocumentEvent, EventSink};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;

/// Limits enforced on untrusted input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceLimits {
    pub max_input_bytes: u64,
    /// Pages, slides, worksheets or sections.
    pub max_pages: u32,
    /// Images larger than these are skipped with a warning.
    pub max_image_width: u32,
    pub max_image_height: u32,
    pub max_image_pixels: u64,
    /// Limit on what an Office file may unpack to, and quota for the asset bytes
    /// written to `temp_dir`.
    pub max_decompressed_bytes: u64,
}

impl ResourceLimits {
    pub(crate) fn check_input(&self, len: u64) -> Result<(), EngineError> {
        check("max_input_bytes", len, self.max_input_bytes)
    }

    /// For parsers: fails when a document has more than `max_pages`.
    pub fn check_pages(&self, pages: usize) -> Result<(), EngineError> {
        check("max_pages", pages as u64, self.max_pages.into())
    }

    /// For parsers: whether an image is within the limits. Skip it with a warning if not.
    pub fn allows_image(&self, width: u32, height: u32) -> bool {
        width <= self.max_image_width
            && height <= self.max_image_height
            && u64::from(width) * u64::from(height) <= self.max_image_pixels
    }
}

pub(crate) fn check(limit: &'static str, actual: u64, max: u64) -> Result<(), EngineError> {
    if actual <= max {
        return Ok(());
    }
    Err(EngineError::ResourceLimitExceeded { limit, actual, max })
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 256 * 1024 * 1024,
            max_pages: 5_000,
            max_image_width: 16_384,
            max_image_height: 16_384,
            max_image_pixels: 100_000_000,
            max_decompressed_bytes: 512 * 1024 * 1024,
        }
    }
}

/// Options for one extraction.
#[derive(Clone)]
pub struct ExtractionOptions {
    /// Used for metadata and as a format hint after magic-byte detection.
    pub filename: Option<String>,
    /// Skips detection when set.
    pub format_hint: Option<DocumentFormat>,
    pub extract_assets: bool,
    pub extract_tables: bool,
    /// Most CPU cores this extraction may keep busy; 0 means all of them. The default
    /// is 1: everything runs on the calling thread. Only PDF pages are read in
    /// parallel, and WebAssembly always uses one. The result is the same for any number.
    pub threads: usize,
    pub limits: ResourceLimits,
    pub cancellation: Option<CancellationToken>,
    /// Store used by `extract_document`. Defaults to a `DiskAssetStore` in
    /// `temp_dir` when set, otherwise an `InMemoryAssetStore`.
    pub asset_store: Option<Arc<dyn AssetStore>>,
    pub temp_dir: Option<PathBuf>,
    /// Whether an auto-created `temp_dir` store deletes its files on drop.
    pub cleanup_temp_dir_on_drop: bool,
}

impl Default for ExtractionOptions {
    fn default() -> Self {
        Self {
            filename: None,
            format_hint: None,
            extract_assets: true,
            extract_tables: true,
            threads: 1,
            limits: ResourceLimits::default(),
            cancellation: None,
            asset_store: None,
            temp_dir: None,
            cleanup_temp_dir_on_drop: false,
        }
    }
}

impl std::fmt::Debug for ExtractionOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtractionOptions")
            .field("filename", &self.filename)
            .field("format_hint", &self.format_hint)
            .field("extract_assets", &self.extract_assets)
            .field("extract_tables", &self.extract_tables)
            .field("threads", &self.threads)
            .field("limits", &self.limits)
            .field("temp_dir", &self.temp_dir)
            .finish_non_exhaustive()
    }
}

impl ExtractionOptions {
    pub fn is_cancelled(&self) -> bool {
        self.cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }

    /// For parsers: `threads`, with 0 replaced by the number of cores available.
    pub fn thread_count(&self) -> usize {
        match self.threads {
            0 => std::thread::available_parallelism().map_or(1, usize::from),
            n => n,
        }
    }

    fn resolve_asset_store(&self) -> Result<Arc<dyn AssetStore>, EngineError> {
        if let Some(store) = &self.asset_store {
            return Ok(Arc::clone(store));
        }
        if let Some(dir) = &self.temp_dir {
            let store = DiskAssetStore::new(
                dir,
                self.cleanup_temp_dir_on_drop,
                Some(self.limits.max_decompressed_bytes),
            )?;
            return Ok(Arc::new(store));
        }
        Ok(Arc::new(InMemoryAssetStore::new()))
    }
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum EngineError {
    #[error("unsupported document format: {0}")]
    UnsupportedFormat(String),

    /// The file needs a password, or its protection isn't supported.
    #[error("the document is encrypted")]
    Encrypted,

    #[error("resource limit exceeded: {limit} is {max}, the document has {actual}")]
    ResourceLimitExceeded {
        limit: &'static str,
        actual: u64,
        max: u64,
    },

    #[error("extraction cancelled")]
    Cancelled,

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("parser error ({engine}): {message}")]
    ParseError { engine: String, message: String },

    #[error("asset storage error: {0}")]
    AssetStore(#[from] AssetStoreError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// What a parser handles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParserCapabilities {
    pub name: String,
    pub supported_formats: Vec<DocumentFormat>,
}

/// A document parser. Implement it to add a format or replace a built-in one.
pub trait ParserAdapter: Send + Sync {
    fn capabilities(&self) -> ParserCapabilities;

    fn supports(&self, format: &DocumentFormat) -> bool {
        self.capabilities().supported_formats.contains(format)
    }

    /// Parses `input`, emitting events in the order documented on
    /// [`DocumentEvent`]. Must start with `Started` and end with `Completed`.
    /// `input` is owned when the caller has no more use for it, which saves a
    /// parser that needs its own buffer from copying the file.
    fn parse(
        &self,
        input: Cow<'_, [u8]>,
        format: DocumentFormat,
        options: &ExtractionOptions,
        sink: &mut dyn EventSink,
    ) -> Result<(), EngineError>;
}

/// A collected extraction: the document and the store holding its asset bytes.
pub struct Extraction {
    pub document: NormalizedDocument,
    pub assets: Arc<dyn AssetStore>,
}

impl std::fmt::Debug for Extraction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Extraction")
            .field("document_id", &self.document.metadata.document_id)
            .field("asset_count", &self.document.assets.len())
            .finish()
    }
}

/// Detects formats, picks a parser, enforces limits, and runs extraction.
pub struct DocumentEngine {
    parsers: Vec<Arc<dyn ParserAdapter>>,
}

impl Default for DocumentEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DocumentEngine {
    /// An engine with the built-in parsers enabled by crate features.
    pub fn new() -> Self {
        #[allow(unused_mut)]
        let mut engine = Self::empty();
        #[cfg(feature = "office")]
        engine.parsers.push(Arc::new(crate::office::UndocAdapter));
        #[cfg(feature = "pdf")]
        engine.parsers.push(Arc::new(crate::pdf::UnpdfAdapter));
        #[cfg(feature = "html")]
        engine.parsers.push(Arc::new(crate::html::HtmlAdapter));
        #[cfg(feature = "odf")]
        engine.parsers.push(Arc::new(crate::odf::OdfAdapter));
        engine
    }

    /// An engine with no parsers.
    pub fn empty() -> Self {
        Self {
            parsers: Vec::new(),
        }
    }

    /// Adds a parser that takes priority over those already registered.
    pub fn with_parser(mut self, parser: Arc<dyn ParserAdapter>) -> Self {
        self.parsers.insert(0, parser);
        self
    }

    pub fn registered_capabilities(&self) -> Vec<ParserCapabilities> {
        self.parsers.iter().map(|p| p.capabilities()).collect()
    }

    /// Explicit hint, then content, then filename extension. Content wins over the
    /// name: inputs are untrusted and often renamed.
    pub fn detect_format(&self, input: &[u8], options: &ExtractionOptions) -> DocumentFormat {
        options
            .format_hint
            .clone()
            .or_else(|| DocumentFormat::from_magic_bytes(input))
            .unwrap_or_else(|| {
                let name = Path::new(options.filename.as_deref().unwrap_or_default());
                let ext = name.extension().and_then(|e| e.to_str());
                DocumentFormat::from_extension(ext.unwrap_or_default())
            })
    }

    /// Streams extraction events into `sink`, which is always called on the calling
    /// thread, whatever `options.threads` is. Pass the bytes by value (`Vec<u8>`) when
    /// you don't need them afterwards: it saves a copy.
    pub fn extract<'a>(
        &self,
        input: impl Into<Cow<'a, [u8]>>,
        options: &ExtractionOptions,
        sink: &mut dyn EventSink,
    ) -> Result<(), EngineError> {
        let input = input.into();
        if input.is_empty() {
            return Err(EngineError::InvalidInput("input buffer is empty".into()));
        }
        options.limits.check_input(input.len() as u64)?;
        let format = self.detect_format(&input, options);
        let parser = self
            .parsers
            .iter()
            .find(|p| p.supports(&format))
            .ok_or_else(|| match &format {
                DocumentFormat::Other(ext) if ext.is_empty() => {
                    EngineError::UnsupportedFormat("not recognized".into())
                }
                DocumentFormat::Other(ext) => EngineError::UnsupportedFormat(ext.clone()),
                known => EngineError::UnsupportedFormat(format!("no parser for {known:?}")),
            })?;

        let mut guarded = |event: DocumentEvent| {
            if options.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            sink.event(event)
        };
        parse_guarded(parser.as_ref(), input, format, options, &mut guarded)
    }

    /// Extracts into a `NormalizedDocument`, with asset bytes in the store
    /// chosen by `options` (memory by default, files with `temp_dir`).
    pub fn extract_document<'a>(
        &self,
        input: impl Into<Cow<'a, [u8]>>,
        options: &ExtractionOptions,
    ) -> Result<Extraction, EngineError> {
        let mut builder = DocumentBuilder::new(options.resolve_asset_store()?);
        self.extract(input, options, &mut builder)?;
        builder.finish()
    }

    /// Reads a file (checking its size first) and calls `extract_document`.
    pub fn extract_file(
        &self,
        path: impl AsRef<Path>,
        options: &ExtractionOptions,
    ) -> Result<Extraction, EngineError> {
        let path = path.as_ref();
        options.limits.check_input(std::fs::metadata(path)?.len())?;
        let mut options = options.clone();
        if options.filename.is_none() {
            options.filename = path.file_name().and_then(|s| s.to_str()).map(Into::into);
        }
        self.extract_document(std::fs::read(path)?, &options)
    }

    /// Extracts a file into a directory that people, LLMs and indexing tools can
    /// read directly:
    ///
    /// - `document.md`: the text, tables, and links to the images
    /// - `document.json`: the document AST
    /// - `images/<sha256>.<ext>`: the images, original bytes
    ///
    /// Links and `storage_uri` are relative, so the directory can be moved.
    /// Overwrites those files. Ignores `asset_store` and `temp_dir`.
    pub fn extract_to_dir(
        &self,
        path: impl AsRef<Path>,
        out_dir: impl AsRef<Path>,
        options: &ExtractionOptions,
    ) -> Result<NormalizedDocument, EngineError> {
        let out_dir = out_dir.as_ref();
        let images = out_dir.join("images");
        let options = ExtractionOptions {
            asset_store: None,
            temp_dir: Some(images.clone()),
            cleanup_temp_dir_on_drop: false,
            ..options.clone()
        };
        let mut document = self.extract_file(path, &options)?.document;
        for asset in &mut document.assets {
            asset.storage_uri = Some(format!("images/{}", asset_file_name(asset)));
        }
        if document.assets.is_empty() {
            // Only succeeds when empty.
            let _ = std::fs::remove_dir(&images);
        }
        let link = |a: &AssetMetadata| a.storage_uri.clone().unwrap_or_default();
        std::fs::write(out_dir.join("document.md"), document.to_markdown_with(link))?;
        let mut json =
            std::io::BufWriter::new(std::fs::File::create(out_dir.join("document.json"))?);
        serde_json::to_writer(&mut json, &document).map_err(std::io::Error::from)?;
        json.flush()?;
        Ok(document)
    }
}

/// Runs a parser, turning a panic inside a third-party parser into an error so
/// a malformed file cannot abort the host app. No effect under
/// `panic = "abort"`, which includes `wasm32-unknown-unknown`: there a panic
/// traps the instance and the Web Worker must be recreated.
fn parse_guarded(
    parser: &dyn ParserAdapter,
    input: Cow<'_, [u8]>,
    format: DocumentFormat,
    options: &ExtractionOptions,
    sink: &mut dyn EventSink,
) -> Result<(), EngineError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        parser.parse(input, format, options, sink)
    }))
    .unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_owned());
        Err(EngineError::ParseError {
            engine: parser.capabilities().name,
            message: format!("parser panicked: {message}"),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::DocumentMetadata;

    struct OnePageParser {
        panic: bool,
        format: DocumentFormat,
    }

    impl ParserAdapter for OnePageParser {
        fn capabilities(&self) -> ParserCapabilities {
            ParserCapabilities {
                name: "test".into(),
                supported_formats: vec![self.format.clone()],
            }
        }

        fn parse(
            &self,
            input: Cow<'_, [u8]>,
            format: DocumentFormat,
            _: &ExtractionOptions,
            sink: &mut dyn EventSink,
        ) -> Result<(), EngineError> {
            if self.panic {
                panic!("malformed xref");
            }
            let meta = DocumentMetadata::new(&input, format, "test", 1);
            sink.event(DocumentEvent::Started(meta))?;
            sink.event(DocumentEvent::Completed)
        }
    }

    fn engine(panic: bool) -> DocumentEngine {
        let format = DocumentFormat::Pdf;
        DocumentEngine::empty().with_parser(Arc::new(OnePageParser { panic, format }))
    }

    #[test]
    fn a_custom_parser_adds_a_format() {
        let format = DocumentFormat::Other("epub".into());
        let opts = ExtractionOptions {
            filename: Some("book.EPUB".into()),
            ..ExtractionOptions::default()
        };
        let err = engine(false).extract_document(b"x", &opts).unwrap_err();
        assert!(matches!(err, EngineError::UnsupportedFormat(ext) if ext == "epub"));
        let panic = false;
        let engine = engine(false).with_parser(Arc::new(OnePageParser { panic, format }));
        let doc = engine.extract_document(b"x", &opts).unwrap().document;
        assert_eq!(doc.metadata.container_count, 1);
    }

    #[test]
    fn enforces_max_input_bytes() {
        let mut opts = ExtractionOptions::default();
        opts.limits.max_input_bytes = 4;
        let err = engine(false)
            .extract_document(b"%PDF-1.7", &opts)
            .unwrap_err();
        assert!(matches!(err, EngineError::ResourceLimitExceeded { .. }));
    }

    #[test]
    fn parser_panic_becomes_error() {
        let err = engine(true)
            .extract_document(b"%PDF-1.7", &ExtractionOptions::default())
            .unwrap_err();
        assert!(err.to_string().contains("malformed xref"), "{err}");
    }

    #[test]
    fn cancellation_stops_before_the_next_event() {
        let token = CancellationToken::new();
        let opts = ExtractionOptions {
            cancellation: Some(token.clone()),
            ..ExtractionOptions::default()
        };
        let mut seen = 0;
        let err = engine(false)
            .extract(b"%PDF-1.7", &opts, &mut |_| {
                seen += 1;
                token.cancel();
                Ok(())
            })
            .unwrap_err();
        assert!(matches!(err, EngineError::Cancelled));
        assert_eq!(seen, 1);
    }

    #[test]
    fn magic_bytes_win_over_misleading_extension() {
        let opts = ExtractionOptions {
            filename: Some("renamed.docx".into()),
            ..ExtractionOptions::default()
        };
        assert_eq!(
            engine(false).detect_format(b"%PDF-1.7", &opts),
            DocumentFormat::Pdf
        );
    }
}
