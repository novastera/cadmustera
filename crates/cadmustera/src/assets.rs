//! Embedded asset payloads, content-hash identifiers, and storage backends
//! (in memory, or files on disk so image bytes stay out of RAM).

use crate::ast::{AssetId, AssetMetadata, AssetSource};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use thiserror::Error;

/// Computes a lowercase hexadecimal SHA-256 digest.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Asset metadata with the original bytes. Serializes without the bytes.
#[derive(Debug, Clone, Serialize)]
pub struct AssetPayload {
    pub metadata: AssetMetadata,
    #[serde(skip)]
    pub bytes: Arc<[u8]>,
}

/// Errors returned by `AssetStore` implementations.
#[derive(Debug, Error)]
pub enum AssetStoreError {
    #[error("asset store I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("asset store quota exceeded: {0}")]
    QuotaExceeded(String),
    #[error("asset store internal lock poisoned")]
    LockPoisoned,
}

/// Where `DocumentBuilder` keeps asset bytes. Asset ids are content hashes,
/// so one store can safely serve several documents: identical bytes share an id.
pub trait AssetStore: Send + Sync {
    /// Stores an asset and returns its metadata, with `storage_uri` set when
    /// the bytes were written out of memory.
    fn put(&self, payload: AssetPayload) -> Result<AssetMetadata, AssetStoreError>;

    /// Returns an asset's bytes and the metadata it was first stored with.
    fn get(&self, id: &AssetId) -> Result<Option<AssetPayload>, AssetStoreError>;

    /// Metadata of every stored asset, in insertion order.
    fn list_metadata(&self) -> Result<Vec<AssetMetadata>, AssetStoreError>;
}

/// Keeps asset bytes in memory.
#[derive(Debug, Default)]
pub struct InMemoryAssetStore {
    inner: RwLock<(HashMap<AssetId, AssetPayload>, Vec<AssetId>)>,
}

impl InMemoryAssetStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AssetStore for InMemoryAssetStore {
    fn put(&self, payload: AssetPayload) -> Result<AssetMetadata, AssetStoreError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| AssetStoreError::LockPoisoned)?;
        let (by_id, order) = &mut *guard;
        let meta = payload.metadata.clone();
        if !by_id.contains_key(&meta.id) {
            order.push(meta.id.clone());
            by_id.insert(meta.id.clone(), payload);
        }
        Ok(meta)
    }

    fn get(&self, id: &AssetId) -> Result<Option<AssetPayload>, AssetStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| AssetStoreError::LockPoisoned)?;
        Ok(guard.0.get(id).cloned())
    }

    fn list_metadata(&self) -> Result<Vec<AssetMetadata>, AssetStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| AssetStoreError::LockPoisoned)?;
        let (by_id, order) = &*guard;
        Ok(order
            .iter()
            .filter_map(|id| by_id.get(id))
            .map(|p| p.metadata.clone())
            .collect())
    }
}

/// Writes asset bytes to `<root>/<sha256>.<ext>`, so memory holds only metadata.
/// Suited to CLI/server pipelines and mobile cache directories. Not available
/// in the browser: there, read bytes from an `InMemoryAssetStore` and move
/// them to OPFS/IndexedDB.
#[derive(Debug)]
pub struct DiskAssetStore {
    root_dir: PathBuf,
    cleanup_on_drop: bool,
    max_total_bytes: Option<u64>,
    state: RwLock<DiskState>,
}

#[derive(Debug, Default)]
struct DiskState {
    by_id: HashMap<AssetId, (AssetMetadata, PathBuf)>,
    order: Vec<AssetId>,
    total_bytes: u64,
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

impl DiskAssetStore {
    /// Creates the store in `root_dir` (created if missing). With
    /// `cleanup_on_drop`, the files this store wrote are deleted on drop.
    pub fn new(
        root_dir: impl AsRef<Path>,
        cleanup_on_drop: bool,
        max_total_bytes: Option<u64>,
    ) -> Result<Self, AssetStoreError> {
        let root_dir = root_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&root_dir)?;
        Ok(Self {
            root_dir,
            cleanup_on_drop,
            max_total_bytes,
            state: RwLock::new(DiskState::default()),
        })
    }

