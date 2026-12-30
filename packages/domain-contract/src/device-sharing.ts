// #EXP-2305: a device's teams ×4 (Sessions, CI, Members' Assistants), each
// one multiple genUI Select. TS reference of fixtures/device-sharing.json
// (its `$comment` is the spec).

import fixture from "../fixtures-runtime/device-sharing.json"
import memberSpace from "../fixtures-runtime/member-space.json"
import { clipText } from "./settings-dialog"
import { runnerUnsupported, RUNNER_SETTINGS_COPY } from "./ci-run"

export const DEVICE_TEAMS_COPY = fixture.copy
export const DEVICE_TEAMS_TEST_IDS = fixture.testIds

export type DeviceTeamsSection = `hidden` | `noTeams` | `rows`
export type DeviceTeamsRowId = `sessions` | `ci` | `assistants`

export interface DeviceTeam {
  id: string
  name: string
  /** The team's picture url; null / missing = initials. */
  image?: string | null
}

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
  /** `assistants`: the team ids it may pick (the others offer every team). */
  options?: string[]
}

/** A row's label and (enabled) description. */
export function deviceTeamsRowCopy(id: DeviceTeamsRowId): { label: string; description: string } {
  if (id === `assistants`) return { label: memberSpace.copy.optIn, description: DEVICE_TEAMS_COPY.assistants.description }
  return DEVICE_TEAMS_COPY[id]
}

/** The section's rows, in order. `assistantsDisabled` = member-space
 *  `optInRow`'s detail when disabled, else null. */
export function deviceTeamRows(input: {
  kind: string | null | undefined
  platform: string | null | undefined
  sharedTeamIds: readonly string[]
  /** The CI set: an unsupported device keeps its row while it holds one. */
  runnerTeamIds?: readonly string[]
  assistantsDisabled: string | null
  /** The viewer's team ids (their order); default = sharedTeamIds as is. */
  teamIds?: readonly string[]
}): DeviceTeamsRow[] {
  const rows: DeviceTeamsRow[] = [{ id: `sessions`, disabled: false }]
  // phone-runner.json: a phone runs no CI and hosts no member spaces.
  if (input.kind === `phone`) return rows
  rows.push(
    runnerUnsupported(input.kind, input.platform) && (input.runnerTeamIds ?? []).length === 0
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

export interface DeviceTeamsSelectProps {
  triggerVariant: `button`
  name: DeviceTeamsRowId
  label: string
  title: string
  placeholder: string
  multiple: true
  value: string
  countLabel: string
  options: { label: string; value: string; image: string }[]
  presets?: { label: string }[]
  disabled?: true
}

/** The row's genUI Select node props (`selectCases`). `options` = the team
 *  ids it offers (default: every team). */
export function deviceTeamsSelect(input: {
  row: DeviceTeamsRowId
  teams: readonly DeviceTeam[]
  teamIds: readonly string[]
  options?: readonly string[]
  disabled: boolean
}): DeviceTeamsSelectProps {
  const offered = input.options ? input.teams.filter((team) => input.options!.includes(team.id)) : [...input.teams]
  const picked = new Set(input.teamIds)
  const label = deviceTeamsRowCopy(input.row).label
  return {
    triggerVariant: `button`,
    name: input.row,
    label,
    title: label,
    placeholder: DEVICE_TEAMS_COPY.none,
    multiple: true,
    value: offered.filter((team) => picked.has(team.id)).map((team) => team.id).join(`,`),
    countLabel: deviceTeamsNames(offered.filter((team) => picked.has(team.id)).map((team) => team.name)),
    options: offered.map((team) => ({ label: team.name, value: team.id, image: team.image ?? `` })),
    ...(offered.length > 1 ? { presets: [{ label: DEVICE_TEAMS_COPY.all }] } : {}),
    ...(input.disabled ? { disabled: true as const } : {}),
  }
}

/** The Select's `change {value}` as the row's new set, in option order. */
export function deviceTeamsChange(input: { teams: readonly DeviceTeam[]; value: string | readonly string[] }): string[] {
  const raw = typeof input.value === `string` ? input.value.split(`,`) : input.value
  const picked = new Set(raw.map((id) => id.trim()).filter(Boolean))
  return input.teams.filter((team) => picked.has(team.id)).map((team) => team.id)
}

/** Several picked teams by name (`namesCases`): every name while they fit
 *  `namesMax`, else the first and the number of the others. */
export function deviceTeamsNames(names: readonly string[]): string {
  if (names.length < 2) return names[0] ?? ``
  const all = names.join(`, `)
  if ([...all].length <= fixture.namesMax) return all
  const rest = ` +${names.length - 1}`
  return `${clipText(names[0]!, fixture.namesMax - rest.length)}${rest}`
}

/** What the trigger reads for a set: No teams, a name, All teams, the names. */
export function deviceTeamsLabel(input: { teams: readonly DeviceTeam[]; teamIds: readonly string[] }): string {
  const picked = deviceTeamsChange({ teams: input.teams, value: input.teamIds })
  if (picked.length === 0) return DEVICE_TEAMS_COPY.none
  if (picked.length > 1 && picked.length === input.teams.length) return DEVICE_TEAMS_COPY.all
  return deviceTeamsNames(input.teams.filter((team) => picked.includes(team.id)).map((team) => team.name))
}

export type DeviceTeamsConfirm = { kind: `share`; team: string } | { kind: `unshare`; team: string } | { kind: `optIn` }

/** What a picker change asks before its write, in order (removal first). */
export function deviceTeamsConfirm(input: {
  row: DeviceTeamsRowId
  prev: readonly string[]
  next: readonly string[]
  sharedTeamIds: readonly string[]
  sandbox: boolean
  teams: readonly DeviceTeam[]
}): DeviceTeamsConfirm[] {
  const added = input.next.filter((id) => !input.prev.includes(id))
  const removed = input.prev.filter((id) => !input.next.includes(id))
  const asks: DeviceTeamsConfirm[] = []
  if (input.row === `sessions`) {
    if (removed.length > 0) asks.push({ kind: `unshare`, team: deviceTeamsLabel({ teams: input.teams, teamIds: removed }) })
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
export function devicePickup(input: { owner: boolean; teamId: string; sharedTeamIds: readonly string[] }): {
  allowed: boolean
  sandboxed: boolean
} {
  if (input.owner) return { allowed: true, sandboxed: false }
  return input.sharedTeamIds.includes(input.teamId) ? { allowed: true, sandboxed: true } : { allowed: false, sandboxed: false }
}

/** Whether a device runs team `teamId`'s CI and eCode jobs. */
export function runnerServes(input: { runnerTeamIds: readonly string[]; teamId: string }): boolean {
  return input.runnerTeamIds.includes(input.teamId)
}
