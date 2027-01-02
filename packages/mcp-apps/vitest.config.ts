import { defineConfig } from "vitest/config"
import viteReact from "@vitejs/plugin-react"

export default defineConfig({
  plugins: [viteReact()],
  test: {
    // #EXP-2979: as apps/web/vitest.config.ts.
    maxWorkers: process.env.CI ? undefined : 4,
    environment: `jsdom`,
    globals: true,
    setupFiles: [`../../scripts/test/setup-page-timers.ts`],
    include: [`src/**/*.test.ts`, `src/**/*.test.tsx`],
  },
})
