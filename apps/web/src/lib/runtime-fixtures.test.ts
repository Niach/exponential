// @vitest-environment node
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, relative } from "node:path"
import { describe, expect, it } from "vitest"
import { RUNTIME_DIR, runtimeSlices, writeRuntimeSlices } from "../../../../packages/domain-contract/scripts/runtime-fixtures"

// #EXP-2422: the app ships the fixtures' RUNTIME SLICES, never a whole
// fixture (its `$comment` spec prose and replay cases were ~2 MB of every
// page's JavaScript). The fixture stays the source of truth:
// `bun run --filter @exp/domain-contract generate` rewrites the slices.

const ROOT = join(import.meta.dirname, `..`, `..`, `..`, `..`)

// Code that runs in the browser (and the server modules beside it).
const APP_DIRS = [
  `apps/web/src`,
  `packages/ui/src`,
  `packages/domain-contract/src`,
  `packages/etalk/src`,
  `packages/mcp-apps/src`,
  `packages/exponential-ui-react/src`,
]

// App modules that read a whole fixture, each with its reason.
const SPECIMEN = `a DEV specimen board: reads replay cases as sample data`
const WHOLE_FIXTURE_ALLOWED: Record<string, string> = {
  "apps/web/src/components/devices/cloud-device-specimen.tsx": SPECIMEN,
  "apps/web/src/components/devices/device-sandbox-specimen.tsx": SPECIMEN,
  "apps/web/src/lib/code-view-replay.ts": `the replay of code-view.test.ts and the bless script`,
  "packages/domain-contract/src/issue-lifecycle-cases.ts": `the replay case lists (tests only)`,
  "packages/domain-contract/src/issue-move-cases.ts": `the replay case lists (tests only)`,
  "packages/domain-contract/src/rows-kotlin.ts": `the Android row codegen (scripts/rows-kotlin.ts), never in the app`,
  "packages/domain-contract/src/rows-swift.ts": `the iOS row codegen (scripts/rows-swift.ts), never in the app`,
  "packages/domain-contract/src/rows-rust.ts": `the desktop row codegen (scripts/rows-rust.ts), never in the app`,
  "packages/domain-contract/src/results-tab.ts": `RESULTS_TAB_SPECIMEN is a case's expected rows`,
  "packages/ui/src/chat-specimens.tsx": SPECIMEN,
  "packages/ui/src/device-readiness-specimen.tsx": SPECIMEN,
  "packages/ui/src/dock-card-specimen.tsx": SPECIMEN,
  "packages/ui/src/elicitation-card-specimen.tsx": SPECIMEN,
  "packages/ui/src/feedback-specimen.tsx": SPECIMEN,
  "packages/ui/src/needs-you-specimen.tsx": SPECIMEN,
  "packages/ui/src/plan-card-specimen.tsx": SPECIMEN,
}

function sources(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === `node_modules` || entry.name === `test` || entry.name === `tests`) continue
    const path = join(dir, entry.name)
    if (entry.isDirectory()) sources(path, out)
    else if (/\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name)) out.push(path)
  }
  return out
}

describe(`fixtures-runtime (#EXP-2422)`, () => {
  it(`is the current runtime slice of every fixture`, () => {
    const expected = runtimeSlices()
    const stale: string[] = []
    for (const [name, text] of expected) {
      const path = join(RUNTIME_DIR, name)
      if (!existsSync(path) || readFileSync(path, `utf8`) !== text) stale.push(name)
    }
    const extra = readdirSync(RUNTIME_DIR).filter((name) => !expected.has(name))
    // Regenerate: bun run --filter @exp/domain-contract generate
    expect({ stale, extra }).toEqual({ stale: [], extra: [] })
  })

  // #EXP-2952: codegen-drift.test.ts runs the generator while other tests import
  // these files, so it repairs the folder without touching what is current.
  it(`a generator run corrects a stale, a missing and a surplus file, and leaves a current one alone`, () => {
    const dir = mkdtempSync(join(tmpdir(), `fixtures-runtime-`))
    try {
      const expected = runtimeSlices()
      writeRuntimeSlices(dir)
      const [stale, missing, current] = [...expected.keys()]
      writeFileSync(join(dir, stale), `{}\n`)
      rmSync(join(dir, missing))
      writeFileSync(join(dir, `surplus.json`), `{}\n`)
      const before = statSync(join(dir, current), { bigint: true })

      expect(writeRuntimeSlices(dir)).toBe(expected.size)

      const onDisk = new Map(readdirSync(dir).map((name) => [name, readFileSync(join(dir, name), `utf8`)]))
      expect(onDisk).toEqual(expected)
      const after = statSync(join(dir, current), { bigint: true })
      expect([after.ino, after.mtimeNs]).toEqual([before.ino, before.mtimeNs])
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })

  it(`is what app code imports, never a whole fixture`, () => {
    const found: string[] = []
    for (const dir of APP_DIRS) {
      for (const file of sources(join(ROOT, dir))) {
        const rel = relative(ROOT, file)
        if (rel in WHOLE_FIXTURE_ALLOWED) continue
        const code = readFileSync(file, `utf8`)
        const whole = rel.startsWith(`packages/domain-contract/`)
          ? /^(?:import|export)[^\n]*from\s*["']\.\.\/fixtures\/[^"']+\.json["']/m
          : /^(?:import|export)[^\n]*from\s*["'][^"']*domain-contract\/fixtures\/[^"']+\.json["']/m
        if (whole.test(code)) found.push(rel)
      }
    }
    expect(found).toEqual([])
  })
})
