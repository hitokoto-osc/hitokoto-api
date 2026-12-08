// The paths of the assets embedded in a `bun build --compile` binary
// (bun --loader .yml:file --loader .ico:file): requiring them returns their
// embedded paths. CommonJS on purpose: the requires must stay conditional,
// and only run in a binary (src/paths.ts).
module.exports = function embedded(name) {
  switch (name) {
    case 'config.example.yml':
      return require('../config.example.yml')
    case 'public/favicon.ico':
      return require('../public/favicon.ico')
  }
  throw new Error('unknown asset: ' + name)
}
