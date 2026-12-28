// #EXP-2422: THE runtime slices of the fixtures. A fixture (`fixtures/*.json`)
// is the spec of a screen: its `$comment` prose and its replay case lists
// are read by the tests ×4, never by the app. App code imports the slice
// instead (`fixtures-runtime/<name>.json`): the same JSON without `$comment`
// / `_comment` and without the case LISTS (an array under a key named
// `cases` or ending in `Cases`), at every depth. The fixture stays the source of truth: `generate` rewrites
// every slice, and `src/runtime-fixtures.test.ts` fails on a stale one or
// on app code importing a whole fixture.

import { mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs"
import { join } from "node:path"
import { writeGenerated } from "./write-generated"

export const FIXTURES_DIR = join(import.meta.dirname, `..`, `fixtures`)
export const RUNTIME_DIR = join(import.meta.dirname, `..`, `fixtures-runtime`)

/** True for an entry the app never reads (the spec prose, the replay case
 *  lists; a `…Cases` OBJECT can hold constants and stays). */
export function specOnlyKey(key: string, value: unknown): boolean {
  if (key === `$comment` || key === `_comment`) return true
  return (key === `cases` || key.endsWith(`Cases`)) && Array.isArray(value)
}

/** A fixture without its spec-only keys, at every depth. */
export function runtimeSlice(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(runtimeSlice)
  if (value !== null && typeof value === `object`) {
    const out: Record<string, unknown> = {}
    for (const [key, child] of Object.entries(value)) {
      if (!specOnlyKey(key, child)) out[key] = runtimeSlice(child)
    }
    return out
  }
  return value
}

/** Every slice by file name, as written to disk. */
export function runtimeSlices(): Map<string, string> {
  const out = new Map<string, string>()
  for (const name of readdirSync(FIXTURES_DIR).filter((n) => n.endsWith(`.json`)).sort()) {
    const fixture = JSON.parse(readFileSync(join(FIXTURES_DIR, name), `utf8`)) as unknown
    out.set(name, `${JSON.stringify(runtimeSlice(fixture), null, 2)}\n`)
  }
  return out
}

/** Brings `dir` to exactly the current slices. A current file is never touched
 *  (#EXP-2952: other tests import them while codegen-drift runs this). */
export function writeRuntimeSlices(dir = RUNTIME_DIR): number {
  mkdirSync(dir, { recursive: true })
  const slices = runtimeSlices()
  for (const [name, text] of slices) writeGenerated(join(dir, name), text)
  for (const name of readdirSync(dir)) {
    if (!slices.has(name)) rmSync(join(dir, name), { recursive: true, force: true })
  }
  return slices.size
}

if (import.meta.main) {
  console.log(`fixtures-runtime: ${writeRuntimeSlices()} slices`)
}
