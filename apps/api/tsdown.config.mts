import { defineConfig } from 'tsdown'

// The deployable build (doc#79 Q2): Docker runs dist/, made from the same
// sources that Node and Bun run directly. Dependencies stay external and
// are installed by `pnpm deploy --prod`.
export default defineConfig({
  entry: ['entry.js'],
  platform: 'node',
  outDir: 'dist',
  // the embedded-asset branch of src/paths.js (Bun binaries only)
  loader: { '.yml': 'asset', '.ico': 'asset' },
  // workspace packages export TypeScript source: bundle them, since Node
  // does not strip types under node_modules (doc#79 §2.6)
  deps: { alwaysBundle: [/^@hitokoto\/(sentence-store)(\/|$)/] },
  // __dirname / __filename in the CommonJS sources; every one of them is
  // one directory below apps/api, as dist/ is
  shims: true,
})
