import { defineConfig } from 'vitest/config'

// Each oracle file talks to one harness process, and the PostgreSQL histories
// are slow, so give the files room.
export default defineConfig({
  test: { testTimeout: 600_000, hookTimeout: 600_000 },
})
