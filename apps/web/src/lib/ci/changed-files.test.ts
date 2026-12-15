import { describe, expect, it } from "vitest"
import { CHANGED_FILES_ENV, CHANGED_FILES_MAX_BYTES, changedFilesEnv, changedPaths, readWithin } from "@/lib/ci/changed-files"

describe(`#EXP-2787 a run's changed paths for its jobs`, () => {
  it(`lists each path and a rename's source once, sorted`, () => {
    expect(
      changedPaths([
        { path: `b/x.rs`, previousPath: null },
        { path: `a/new.rs`, previousPath: `c/old.rs` },
        { path: `b/x.rs`, previousPath: null },
      ])
    ).toEqual([`a/new.rs`, `b/x.rs`, `c/old.rs`])
  })

  it(`is one newline-separated env var; empty = known and nothing changed; null or too big = unset`, () => {
    expect(changedFilesEnv([`a`, `b/c`])).toEqual({ [CHANGED_FILES_ENV]: `a\nb/c` })
    expect(changedFilesEnv([])).toEqual({ [CHANGED_FILES_ENV]: `` })
    expect(changedFilesEnv(null)).toEqual({})
    const many = Array.from({ length: 2000 }, (_, i) => `apps/desktop/crates/some-crate/src/file-${i}.rs`)
    expect(many.join(`\n`).length).toBeGreaterThan(CHANGED_FILES_MAX_BYTES)
    expect(changedFilesEnv(many)).toEqual({})
  })

  it(`a slow or failing read is unknown, never an error`, async () => {
    expect(await readWithin(async () => [`a`])).toEqual([`a`])
    expect(await readWithin(() => Promise.reject(new Error(`no device`)))).toBeNull()
    expect(await readWithin(() => new Promise<string[]>(() => {}), 10)).toBeNull()
  })
})
