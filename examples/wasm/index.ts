// Browser usage of @novastera-oss/wasm-cadmustera, inside a Web Worker.
import { extractDocument, extractStream } from '../../bindings/javascript/src/index';

export async function extractWithImages(file: File) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const result = await extractDocument(bytes, { filename: file.name, maxPages: 100 });
  const images = result.document.assets.map((a: any) => ({
    id: a.id,
    mime: a.mime_type,
    bytes: result.assetBytes(a.id),
  }));
  result.free();
  return { document: result.document, images };
}

export async function streamProgress(file: File, onProgress: (done: number, total: number) => void) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  await extractStream(bytes, (e) => {
    if (e.event === 'container_completed') onProgress(e.data.number, e.data.total);
  });
}
