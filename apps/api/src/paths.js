// Where the program keeps its files. In a `bun build --compile` binary,
// __dirname is the build machine's source path, so runtime files must be
// located relative to the executable (or HITOKOTO_DATA_DIR) instead.
const path = require('path')

// Embedded entry points live under /$bunfs/ (POSIX) or B:/~BUN/ (Windows).
const isCompiled =
  typeof Bun !== 'undefined' &&
  // eslint-disable-next-line no-undef
  (Bun.main.startsWith('/$bunfs/') || /^[A-Za-z]:.~BUN./.test(Bun.main))

const ROOT = isCompiled
  ? path.dirname(process.execPath)
  : path.join(__dirname, '..')
const DATA_DIR = process.env.HITOKOTO_DATA_DIR || path.join(ROOT, 'data')

// Assets shipped with the program. In a compiled binary they are embedded
// (bun --loader .yml:file --loader .ico:file) and these requires return
// their embedded paths; elsewhere they are plain files in the repository.
function asset(name) {
  if (!isCompiled) return path.join(__dirname, '..', name)
  switch (name) {
    case 'config.example.yml':
      return require('../config.example.yml')
    case 'public/favicon.ico':
      return require('../public/favicon.ico')
  }
  throw new Error('unknown asset: ' + name)
}

/**
 * The file a child process starts from: the common entry when the program
 * was started through it (entry.js, a tsdown bundle), else `source`, the
 * child's own source file (`node core.js`).
 */
function entryFile(source) {
  return process.env.HITOKOTO_ENTRY || source
}

module.exports = { isCompiled, ROOT, DATA_DIR, asset, entryFile }
