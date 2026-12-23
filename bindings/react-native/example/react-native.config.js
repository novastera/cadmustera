const path = require('node:path');
const pkg = require('../package.json');

// The library is the workspace root, not in node_modules: tell autolinking where it is.
module.exports = {
  dependencies: {
    [pkg.name]: { root: path.join(__dirname, '..') },
  },
};
