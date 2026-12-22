//! Extraction events, the sink trait applications implement, and the built-in
//! sink that collects a whole document.

use crate::assets::{AssetPayload, AssetStore};
use crate::ast::{
    Container, ContainerId, ContentElement, DocumentMetadata, ExtractedTable, ExtractionWarning,
    NormalizedDocument,
};
use crate::engine::{EngineError, Extraction};
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// One step of an extraction, delivered in document order.
///
/// Ordering guarantees: `Started` comes first and `Completed` last; every
/// element, table and asset arrives between its container's `ContainerStarted`
/// and `ContainerCompleted` (except Office assets never placed in the body,
/// which arrive just before `Completed`); an `Asset` is emitted once per
/// distinct content, before the first element that references it; a `Table`
/// precedes the `TableReference` element pointing at it.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
#[non_exhaustive]
pub enum DocumentEvent {
    Started(DocumentMetadata),
    /// A page, slide, worksheet or section begins.
    ContainerStarted(Container),
    Element(ContentElement),
    Table(ExtractedTable),
    /// An embedded asset with its original bytes (not serialized).
    Asset(AssetPayload),
    Warning(ExtractionWarning),
    /// A container is finished; `number` of `total` gives progress.
    ContainerCompleted {
        container_id: ContainerId,
        number: u32,
        total: u32,
    },
    Completed,
}

/// Receives extraction events. Implemented for any
/// `FnMut(DocumentEvent) -> Result<(), EngineError>` closure.
///
/// Returning an error stops the extraction and is returned to the caller;
/// use `EngineError::Cancelled` to stop early on purpose.
pub trait EventSink {
    fn event(&mut self, event: DocumentEvent) -> Result<(), EngineError>;
}

impl<F: FnMut(DocumentEvent) -> Result<(), EngineError>> EventSink for F {
    fn event(&mut self, event: DocumentEvent) -> Result<(), EngineError> {
        self(event)
    }
}

/// Cancels an extraction from another thread (e.g. a UI "cancel" button).
/// Checked before every event is delivered.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Sink that assembles the full `NormalizedDocument` and puts asset bytes in
/// an `AssetStore`. Used by `DocumentEngine::extract_document`; wrap it in your
/// own sink to transform events before they are collected.
pub struct DocumentBuilder {
    document: Option<NormalizedDocument>,
    assets: Arc<dyn AssetStore>,
}

impl DocumentBuilder {
    pub fn new(assets: Arc<dyn AssetStore>) -> Self {
        Self {
            document: None,
            assets,
        }
    }

    /// Returns the collected document. Fails if extraction never started.
    pub fn finish(self) -> Result<Extraction, EngineError> {
        let document = self
            .document
            .ok_or_else(|| EngineError::InvalidInput("no document was extracted".into()))?;
        Ok(Extraction {
            document,
            assets: self.assets,
        })
    }
}

impl EventSink for DocumentBuilder {
    fn event(&mut self, event: DocumentEvent) -> Result<(), EngineError> {
        if let DocumentEvent::Started(meta) = event {
            self.document = Some(NormalizedDocument::new(meta));
            return Ok(());
        }
        let doc = self
            .document
            .as_mut()
            .ok_or_else(|| EngineError::InvalidInput("event received before Started".into()))?;
        match event {
            DocumentEvent::Started(_) => unreachable!("handled above"),
            DocumentEvent::ContainerStarted(c) => doc.containers.push(c),
            DocumentEvent::Element(e) => doc.elements.push(e),
            DocumentEvent::Table(t) => doc.tables.push(t),
            DocumentEvent::Asset(payload) => {
                let meta = self.assets.put(payload)?;
                doc.assets.push(meta);
            }
            DocumentEvent::Warning(w) => doc.warnings.push(w),
            DocumentEvent::ContainerCompleted { .. } => {}
            DocumentEvent::Completed => doc.link_assets_to_elements(),
        }
        Ok(())
    }
}
