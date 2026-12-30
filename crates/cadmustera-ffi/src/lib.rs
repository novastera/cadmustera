//! C ABI used by `@novastera-oss/rn-cadmustera` on Android and iOS.
//!
//! `cadmustera_extract_to_dir_json` writes Markdown, JSON and images into a
//! directory and returns a short summary, so a large document never crosses the
//! bridge. The other two return the document AST as JSON; asset bytes are written
//! to `tempDir` and referenced by each asset's `storage_uri` (`file://`), which
//! React Native's `<Image>` and Expo FileSystem read directly. Every returned
//! string is allocated here: release it with `cadmustera_free_string`.
//!
//! Return codes: 0 ok, 1 invalid argument, 2 invalid options, 3 extraction
//! failed, 4 serialization failed.

use cadmustera::{DocumentEngine, EngineError, ExtractionOptions};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr;
use std::slice;

fn write_c_string(target: *mut *mut c_char, value: &str) {
    if target.is_null() {
        return;
    }
    if let Ok(cstr) = CString::new(value.replace('\0', "")) {
        unsafe { *target = cstr.into_raw() };
    }
}

unsafe fn read_optional_str(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .ok()
        .map(ToOwned::to_owned)
}

/// Options JSON: `{ "tempDir": path|file-URI, "extractAssets": bool,
/// "extractTables": bool, "maxPages": n, "threads": n }`. `threads` is the most
/// CPU cores to use (default 1, 0 for all). `extractAssets` defaults to true
/// when `tempDir` is set; true without `tempDir` is an error, because the
/// bytes would have nowhere to go. `out_dir` takes the place of `tempDir`.
fn parse_options(
    options_json: Option<String>,
    filename: Option<String>,
    out_dir: Option<PathBuf>,
) -> Result<ExtractionOptions, String> {
    let v: serde_json::Value = match options_json.filter(|s| !s.trim().is_empty()) {
        Some(raw) => serde_json::from_str(&raw).map_err(|e| e.to_string())?,
        None => serde_json::Value::Null,
    };
    let mut opts = ExtractionOptions {
        filename,
        ..ExtractionOptions::default()
    };
    if let Some(n) = v["maxPages"].as_u64() {
        opts.limits.max_pages = n.min(u32::MAX as u64) as u32;
    }
    if let Some(n) = v["threads"].as_u64() {
        opts.threads = usize::try_from(n).unwrap_or(usize::MAX);
    }
    if let Some(b) = v["extractTables"].as_bool() {
        opts.extract_tables = b;
    }
    opts.temp_dir = match out_dir {
        Some(dir) => Some(dir),
        None => v["tempDir"].as_str().map(path_from_uri).transpose()?,
    };
    opts.extract_assets = match (v["extractAssets"].as_bool(), &opts.temp_dir) {
        (Some(true), None) => {
            return Err("extractAssets requires tempDir (e.g. the app cache directory)".into());
        }
        (Some(b), _) => b,
        (None, dir) => dir.is_some(),
    };
    Ok(opts)
}

/// Accepts a plain path or a `file://` URI (as Expo and iOS hand out), decoding
/// percent-escapes such as `%20`. Other schemes (Android `content://`) must be
/// copied to a file by the native side first.
fn path_from_uri(value: &str) -> Result<PathBuf, String> {
    let Some(rest) = value.strip_prefix("file://") else {
        if value.contains("://") {
            return Err(format!(
                "unsupported URI scheme (copy to a file first): {value}"
            ));
        }
        return Ok(PathBuf::from(value));
    };
    let raw = rest.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            raw[i],
            raw.get(i + 1).copied().and_then(hex),
            raw.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    let path = String::from_utf8(out)
        .map_err(|_| format!("file URI is not valid UTF-8 once decoded: {value}"))?;
    // `file:///C:/x` -> `C:/x` (Windows hosts: tests and desktop).
    #[cfg(windows)]
    let path = match path.as_bytes() {
        [b'/', _, b':', ..] => path[1..].to_owned(),
        _ => path,
    };
    Ok(PathBuf::from(path))
}

/// Threads that apps start have small stacks (512 KB on iOS), and a stack overflow
/// takes the app down. So each extraction runs on a thread with the size of a main
/// thread's stack, while the caller waits.
const STACK_BYTES: usize = 8 * 1024 * 1024;

fn on_large_stack<T: Send>(
    extract: impl FnOnce() -> Result<T, EngineError> + Send,
) -> Result<T, EngineError> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("cadmustera".into())
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, extract)?
            .join()
            .unwrap_or_else(|_| Err(EngineError::InvalidInput("extraction panicked".into())))
    })
}

