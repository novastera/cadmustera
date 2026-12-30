# @novastera-oss/rn-cadmustera

[Cadmustera](../../README.md) for React Native and Expo: reads PDF, Office, HTML, and OpenDocument files on the device, and returns Markdown, a structured document, and the images. No network, no AI model.

Provided by [Novastera](https://novastera.com), as part of its open-source ecosystem.

A TurboModule for iOS and Android. It needs the New Architecture, and with Expo a development or release build: Expo Go can't load native modules.

## Install

```bash
npx expo install @novastera-oss/rn-cadmustera   # Expo
npm install @novastera-oss/rn-cadmustera        # bare React Native, then `pod install`
```

No config plugin and no permissions are needed. The Rust libraries are in the package.

## Use

```ts
import { extractDocument, extractToDirectory } from '@novastera-oss/rn-cadmustera';

// Writes document.md, document.json and images/. Best for large documents:
// only a summary reaches JavaScript.
const { metadata, assets, warnings } = await extractToDirectory(fileUri, outDir, { maxPages: 100 });

// The whole document as an object (docs/document-ast.md), images written to `tempDir`.
const document = await extractDocument(fileUri, { tempDir });
```

- Files and directories are paths or `file://` URIs. Copy Android `content://` URIs to a file first; `expo-document-picker` does this by default.
- Work runs off the JS and UI threads, one document at a time. For large PDFs, `threads: 2` is faster.
- The app owns the files that are written, and deletes them.
- A rejected call has a `code`: `invalid_argument`, `invalid_options`, `extraction_failed` (unreadable, encrypted, over a limit), or `serialization_failed`.

## How it is built

```text
src/                         TypeScript API and the codegen spec
ios/RnCadmustera.mm          -> ios/libs/Cadmustera.xcframework
android/.../*.kt             -> src/main/cpp/rn-cadmustera.cpp (JNI) -> src/main/jniLibs/<abi>/libcadmustera_ffi.so
```

Both sides call the C ABI in [`crates/cadmustera-ffi`](../../crates/cadmustera-ffi). The Rust libraries are not in git. Build them with:

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios \
  aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
cargo install cargo-ndk

npm install
npm run build:ios       # needs Xcode
npm run build:android   # needs NDK 27.1.12297006, or ANDROID_NDK_HOME
```

These use the `dist` profile, which is for publishing and slow to build. While working, add `-- --profile release`, and for Android `--abi arm64-v8a`. `npm pack` and `npm publish` stop if a library is missing.

## Test

`example/` is an Expo app that extracts files from [`fixtures/`](../../fixtures). `e2e/` drives its release build on a simulator and an emulator, with [e2e](https://e2e.com). No AI model or key is needed.

```bash
npm run build:ios -- --profile release
npm run build:android -- --profile release --abi arm64-v8a

cd example
npm run prebuild        # generates ios/ and android/, and installs pods
npm run build:ios
npm run build:android   # needs ANDROID_HOME; ABI=x86_64 on an Intel machine
cd ..

npx e2e doctor
npm run test:e2e        # or test:e2e:ios, test:e2e:android
```

The devices are "iPhone 18 Pro" and the emulator "Pixel_10_Pro"; set `E2E_IOS_DEVICE` or `E2E_ANDROID_DEVICE` for others. After a change in Rust, repeat all but the prebuild. After a change in `example/App.tsx`, repeat the two app builds.

## About Novastera

Cadmustera is built and maintained by [Novastera](https://novastera.com), the CRM/ERP platform, and is the document extraction foundation of its desktop, web, and mobile applications. Learn more: [novastera.com/resources](https://novastera.com/resources).

## License

Apache 2.0 ([LICENSE](LICENSE))
