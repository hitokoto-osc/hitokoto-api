import path from 'node:path'

/** The fixture bundles: v1.0.0/, v1.0.1/ and bad/<name>/ (see bundle/README.md). */
export const FIXTURES_DIR = path.join(import.meta.dirname, '../bundle')

/** Absolute directory of one fixture bundle, e.g. fixtureDir('bad/truncated'). */
export const fixtureDir = (name: string) => path.join(FIXTURES_DIR, name)
