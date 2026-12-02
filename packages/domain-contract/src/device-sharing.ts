// #EXP-2305: the Sharing section of a device's settings ×4 — TS reference of
// fixtures/device-sharing.json (its `$comment` is the spec).

import fixture from "../fixtures/device-sharing.json" with { type: "json" }

export const DEVICE_SHARING_COPY = fixture.copy
export const DEVICE_SHARING_TEST_IDS = fixture.testIds

export type SharingSection = `hidden` | `noTeams` | `teams`
export type ShareConfirm = `share` | `unshare` | `none`

/** Which state the Sharing section of a device's settings renders (any
 *  kind: #EXP-2309 made the desktop app shareable). */
export function sharingSection(input: { mine: boolean; kind?: string | null; teams: number }): SharingSection {
  if (!input.mine) return `hidden`
  return input.teams > 0 ? `teams` : `noTeams`
}

/** The team switches' order: name (case-insensitive), then id. */
export function sharingTeamOrder<T extends { id: string; name: string }>(teams: readonly T[]): T[] {
  return [...teams].sort((a, b) => {
    const x = a.name.toLowerCase()
    const y = b.name.toLowerCase()
    if (x !== y) return x < y ? -1 : 1
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0
  })
}

/** The confirm a team switch asks before its write. */
export function shareConfirm(input: { sharedTeamIds: readonly string[] | null | undefined; sandbox: boolean | null | undefined; shared: boolean }): ShareConfirm {
  if (!input.shared) return `unshare`
  return (input.sharedTeamIds?.length ?? 0) === 0 && !input.sandbox ? `share` : `none`
}
