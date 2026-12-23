// Run by `npm pack` and `npm publish`: the package is useless without its native libraries.
const fs = require('node:fs');
const path = require('node:path');

const root = path.join(__dirname, '..');
const missing = [
  ...['arm64-v8a', 'armeabi-v7a', 'x86_64', 'x86'].map(
    (abi) => `android/src/main/jniLibs/${abi}/libcadmustera_ffi.so`,
  ),
  'android/src/main/cpp/include/cadmustera.h',
  'ios/libs/Cadmustera.xcframework/Info.plist',
].filter((file) => !fs.existsSync(path.join(root, file)));

if (missing.length > 0) {
  console.error(`Missing:\n  ${missing.join('\n  ')}\nRun: npm run build:android && npm run build:ios`);
  process.exit(1);
}
