# @novastera-oss/rn-cadmustera

React Native (New Architecture) bindings over the C ABI in `crates/cadmustera-ffi`.

**Status: the C ABI and the TypeScript side exist; the native module does not yet.** The Kotlin/JNI and Objective-C++ classes that implement `src/NativeDocumentEngine.ts` still have to be written. On a background thread (extraction blocks), they need to:

- call `cadmustera_extract_to_dir_json` for `extractToDirectory`, and `cadmustera_extract_file_json` for `extractDocument`
- reject the promise with `out_error` when the return code is not 0
- release both returned strings with `cadmustera_free_string`

Build the libraries with `cargo build --profile dist -p cadmustera-ffi --target <target>`; see [android](android/README.md) and [ios](ios/README.md) for the targets. The header is `crates/cadmustera-ffi/include/cadmustera.h`.
