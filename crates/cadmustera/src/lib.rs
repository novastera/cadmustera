//! Local-first document extraction.
//!
//! Cadmustera reads PDF, Office, HTML, and OpenDocument files and produces a canonical,
//! editor-independent document AST ([`ast`]) together with the original bytes
//! of embedded images ([`assets`]).
//!
//! Extraction is a stream of [`DocumentEvent`]s pushed, in document order, into
//! an [`EventSink`] you provide. A sink is the extension point: it can filter or
//! transform events, write them anywhere, or build its own structures. Chunking,
//! embeddings, OCR and vision models belong to the application, which feeds them
//! from these events or from the finished [`ast::NormalizedDocument`].
//!
//! ```no_run
//! use cadmustera::{DocumentEngine, DocumentEvent, ExtractionOptions};
//!
//! let engine = DocumentEngine::new();
//! let bytes = std::fs::read("report.pdf")?;
//!
//! // Stream: handle each element or image as soon as it is parsed.
//! engine.extract(&bytes, &ExtractionOptions::default(), &mut |event| {
//!     if let DocumentEvent::Asset(image) = &event {
//!         println!("{} ({} bytes)", image.metadata.mime_type, image.bytes.len());
//!     }
//!     Ok(())
//! })?;
//!
//! // Or write `document.md`, `document.json` and `images/` into a directory.
//! engine.extract_to_dir("report.pdf", "out/report", &ExtractionOptions::default())?;
//!
//! // Or collect everything: the AST plus an asset store (memory, or files
//! // when `ExtractionOptions::temp_dir` is set).
//! let extraction = engine.extract_document(bytes, &ExtractionOptions::default())?;
//! println!("{}", extraction.document.to_markdown());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![forbid(unsafe_code)]

pub mod assets;
pub mod ast;
mod engine;
mod events;
#[cfg(feature = "html")]
pub mod html;
#[cfg(feature = "pdf")]
mod layout;
#[cfg(feature = "odf")]
pub mod odf;
#[cfg(feature = "office")]
pub mod office;
#[cfg(feature = "pdf")]
pub mod pdf;
#[cfg(feature = "pdf")]
mod png;

pub use engine::{
    DocumentEngine, EngineError, Extraction, ExtractionOptions, ParserAdapter, ParserCapabilities,
    ResourceLimits,
};
pub use events::{CancellationToken, DocumentBuilder, DocumentEvent, EventSink};
