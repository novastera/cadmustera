# iOS TurboModule Integration

Links `libcadmustera_ffi.a` (XCFramework for `aarch64-apple-ios` and `aarch64-apple-ios-sim` / `x86_64-apple-ios`) with the Objective-C++ TurboModule adapter.

Parsing runs on a background dispatch queue so the JavaScript thread is never blocked.
