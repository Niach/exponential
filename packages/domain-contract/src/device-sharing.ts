// #EXP-2305: a device's teams ×4 (Sessions, CI, Members' Assistants) — TS
// reference of fixtures/device-sharing.json (its `$comment` is the spec).

import fixture from "../fixtures/device-sharing.json" with { type: "json" }
import { runnerUnsupported, RUNNER_SETTINGS_COPY } from "./ci-run"
import { scopeDeviceLabel, type ScopeTeam } from "./scope-picker"

export const DEVICE_TEAMS_COPY = fixture.copy
export const DEVICE_TEAMS_TEST_IDS = fixture.testIds

export type DeviceTeamsSection = `hidden` | `noTeams` | `rows`
export type DeviceTeamsRowId = `sessions` | `ci` | `assistants`

/** Which state the Teams section of a device's settings renders. */
export function deviceTeamsSection(input: { mine: boolean; teams: number }): DeviceTeamsSection {
  if (!input.mine) return `hidden`
  return input.teams > 0 ? `rows` : `noTeams`
}

export interface DeviceTeamsRow {
  id: DeviceTeamsRowId
  disabled: boolean
  /** Replaces the row's description while disabled. */
  description?: string
  /** `assistants`: the team ids it may pick (the others list every team). */
  options?: string[]
}

/** The pickers' team order: name (case-insensitive), then id. */
export function deviceTeamOrder<T extends { id: string; name: string }>(teams: readonly T[]): T[] {
  return [...teams].sort((a, b) => {
    const x = a.name.toLowerCase()
    const y = b.name.toLowerCase()
    if (x !== y) return x < y ? -1 : 1
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0
  })
}

/** The section's rows, in order. `assistantsDisabled` = member-space
 *  `optInRow`'s detail when disabled, else null. */
export function deviceTeamRows(input: {
  kind: string | null | undefined
  platform: string | null | undefined
  sharedTeamIds: readonly string[]
  assistantsDisabled: string | null
  /** The viewer's team ids (sidebar order); default = sharedTeamIds as is. */
  teamIds?: readonly string[]
}): DeviceTeamsRow[] {
  const rows: DeviceTeamsRow[] = [{ id: `sessions`, disabled: false }]
  rows.push(
    runnerUnsupported(input.kind, input.platform)
      ? { id: `ci`, disabled: true, description: RUNNER_SETTINGS_COPY.notice.unsupported.title }
      : { id: `ci`, disabled: false }
  )
  const shared = new Set(input.sharedTeamIds)
  const options = input.teamIds ? input.teamIds.filter((id) => shared.has(id)) : [...input.sharedTeamIds]
  if (options.length > 0) {
    rows.push(
      input.assistantsDisabled
        ? { id: `assistants`, disabled: true, description: input.assistantsDisabled, options }
        : { id: `assistants`, disabled: false, options }
    )
  }
  return rows
}

export type DeviceTeamsConfirm = { kind: `share`; team: string } | { kind: `unshare`; team: string } | { kind: `optIn` }

/** What a picker change asks before its write, in order (removal first). */
export function deviceTeamsConfirm(input: {
  row: DeviceTeamsRowId
  prev: readonly string[]
  next: readonly string[]
  sharedTeamIds: readonly string[]
  sandbox: boolean
  teams: readonly ScopeTeam[]
}): DeviceTeamsConfirm[] {
  const added = input.next.filter((id) => !input.prev.includes(id))
  const removed = input.prev.filter((id) => !input.next.includes(id))
  const asks: DeviceTeamsConfirm[] = []
  if (input.row === `sessions`) {
    if (removed.length > 0) {
      asks.push({ kind: `unshare`, team: scopeDeviceLabel({ teams: input.teams, teamIds: removed }) })
    }
    if (added.length > 0 && input.sharedTeamIds.length === 0 && !input.sandbox) {
      const first = input.teams.find((team) => added.includes(team.id))
      asks.push({ kind: `share`, team: first?.name ?? `` })
    }
  } else if (input.row === `assistants` && added.length > 0) {
    asks.push({ kind: `optIn` })
  }
  return asks
}

/** Whether a session may start on a device, and sandboxed. */
export function devicePickup(input: { owner: boolean; teamId: string; sharedTeamIds: readonly string[] }): { allowed: boolean; sandboxed: boolean } {
  if (input.owner) return { allowed: true, sandboxed: false }
  return input.sharedTeamIds.includes(input.teamId) ? { allowed: true, sandboxed: true } : { allowed: false, sandboxed: false }
}

/** Whether a device runs team `teamId`'s CI and eCode jobs. */
export function runnerServes(input: { runnerTeamIds: readonly string[]; teamId: string }): boolean {
  return input.runnerTeamIds.includes(input.teamId)
}
