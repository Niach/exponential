import { defineConfig } from "vitest/config"

export default defineConfig({
  test: {
    // #EXP-2979: as apps/web/vitest.config.ts.
    maxWorkers: process.env.CI ? undefined : 4,
    environment: `node`,
    globals: true,
    include: [`src/**/*.test.ts`],
  },
})
