# @novastera-oss/wasm-cadmustera

[Cadmustera](https://github.com/novastera/cadmustera) for the browser: reads PDF, Office, HTML, and OpenDocument files, and returns Markdown, a structured document, and the images. Files stay in the browser: no server, no AI model.

Provided by [Novastera](https://novastera.com), as part of its open-source ecosystem.

## Install

```bash
npm install @novastera-oss/wasm-cadmustera
```

It is an ES module that loads its `.wasm` file with `new URL(…, import.meta.url)`, which Vite and webpack 5 understand.

## Use

Extraction is synchronous and keeps a core busy, so run it in a Web Worker:

```ts
// worker.ts
import { extractDocument, extractMarkdown, extractStream } from '@novastera-oss/wasm-cadmustera';

self.onmessage = async ({ data: file }: MessageEvent<File>) => {
  const bytes = new Uint8Array(await file.arrayBuffer());
  self.postMessage(await extractMarkdown(bytes, file.name));
};
```

- `extractDocument(bytes, options)` returns the [document](https://github.com/novastera/cadmustera/blob/main/docs/document-ast.md) and the bytes of its images. Call `free()` when they are copied out.
- `extractStream(bytes, onEvent, options)` calls back for each element and image as it is read. Return `false` to stop.
- Options: `filename`, `maxPages`, `maxInputBytes`, `extractAssets`, `extractTables`.
- If an error mentions `unreachable`, the WebAssembly instance is broken: start a new worker.

## Build

```bash
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-pack
npm install && npm run build && npm test
```

## License

Apache 2.0 ([LICENSE](LICENSE))
