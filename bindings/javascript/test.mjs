// Runs the built package on real files: `npm run build && npm test`.
import assert from 'node:assert';
import { readFile } from 'node:fs/promises';
import { initSync } from './pkg/cadmustera_wasm.js';
import { extractDocument, extractMarkdown, extractStream } from './dist/index.js';

// Browsers fetch the module; Node cannot fetch files.
initSync({ module: await readFile(new URL('./pkg/cadmustera_wasm_bg.wasm', import.meta.url)) });
const fixture = (name) => readFile(new URL(`../../fixtures/${name}`, import.meta.url));

assert.match(await extractMarkdown(await fixture('edge.pptx'), 'edge.pptx'), /^# Plan\n\n- outer\n {2}- inner\n/);

const result = await extractDocument(await fixture('images.pdf'), { filename: 'images.pdf' });
const [image] = result.document.assets;
assert.strictEqual(result.assetBytes(image.id).length, image.size_bytes);
result.free();

const events = [];
await extractStream(await fixture('edge.docx'), (e) => void events.push(e.event), { filename: 'edge.docx' });
assert.strictEqual(events[0], 'started');
assert.strictEqual(events.at(-1), 'completed');
console.log('ok');
