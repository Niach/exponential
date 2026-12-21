import { defineConfig } from "vitest/config"
import viteReact from "@vitejs/plugin-react"
import viteTsConfigPaths from "vite-tsconfig-paths"
import { changelogDefine } from "./scripts/lib/changelog-define"
import { releaseDefine } from "./scripts/lib/release-define"

export default defineConfig({
  plugins: [
    viteTsConfigPaths({
      projects: [`./tsconfig.json`],
    }),
    viteReact(),
  ],
  define: { ...changelogDefine(), ...releaseDefine({}) },
  test: {
    environment: `jsdom`,
    globals: true,
    setupFiles: [`./src/test/setup-storage.ts`],
    exclude: [`tests/e2e/**`],
    // #EXP-2829: the real-DB suites (`*.real-db.test.ts`, the `migrations`
    // job's "Real-DB tests") wait on a shared Postgres, and on a loaded runner
    // a whole job of them crossed vitest's 5 s default together. They get 30 s
    // in their own project; unit tests keep the 5 s default that catches a hang.
    // `include` lives in the projects only: `extends: true` concatenates arrays.
    projects: [
      {
        extends: true,
        test: {
          name: `unit`,
          // `scripts/` is in here for the one-off backfills: they touch prod data
          // once, from a laptop, with nobody watching the guards but the person
          // running them, so their rules belong under CI like everything else.
          include: [`src/**/*.test.ts`, `src/**/*.test.tsx`, `scripts/**/*.test.ts`],
          exclude: [`**/*.real-db.test.ts`],
        },
      },
      {
        extends: true,
        test: {
          name: `real-db`,
          include: [`src/**/*.real-db.test.ts`, `scripts/**/*.real-db.test.ts`],
          testTimeout: 30_000,
          hookTimeout: 30_000,
        },
      },
    ],
  },
})
