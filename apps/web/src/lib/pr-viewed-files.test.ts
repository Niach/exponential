// @vitest-environment node
import { describe, expect, it, vi } from "vitest"
import type { ForgeFile } from "@/lib/ecode/forge"

vi.mock(`@/db/connection`, () => ({ db: {} }))

import { viewedFileKey } from "@/lib/pr-viewed-files"

const file = (over: Partial<ForgeFile> = {}): ForgeFile => ({
  path: `src/a.ts`,
  previousPath: null,
  change: `modified`,
  additions: 1,
  deletions: 1,
  patch: `@@ -1 +1 @@\n-a\n+b`,
  headSha: `head-1`,
  ...over,
})
const key = (over: Partial<ForgeFile> = {}, base = `main`) => viewedFileKey(file(over), base)

// #EXP-2975 (fixtures/diff/viewed.json).
describe(`viewedFileKey`, () => {
  it(`a new commit that leaves the patch alone keeps the key`, () => {
    expect(key({ headSha: `head-2` })).toBe(key())
  })

  it(`any change to the patch or the file changes it`, () => {
    for (const over of [
      { patch: `@@ -1 +1 @@\n-a\n+c` },
      { patch: `@@ -2 +2 @@\n-a\n+b` },
      { path: `src/b.ts` },
      { change: `renamed` as const, previousPath: `src/old.ts` },
    ]) {
      expect(key(over)).not.toBe(key())
    }
  })

  it(`without the whole patch the next push or another base changes it`, () => {
    for (const patch of [null, `@@ -1 +1 @@\n-a`]) {
      expect(key({ patch })).toBe(key({ patch }))
      expect(key({ patch, headSha: `head-2` })).not.toBe(key({ patch }))
      expect(key({ patch }, `next`)).not.toBe(key({ patch }))
      expect(key({ patch, headSha: undefined })).toBeNull()
    }
  })
})
