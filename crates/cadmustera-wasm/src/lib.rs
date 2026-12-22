//! WebAssembly bindings, published to npm as `@novastera-oss/wasm-cadmustera`.
//!
//! Run inside a Web Worker: extraction is synchronous and CPU-bound. A Rust
//! panic traps the instance (wasm32 aborts on panic); after an error mentioning
//! `unreachable`, recreate the worker.

use cadmustera::assets::AssetStore;
use cadmustera::ast::AssetId;
use cadmustera::{DocumentEngine, DocumentEvent, EngineError, ExtractionOptions};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

fn js_err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// `{ "extractAssets": bool, "extractTables": bool, "maxPages": n, "maxInputBytes": n }`
fn options(
    filename: Option<String>,
    options_json: Option<String>,
) -> Result<ExtractionOptions, JsValue> {
    let mut opts = ExtractionOptions {
        filename,
        ..ExtractionOptions::default()
    };
    let Some(raw) = options_json.filter(|s| !s.trim().is_empty()) else {
        return Ok(opts);
    };
    let v: serde_json::Value = serde_json::from_str(&raw).map_err(js_err)?;
    if let Some(b) = v["extractAssets"].as_bool() {
        opts.extract_assets = b;
    }
    if let Some(b) = v["extractTables"].as_bool() {
        opts.extract_tables = b;
    }
    if let Some(n) = v["maxPages"].as_u64() {
        opts.limits.max_pages = n.min(u32::MAX as u64) as u32;
    }
    if let Some(n) = v["maxInputBytes"].as_u64() {
        opts.limits.max_input_bytes = n;
    }
    Ok(opts)
}

/// A finished extraction. Asset bytes stay in WASM memory until `free()`.
#[wasm_bindgen]
pub struct Extraction {
    json: String,
    assets: Arc<dyn AssetStore>,
}

#[wasm_bindgen]
impl Extraction {
    /// The document AST as JSON. `assets` lists every asset id and MIME type.
    pub fn json(&self) -> String {
        self.json.clone()
    }

    /// Original bytes of an asset as a new `Uint8Array`, or `undefined`.
    pub fn asset_bytes(&self, asset_id: &str) -> Result<Option<Vec<u8>>, JsValue> {
        Ok(self
            .assets
            .get(&AssetId::new(asset_id))
            .map_err(js_err)?
            .map(|p| p.bytes.to_vec()))
    }
}

#[wasm_bindgen(start)]
pub fn init_panic_hook() {
    console_error_panic_hook::set_once();
}

#[wasm_bindgen]
pub fn capabilities_json() -> Result<String, JsValue> {
    serde_json::to_string(&DocumentEngine::new().registered_capabilities()).map_err(js_err)
}

/// Extracts the whole document.
#[wasm_bindgen]
pub fn extract_document(
    bytes: Vec<u8>,
    filename: Option<String>,
    options_json: Option<String>,
) -> Result<Extraction, JsValue> {
    let opts = options(filename, options_json)?;
    let ex = DocumentEngine::new()
        .extract_document(bytes, &opts)
        .map_err(js_err)?;
    Ok(Extraction {
        json: serde_json::to_string(&ex.document).map_err(js_err)?,
        assets: ex.assets,
    })
}

/// Streams extraction: calls `on_event(eventJson, assetBytes)` for each event,
/// in document order. `assetBytes` is a `Uint8Array` for `asset` events and
/// `undefined` otherwise. Return `false` from the callback to stop.
#[wasm_bindgen]
pub fn extract_stream(
    bytes: Vec<u8>,
    filename: Option<String>,
    options_json: Option<String>,
    on_event: &js_sys::Function,
) -> Result<(), JsValue> {
    let opts = options(filename, options_json)?;
    let mut callback_error = None;
    let result = DocumentEngine::new().extract(bytes, &opts, &mut |event: DocumentEvent| {
        let json =
            serde_json::to_string(&event).map_err(|e| EngineError::InvalidInput(e.to_string()))?;
        let asset = match &event {
            DocumentEvent::Asset(a) => JsValue::from(js_sys::Uint8Array::from(&a.bytes[..])),
            _ => JsValue::UNDEFINED,
        };
        match on_event.call2(&JsValue::NULL, &JsValue::from_str(&json), &asset) {
            Ok(v) if v == JsValue::FALSE => Err(EngineError::Cancelled),
            Ok(_) => Ok(()),
            Err(e) => {
                callback_error = Some(e);
                Err(EngineError::Cancelled)
            }
        }
    });
    match (result, callback_error) {
        (_, Some(e)) => Err(e),
        (Err(EngineError::Cancelled), None) => Ok(()),
        (r, None) => r.map_err(js_err),
    }
}

#[wasm_bindgen]
pub fn extract_markdown(bytes: Vec<u8>, filename: Option<String>) -> Result<String, JsValue> {
    let opts = options(filename, None)?;
    let ex = DocumentEngine::new()
        .extract_document(bytes, &opts)
        .map_err(js_err)?;
    Ok(ex.document.to_markdown())
}