    /// A store in a fresh directory under the system temp dir, removed on drop.
    pub fn new_temp(max_total_bytes: Option<u64>) -> Result<Self, AssetStoreError> {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("cadmustera-{}-{seq}", std::process::id()));
        Self::new(dir, true, max_total_bytes)
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    /// Bytes written by this store.
    pub fn total_bytes(&self) -> u64 {
        self.state.read().map(|s| s.total_bytes).unwrap_or(0)
    }
}

impl Drop for DiskAssetStore {
    fn drop(&mut self) {
        if !self.cleanup_on_drop {
            return;
        }
        if let Ok(state) = self.state.get_mut() {
            for (_, path) in state.by_id.values() {
                let _ = std::fs::remove_file(path);
            }
        }
        // Only succeeds when empty: never deletes files this store did not write.
        let _ = std::fs::remove_dir(&self.root_dir);
    }
}

impl AssetStore for DiskAssetStore {
    fn put(&self, payload: AssetPayload) -> Result<AssetMetadata, AssetStoreError> {
        let mut state = self
            .state
            .write()
            .map_err(|_| AssetStoreError::LockPoisoned)?;
        let path = self.root_dir.join(asset_file_name(&payload.metadata));
        let mut meta = payload.metadata;
        meta.storage_uri = Some(path_to_file_uri(&path));

        if !path.exists() {
            let len = payload.bytes.len() as u64;
            if let Some(cap) = self.max_total_bytes
                && state.total_bytes.saturating_add(len) > cap
            {
                return Err(AssetStoreError::QuotaExceeded(format!(
                    "{cap} bytes (written {}, incoming {len})",
                    state.total_bytes
                )));
            }
            // Renamed when complete: an interrupted write must not pass for the asset.
            let partial = path.with_extension("part");
            std::fs::write(&partial, &payload.bytes)?;
            std::fs::rename(&partial, &path)?;
            state.total_bytes += len;
        }
        if !state.by_id.contains_key(&meta.id) {
            state.order.push(meta.id.clone());
            state.by_id.insert(meta.id.clone(), (meta.clone(), path));
        }
        Ok(meta)
    }

    fn get(&self, id: &AssetId) -> Result<Option<AssetPayload>, AssetStoreError> {
        let entry = {
            let state = self
                .state
                .read()
                .map_err(|_| AssetStoreError::LockPoisoned)?;
            state.by_id.get(id).cloned()
        };
        match entry {
            Some((metadata, path)) => Ok(Some(AssetPayload {
                metadata,
                bytes: Arc::from(std::fs::read(path)?),
            })),
            None => Ok(None),
        }
    }

    fn list_metadata(&self) -> Result<Vec<AssetMetadata>, AssetStoreError> {
        let state = self
            .state
            .read()
            .map_err(|_| AssetStoreError::LockPoisoned)?;
        Ok(state
            .order
            .iter()
            .filter_map(|id| state.by_id.get(id))
            .map(|(m, _)| m.clone())
            .collect())
    }
}

/// File name an asset is stored under: `<sha256>.<ext>`.
pub fn asset_file_name(asset: &AssetMetadata) -> String {
    format!("{}.{}", asset.sha256, extension_for_mime(&asset.mime_type))
}

/// File extension for a MIME type (`bin` when unknown).
pub fn extension_for_mime(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/jp2" => "jp2",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/tiff" => "tif",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        "image/x-emf" | "image/emf" => "emf",
        "image/x-wmf" | "image/wmf" => "wmf",
        _ => "bin",
    }
}

