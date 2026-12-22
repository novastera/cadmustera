export interface ExtractOptions {
  filename?: string;
  maxPages?: number;
  maxInputBytes?: number;
  extractAssets?: boolean;
  extractTables?: boolean;
}

export interface ExtractionResult {
  /** The document AST (see docs/document-ast.md). */
  document: Record<string, any>;
  /** Original bytes of an asset listed in `document.assets`, or undefined. */
  assetBytes(assetId: string): Uint8Array | undefined;
  /** Releases asset bytes held in WASM memory. Call once assets are copied out. */
  free(): void;
}

/** One extraction event; see docs/streaming.md for the ordering guarantees. */
export interface DocumentEvent {
  event:
    | 'started'
    | 'container_started'
    | 'element'
    | 'table'
    | 'asset'
    | 'warning'
    | 'container_completed'
    | 'completed';
  data?: any;
}

// Run these inside a Web Worker: extraction is synchronous and CPU-bound. One worker uses
// one core. For several documents, start several workers, each taking the next document
// when it is done; `navigator.hardwareConcurrency` says how many cores there are, and each
// worker needs memory of its own.
// If an error mentions `unreachable`, the WASM instance trapped: recreate the worker.

async function wasm() {
  // Built with `npm run build:wasm`.
  const mod = await import('../pkg/cadmustera_wasm.js' as string);
  if (typeof mod.default === 'function') {
    await mod.default();
  }
  return mod;
}

/** Extracts the whole document. Call `free()` when done with the assets. */
export async function extractDocument(
  bytes: Uint8Array,
  options: ExtractOptions = {},
): Promise<ExtractionResult> {
  const handle = (await wasm()).extract_document(bytes, options.filename ?? null, JSON.stringify(options));
  return {
    document: JSON.parse(handle.json()),
    assetBytes: (id) => handle.asset_bytes(id),
    free: () => handle.free(),
  };
}

/**
 * Streams events in document order. `assetBytes` is set for `asset` events.
 * Return `false` from `onEvent` to stop early.
 */
export async function extractStream(
  bytes: Uint8Array,
  onEvent: (event: DocumentEvent, assetBytes?: Uint8Array) => boolean | void,
  options: ExtractOptions = {},
): Promise<void> {
  (await wasm()).extract_stream(
    bytes,
    options.filename ?? null,
    JSON.stringify(options),
    (json: string, assetBytes?: Uint8Array) => onEvent(JSON.parse(json), assetBytes),
  );
}

/** Extracts and converts to Markdown. Images appear as `asset://<id>` links. */
export async function extractMarkdown(bytes: Uint8Array, filename?: string): Promise<string> {
  return (await wasm()).extract_markdown(bytes, filename ?? null);
}