fn finish(
    result: Result<impl serde::Serialize, EngineError>,
    out_json: *mut *mut c_char,
    out_error: *mut *mut c_char,
) -> i32 {
    let output = match result {
        Ok(output) => output,
        Err(e) => {
            write_c_string(out_error, &e.to_string());
            return 3;
        }
    };
    match serde_json::to_string(&output) {
        Ok(json) => {
            write_c_string(out_json, &json);
            0
        }
        Err(e) => {
            write_c_string(out_error, &e.to_string());
            4
        }
    }
}

/// Parser capabilities as JSON. Release with `cadmustera_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn cadmustera_capabilities_json() -> *mut c_char {
    serde_json::to_string(&DocumentEngine::new().registered_capabilities())
        .ok()
        .and_then(|s| CString::new(s).ok())
        .map_or(ptr::null_mut(), CString::into_raw)
}

/// Extracts a document from memory.
///
/// # Safety
/// `data_ptr` must be valid for `data_len` bytes; string arguments must be null
/// or NUL-terminated; `out_json`/`out_error` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cadmustera_extract_bytes_json(
    data_ptr: *const u8,
    data_len: usize,
    filename_ptr: *const c_char,
    options_json_ptr: *const c_char,
    out_json: *mut *mut c_char,
    out_error: *mut *mut c_char,
) -> i32 {
    if data_ptr.is_null() || data_len == 0 {
        write_c_string(out_error, "input buffer is null or empty");
        return 1;
    }
    let bytes = unsafe { slice::from_raw_parts(data_ptr, data_len) };
    let filename = unsafe { read_optional_str(filename_ptr) };
    let opts = match parse_options(
        unsafe { read_optional_str(options_json_ptr) },
        filename,
        None,
    ) {
        Ok(o) => o,
        Err(e) => {
            write_c_string(out_error, &e);
            return 2;
        }
    };
    finish(
        on_large_stack(|| {
            DocumentEngine::new()
                .extract_document(bytes, &opts)
                .map(|ex| ex.document)
        }),
        out_json,
        out_error,
    )
}

/// Extracts a document from a path or `file://` URI.
///
/// # Safety
/// `path_ptr` must be a NUL-terminated UTF-8 string; other pointers as for
/// `cadmustera_extract_bytes_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cadmustera_extract_file_json(
    path_ptr: *const c_char,
    options_json_ptr: *const c_char,
    out_json: *mut *mut c_char,
    out_error: *mut *mut c_char,
) -> i32 {
    let Some(path) = (unsafe { read_optional_str(path_ptr) }) else {
        write_c_string(out_error, "path pointer is null or invalid UTF-8");
        return 1;
    };
    let parsed = path_from_uri(&path).and_then(|p| {
        Ok((
            p,
            parse_options(unsafe { read_optional_str(options_json_ptr) }, None, None)?,
        ))
    });
    let (path, opts) = match parsed {
        Ok(v) => v,
        Err(e) => {
            write_c_string(out_error, &e);
            return 2;
        }
    };
    finish(
        on_large_stack(|| {
            DocumentEngine::new()
                .extract_file(path, &opts)
                .map(|ex| ex.document)
        }),
        out_json,
        out_error,
    )
}

/// Extracts a document (path or `file://` URI) into the directory `out_dir_ptr`:
/// `document.md`, `document.json` and `images/`. Returns
/// `{ "metadata", "assets", "warnings" }`; each asset's `storage_uri` is relative
/// to the directory. The option `tempDir` is ignored.
///
/// # Safety
/// `path_ptr` and `out_dir_ptr` must be NUL-terminated UTF-8 strings; other
/// pointers as for `cadmustera_extract_bytes_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cadmustera_extract_to_dir_json(
    path_ptr: *const c_char,
    out_dir_ptr: *const c_char,
    options_json_ptr: *const c_char,
    out_json: *mut *mut c_char,
    out_error: *mut *mut c_char,
) -> i32 {
    let (Some(path), Some(out_dir)) = (unsafe { read_optional_str(path_ptr) }, unsafe {
        read_optional_str(out_dir_ptr)
    }) else {
        write_c_string(out_error, "a path pointer is null or invalid UTF-8");
        return 1;
    };
    let options = unsafe { read_optional_str(options_json_ptr) };
    let parsed = path_from_uri(&path).and_then(|path| {
        let out_dir = path_from_uri(&out_dir)?;
        let mut opts = parse_options(options, None, Some(out_dir.clone()))?;
        opts.temp_dir = None;
        Ok((path, out_dir, opts))
    });
    let (path, out_dir, opts) = match parsed {
        Ok(v) => v,
        Err(e) => {
            write_c_string(out_error, &e);
            return 2;
        }
    };
    let result = on_large_stack(|| DocumentEngine::new().extract_to_dir(path, out_dir, &opts));
    finish(
        result.map(|doc| {
            serde_json::json!({
                "metadata": doc.metadata,
                "assets": doc.assets,
                "warnings": doc.warnings,
            })
        }),
        out_json,
        out_error,
    )
}

