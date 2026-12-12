// Where the program keeps its files. In a `bun build --compile` binary,
// the module's directory is the build machine's source path, so runtime
// files must be located relative to the executable (or HITOKOTO_DATA_DIR)
// instead.
import path from 'node:path'
import embedded from '../embedded-assets.cjs'

declare const Bun: { main: string } | undefined

// Embedded entry points live under /$bunfs/ (POSIX) or B:/~BUN/ (Windows).
export const isCompiled =
  typeof Bun !== 'undefined' &&
  (Bun.main.startsWith('/$bunfs/') || /^[A-Za-z]:.~BUN./.test(Bun.main))

export const ROOT = isCompiled
  ? path.dirname(process.execPath)
  : path.join(import.meta.dirname, '..')
export const DATA_DIR = process.env.HITOKOTO_DATA_DIR || path.join(ROOT, 'data')

export type Asset = 'config.example.yml' | 'public/favicon.ico'

/**
 * Assets shipped with the program: embedded in a compiled binary (see
 * embedded-assets.cjs), plain files in the package elsewhere.
 */
export function asset(name: Asset): string {
  if (!isCompiled) return path.join(import.meta.dirname, '..', name)
  return embedded(name)
}

/**
 * The file a child process starts from: the common entry when the program
 * was started through it (entry.ts, a tsdown bundle), else `source`, the
 * child's own source file (`node core.ts`).
 */
export function entryFile(source: string): string {
  return process.env.HITOKOTO_ENTRY || source
}
