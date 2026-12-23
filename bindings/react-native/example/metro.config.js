const path = require('node:path');
const { getDefaultConfig } = require('expo/metro-config');
const pkg = require('../package.json');

const library = path.resolve(__dirname, '..');
const fixtures = path.resolve(library, '../../fixtures');

const config = getDefaultConfig(__dirname);
config.watchFolders = [...new Set([...(config.watchFolders ?? []), library, fixtures])];
config.resolver.assetExts = [...new Set([...config.resolver.assetExts, 'pdf', 'docx'])];

// Use the library's source, so that a change needs no build.
config.resolver.resolveRequest = (context, moduleName, platform) =>
  moduleName === pkg.name
    ? { type: 'sourceFile', filePath: path.join(library, 'src/index.ts') }
    : context.resolveRequest(context, moduleName, platform);

module.exports = config;
