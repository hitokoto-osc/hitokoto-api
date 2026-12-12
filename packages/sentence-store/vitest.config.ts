import { defineConfig } from 'vitest/config'

// a port of its own, so this package's tests can run next to apps/api's
process.env.HITOKOTO_TEST_FIXTURE_PORT ??= '8101'

export default defineConfig({
  test: {
    include: ['test/**/*.test.ts'],
    // serves the @hitokoto/test-fixtures bundles to the sync tests
    globalSetup: ['test/support/global-setup.ts'],
    testTimeout: 30000,
  },
})