/// `file://` URI for a path, percent-encoding anything outside `[A-Za-z0-9-._~/:]`.
fn path_to_file_uri(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut uri = String::from(if normalized.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for b in normalized.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// Builds an embedded asset from its original bytes. The id is derived from
/// the content hash: the same image always gets the same id.
pub fn build_embedded_asset(
    mime_type: impl Into<String>,
    bytes: impl Into<Arc<[u8]>>,
    source: AssetSource,
) -> AssetPayload {
    let bytes: Arc<[u8]> = bytes.into();
    let mime = mime_type.into();
    let sha256 = sha256_hex(&bytes);
    let dims = infer_image_dimensions(&bytes, &mime);
    let metadata = AssetMetadata {
        id: AssetId::new(format!("asset_{}", &sha256[..16])),
        mime_type: mime,
        sha256,
        size_bytes: bytes.len() as u64,
        width: dims.map(|(w, _)| w),
        height: dims.map(|(_, h)| h),
        storage_uri: None,
        source,
        related_elements: Vec::new(),
    };
    AssetPayload { metadata, bytes }
}

/// Sniffs pixel dimensions from PNG or JPEG headers without decoding full bitmaps.
pub fn infer_image_dimensions(bytes: &[u8], mime_type: &str) -> Option<(u32, u32)> {
    if (mime_type == "image/png" || bytes.starts_with(b"\x89PNG\r\n\x1a\n")) && bytes.len() >= 24 {
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((width, height));
    }

    if (mime_type == "image/jpeg" || bytes.starts_with(&[0xFF, 0xD8])) && bytes.len() >= 4 {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if matches!(
                marker,
                0xC0 | 0xC1
                    | 0xC2
                    | 0xC3
                    | 0xC5
                    | 0xC6
                    | 0xC7
                    | 0xC9
                    | 0xCA
                    | 0xCB
                    | 0xCD
                    | 0xCE
                    | 0xCF
            ) {
                let height = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let width = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return Some((width, height));
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if i + 3 >= bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if seg_len < 2 {
                break;
            }
            i += 2 + seg_len;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::DocumentId;

    fn payload(bytes: &[u8], doc: &str) -> AssetPayload {
        build_embedded_asset(
            "image/png",
            Arc::<[u8]>::from(bytes),
            AssetSource {
                document_id: DocumentId::new(doc),
                page: Some(1),
                element_id: None,
            },
        )
    }

    #[test]
    fn ids_are_content_hashes() {
        assert_eq!(
            payload(b"same", "d1").metadata.id,
            payload(b"same", "d2").metadata.id
        );
        assert_ne!(
            payload(b"one", "d1").metadata.id,
            payload(b"two", "d1").metadata.id
        );
    }

    #[test]
    fn shared_store_returns_each_documents_own_metadata() {
        let store = InMemoryAssetStore::new();
        store.put(payload(b"img", "d1")).unwrap();
        let second = store.put(payload(b"img", "d2")).unwrap();
        assert_eq!(second.source.document_id.as_str(), "d2");
        assert_eq!(store.list_metadata().unwrap().len(), 1);
    }

    #[test]
    fn disk_store_writes_once_and_cleans_up_only_its_files() {
        let store = DiskAssetStore::new_temp(Some(1024)).unwrap();
        let root = store.root_dir().to_path_buf();
        let meta = store.put(payload(b"png-bytes", "d1")).unwrap();
        store.put(payload(b"png-bytes", "d2")).unwrap();
        assert_eq!(store.total_bytes(), 9);
        assert!(meta.storage_uri.as_deref().unwrap().starts_with("file://"));
        assert_eq!(&*store.get(&meta.id).unwrap().unwrap().bytes, b"png-bytes");
        drop(store);
        assert!(!root.exists());
    }

    #[test]
    fn file_uris_are_percent_encoded() {
        assert_eq!(
            path_to_file_uri(Path::new("/data/My Cache/a.png")),
            "file:///data/My%20Cache/a.png"
        );
    }

    #[test]
    fn sniffs_png_dimensions() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(infer_image_dimensions(&png, "image/png"), Some((640, 480)));
    }
}
