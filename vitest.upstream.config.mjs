import { defineConfig } from 'vitest/config'
import { shared } from './vitest.config.mjs'

// Smoke tests that call real upstream services (NetEase Cloud Music).
// Not part of `pnpm test`: they need the internet and may flake.
export default defineConfig({
  test: { ...shared, include: ['test/upstream/**/*.test.mjs'] },
})