/// Frees a string returned by this library.
///
/// # Safety
/// `ptr` must come from this library and not have been freed already.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cadmustera_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe { drop(CString::from_raw(ptr)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_cstr_allocates_and_frees() {
        let ptr = cadmustera_capabilities_json();
        let text = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
        unsafe { cadmustera_free_string(ptr) };
        assert!(text.contains("unpdf") && text.contains("undoc"));
        assert!(text.contains("html5ever") && text.contains("extend-odf"));
    }

    #[test]
    fn decodes_file_uris_and_rejects_other_schemes() {
        assert_eq!(
            path_from_uri("file:///var/mobile/My%20Report.pdf").unwrap(),
            PathBuf::from("/var/mobile/My Report.pdf")
        );
        assert_eq!(
            path_from_uri("/plain/path").unwrap(),
            PathBuf::from("/plain/path")
        );
        assert!(path_from_uri("content://media/1").is_err());
    }

    #[test]
    fn assets_require_temp_dir() {
        assert!(parse_options(Some(r#"{"extractAssets":true}"#.into()), None, None).is_err());
        assert!(!parse_options(None, None, None).unwrap().extract_assets);
    }

    #[test]
    fn threads_are_one_unless_asked_for() {
        let threads = |json: &str| {
            parse_options(Some(json.into()), None, None)
                .unwrap()
                .threads
        };
        assert_eq!(threads("{}"), 1);
        assert_eq!(threads(r#"{"threads":0}"#), 0);
        assert_eq!(threads(r#"{"threads":4}"#), 4);
    }

    #[test]
    fn extracts_docx_images_to_temp_dir() {
        let dir = std::env::temp_dir().join(format!("cadmustera ffi {}", std::process::id()));
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/images.docx");
        let path = CString::new(fixture).unwrap();
        let options =
            CString::new(serde_json::json!({ "tempDir": dir.to_string_lossy() }).to_string())
                .unwrap();
        let (mut out, mut err) = (ptr::null_mut(), ptr::null_mut());
        let code = unsafe {
            cadmustera_extract_file_json(path.as_ptr(), options.as_ptr(), &mut out, &mut err)
        };
        assert_eq!(code, 0, "{:?}", unsafe {
            err.as_ref().map(|e| CStr::from_ptr(e))
        });
        let json: serde_json::Value =
            serde_json::from_str(unsafe { CStr::from_ptr(out) }.to_str().unwrap()).unwrap();
        unsafe { cadmustera_free_string(out) };

        let assets = json["assets"].as_array().unwrap();
        assert_eq!(assets.len(), 2);
        for a in assets {
            // Directory name has spaces: the URI is percent-encoded and decodes back.
            let uri = a["storage_uri"].as_str().unwrap();
            assert!(uri.contains("%20"), "{uri}");
            let bytes = std::fs::read(path_from_uri(uri).unwrap()).unwrap();
            assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn extracts_to_a_directory() {
        let dir = std::env::temp_dir().join(format!("cadmustera ffi dir {}", std::process::id()));
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/images.pdf");
        let path = CString::new(fixture).unwrap();
        let out_dir = CString::new(dir.to_str().unwrap()).unwrap();
        let (mut out, mut err) = (ptr::null_mut(), ptr::null_mut());
        let code = unsafe {
            cadmustera_extract_to_dir_json(
                path.as_ptr(),
                out_dir.as_ptr(),
                ptr::null(),
                &mut out,
                &mut err,
            )
        };
        assert_eq!(code, 0);
        let json: serde_json::Value =
            serde_json::from_str(unsafe { CStr::from_ptr(out) }.to_str().unwrap()).unwrap();
        unsafe { cadmustera_free_string(out) };
        assert_eq!(json["metadata"]["title"], "Fixture Report");
        let image = json["assets"][0]["storage_uri"].as_str().unwrap();
        assert!(dir.join(image).is_file());
        let md = std::fs::read_to_string(dir.join("document.md")).unwrap();
        assert!(md.contains(image), "{md}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn extraction_does_not_depend_on_the_callers_stack() {
        let code = std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(|| {
                let used = on_large_stack(|| {
                    // More than this thread has.
                    let block = std::hint::black_box([1u8; 1024 * 1024]);
                    Ok(block.iter().map(|b| usize::from(*b)).sum::<usize>())
                });
                assert_eq!(used.unwrap(), 1024 * 1024);
                let data = include_bytes!("../../../fixtures/images.pdf");
                let (mut out, mut err) = (ptr::null_mut(), ptr::null_mut());
                let code = unsafe {
                    cadmustera_extract_bytes_json(
                        data.as_ptr(),
                        data.len(),
                        ptr::null(),
                        ptr::null(),
                        &mut out,
                        &mut err,
                    )
                };
                unsafe { cadmustera_free_string(out) };
                code
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(code, 0);
    }

    #[test]
    fn a_panic_is_an_error() {
        let result: Result<(), _> = on_large_stack(|| panic!("test"));
        assert!(result.is_err());
    }
}
