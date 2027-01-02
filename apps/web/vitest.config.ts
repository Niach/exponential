import { defineConfig } from "vitest/config"
import { BaseSequencer } from "vitest/node"
import viteReact from "@vitejs/plugin-react"
import viteTsConfigPaths from "vite-tsconfig-paths"
import { changelogDefine } from "./scripts/lib/changelog-define"
import { releaseDefine } from "./scripts/lib/release-define"

// #EXP-2979: an agent session runs the full suite on the light lane, where few
// such jobs run at once; a run of some files is free.
const FULL_SUITE_FILES = 200
class FullSuiteOnALane extends BaseSequencer {
  async sort(files: Parameters<BaseSequencer["sort"]>[0]) {
    const { CI, EXP_LANE, EXP_MCP_SESSION_ID } = process.env
    if (EXP_MCP_SESSION_ID && !CI && !EXP_LANE && files.length > FULL_SUITE_FILES) {
      throw new Error(
        `${files.length} test files outside a lane. Name the files you need, or run the full suite as \`scripts/lanes/lane.sh light <owner> -- <command>\` (#EXP-2979).`
      )
    }
    return super.sort(files)
  }
}

export default defineConfig({
  plugins: [
    viteTsConfigPaths({
      projects: [`./tsconfig.json`],
    }),
    viteReact(),
  ],
  define: { ...changelogDefine(), ...releaseDefine({}) },
  test: {
    // #EXP-2979: vitest starts a worker per core (31 on mint, ~0.5 GiB each),
    // and every agent session there shares one memory limit. CI is unchanged;
    // `--maxWorkers` still wins, because the projects below say 0 ("the root's"):
    // vitest doesn't hand that flag to a project that inherits a number.
    maxWorkers: process.env.CI ? undefined : 4,
    sequence: { sequencer: FullSuiteOnALane },
    environment: `jsdom`,
    globals: true,
    setupFiles: [`./src/test/setup-storage.ts`, `../../scripts/test/setup-page-timers.ts`],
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
          maxWorkers: 0,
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
          maxWorkers: 0,
          include: [`src/**/*.real-db.test.ts`, `scripts/**/*.real-db.test.ts`],
          testTimeout: 30_000,
          hookTimeout: 30_000,
        },
      },
    ],
  },
})
