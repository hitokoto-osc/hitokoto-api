import { configDefaults, defineConfig } from 'vitest/config'

// `pnpm test`: offline tests. `pnpm test:upstream` (vitest.upstream.config.mjs):
// smoke tests against real upstream services.
export const shared = {
  // starts the fixture server and the core process the black-box tests use
  globalSetup: ['test/support/global-setup.mjs'],
  setupFiles: ['test/support/setup.mjs'],
  testTimeout: 30000,
  hookTimeout: 60000,
}

export default defineConfig({
  test: {
    ...shared,
    include: ['test/**/*.test.mjs'],
    exclude: [...configDefaults.exclude, 'test/upstream/**'],
  },
})
