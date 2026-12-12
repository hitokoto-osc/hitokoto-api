import { defineConfig } from 'vitest/config'

export default defineConfig({
  test: {
    include: ['test/**/*.test.mjs'],
    // starts the core process the black-box tests talk to
    globalSetup: ['test/support/global-setup.mjs'],
    setupFiles: ['test/support/setup.mjs'],
    testTimeout: 30000,
    hookTimeout: 60000,
  },
})
