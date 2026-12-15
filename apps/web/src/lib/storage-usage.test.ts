import { describe, expect, it } from "vitest"
import {
  nextStorageWarning,
  storageBreakdownBytes,
  storagePartsLine,
  storageWarningLevel,
  storageWarningText,
  type StorageBreakdown,
} from "./storage-usage"

// #EXP-2785: the team hit its 10.5 GB limit with no warning, and the 412
// named no part (backup bundles were 4.4 of 10.7 GB).
const MB = 1024 * 1024
const incident: StorageBreakdown = {
  attachmentsBytes: 3712 * MB,
  ciLogsBytes: 983 * MB,
  repos: [
    { repositoryId: `r1`, fullName: `exponential/exponential`, packBytes: 1200 * MB, bundleBytes: 3391 * MB, bundles: 5 },
    { repositoryId: `r2`, fullName: `exponential/arc-os`, packBytes: 432 * MB, bundleBytes: 894 * MB, bundles: 5 },
    { repositoryId: `r3`, fullName: `exponential/empty`, packBytes: 0, bundleBytes: 0, bundles: 0 },
  ],
}

describe(`storageWarningLevel`, () => {
  it(`warns at 80 % and 95 %, never past 95 (100 is the refusal's)`, () => {
    expect(storageWarningLevel(0, 500)).toBe(0)
    expect(storageWarningLevel(399, 500)).toBe(0)
    expect(storageWarningLevel(400, 500)).toBe(80)
    expect(storageWarningLevel(474, 500)).toBe(80)
    expect(storageWarningLevel(475, 500)).toBe(95)
    expect(storageWarningLevel(600, 500)).toBe(95)
  })

  it(`an unlimited or empty budget never warns`, () => {
    expect(storageWarningLevel(10_000, Infinity)).toBe(0)
    expect(storageWarningLevel(10, 0)).toBe(0)
  })
})

describe(`nextStorageWarning`, () => {
  it(`a crossing up warns once; the same level is no news`, () => {
    expect(nextStorageWarning(0, 80)).toEqual({ store: 80, notify: true })
    expect(nextStorageWarning(80, 95)).toEqual({ store: 95, notify: true })
    expect(nextStorageWarning(95, 100)).toEqual({ store: 100, notify: true })
    expect(nextStorageWarning(95, 95)).toEqual({ store: 95, notify: false })
  })

  it(`falling back (files deleted, more budget) lowers quietly, so the next crossing warns again`, () => {
    expect(nextStorageWarning(95, 0)).toEqual({ store: 0, notify: false })
    expect(nextStorageWarning(100, 80)).toEqual({ store: 80, notify: false })
    expect(nextStorageWarning(0, 80).notify).toBe(true)
  })
})

describe(`storagePartsLine`, () => {
  it(`names the parts biggest first, repos split into backup bundles and packs`, () => {
    expect(storageBreakdownBytes(incident)).toBe((3712 + 983 + 1200 + 3391 + 432 + 894) * MB)
    expect(storagePartsLine(incident)).toBe(
      `repositories 5.8 GB (backup bundles 4.2 GB, packs 1.6 GB; biggest exponential/exponential 4.5 GB, exponential/arc-os 1.3 GB), attachments 3.6 GB, CI logs 983 MB`
    )
  })

  it(`leaves empty parts out`, () => {
    expect(storagePartsLine({ attachmentsBytes: 5 * MB, ciLogsBytes: 0, repos: [] })).toBe(`attachments 5 MB`)
    expect(storagePartsLine({ attachmentsBytes: 0, ciLogsBytes: 0, repos: [] })).toBe(``)
    expect(
      storagePartsLine({ attachmentsBytes: 0, ciLogsBytes: 2 * MB, repos: [{ repositoryId: `r`, fullName: `t/app`, packBytes: 3 * MB, bundleBytes: 0, bundles: 0 }] })
    ).toBe(`repositories 3 MB (packs 3 MB; biggest t/app 3 MB), CI logs 2 MB`)
  })
})

describe(`storageWarningText`, () => {
  it(`a warning says the share, the parts and what happens at the limit`, () => {
    const text = storageWarningText({ teamName: `Exponential`, level: 80, usedMb: 8700, limitMb: 10_752, storage: incident })
    expect(text.title).toBe(`Exponential uses 80% of its storage (8.5 GB of 10.5 GB)`)
    expect(text.body).toBe(
      `Biggest parts: ${storagePartsLine(incident)}. At the limit, uploads, git pushes and CI logs are refused. An owner frees space in Settings → Storage.`
    )
  })

  it(`the refusal says it is refused`, () => {
    const text = storageWarningText({ teamName: `Exponential`, level: 100, usedMb: 10_752, limitMb: 10_752, storage: incident })
    expect(text.title).toBe(`Exponential reached its storage limit (10.5 GB of 10.5 GB): uploads, pushes and CI logs are refused`)
    expect(text.body).not.toContain(`At the limit`)
  })
})
