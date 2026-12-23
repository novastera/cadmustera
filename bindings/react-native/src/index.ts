import NativeRnCadmustera from './NativeRnCadmustera';

export interface ExtractOptions {
  maxPages?: number;
  extractAssets?: boolean;
  extractTables?: boolean;
  /**
   * Most CPU cores to use for a PDF; 0 for all. The default, 1, is the easiest on the
   * battery and leaves the other cores to the app.
   */
  threads?: number;
}

export interface ExtractDocumentOptions extends ExtractOptions {
  /**
   * Directory for the images, as a path or `file://` URI. Without it images are
   * not extracted, and `extractAssets: true` is an error. Each asset's
   * `storage_uri` is a `file://` URI usable by `<Image source={{ uri }} />`.
   */
  tempDir?: string;
}

export interface ExportSummary {
  metadata: Record<string, any>;
  /** `storage_uri` is relative to the output directory. */
  assets: Array<Record<string, any>>;
  warnings?: Array<{ code: string; message: string; page?: number }>;
}

/** `code` of the error a rejected call throws. */
export type ExtractErrorCode =
  | 'invalid_argument'
  | 'invalid_options'
  | 'extraction_failed'
  | 'serialization_failed';

// `fileUri` is a path or `file://` URI. Copy Android `content://` URIs to a file
// first (expo-document-picker does this by default). Files written are never
// deleted by the engine: the app owns them. Calls run one after the other, off the JS
// and UI threads.

/**
 * Writes `document.md`, `document.json` and `images/` into `outDir`. Prefer this
 * for large documents: only a summary crosses the bridge.
 */
export async function extractToDirectory(
  fileUri: string,
  outDir: string,
  options: ExtractOptions = {},
): Promise<ExportSummary> {
  return JSON.parse(
    await NativeRnCadmustera.extractToDirectory(fileUri, outDir, JSON.stringify(options)),
  );
}

/** Returns the whole document AST (see docs/document-ast.md). */
export async function extractDocument(
  fileUri: string,
  options: ExtractDocumentOptions = {},
): Promise<Record<string, any>> {
  return JSON.parse(await NativeRnCadmustera.extractDocument(fileUri, JSON.stringify(options)));
}
