// #EXP-2696: THE New composer (issues and chats behind the one New button).
// Pure and locked by `fixtures/new-composer.json`, whose `$comment` holds the
// rules; replayed by desktop `domain::new_composer`, iOS ExpCore
// `NewComposer.swift` and Android `domain/NewComposer.kt`.

import fixture from "../fixtures-runtime/new-composer.json" with { type: "json" }
import { orderedAgents, type AgentRoleLike } from "./agent-settings"

export const NEW_COMPOSER = fixture

export type ComposerTabKind = `issue` | `agent` | `device`
export type ComposerFormFactor = `phone` | `wide`

export interface ComposerTab {
  /** `issue`, `agent:<id>` or `device:<id>`. */
  value: string
  kind: ComposerTabKind
  label: string
  /** A divider stands before it (the first device). */
  separatorBefore: boolean
}

export interface ComposerTabsAgent extends AgentRoleLike {
  id: string
  name: string
  sortOrder: number
}

export interface ComposerTabsDevice {
  id: string
  name: string
  online: boolean
  /** Runs coding sessions (the desktop app or the CLI daemon). */
  coding: boolean
}

export interface ComposerTabs {
  /** Every target, in order: Issue, the agents, the eligible devices. */
  tabs: ComposerTab[]
  /** The selected tab's value (never empty). */
  selected: string
  /** The selected target: Send only while `ready`. */
  state: ComposerTargetState
  /** `missing`: the line under the box. */
  notice: string | null
}

/** `loading` = its list is not in yet; `missing` = it cannot be sent to now. */
export type ComposerTargetState = `ready` | `loading` | `missing`

/** A tab value's kind and id; null = malformed. */
export function composerTarget(value: string | null | undefined): { kind: ComposerTabKind; id: string | null } | null {
  if (value === `issue`) return { kind: `issue`, id: null }
  const match = /^(agent|device):(.+)$/.exec(value ?? ``)
  return match ? { kind: match[1] as ComposerTabKind, id: match[2]! } : null
}

/** The default tab: the Assistant, else the first agent, else Issue. */
function defaultTab(tabs: ComposerTab[]): string {
  return tabs.find((tab) => tab.kind === `agent`)?.value ?? `issue`
}

/** The targets for a viewer. `picked` = the last pick, the opener's seed or
 *  the restored tab: it stays selected even when its target is gone; only
 *  nothing picked (null, malformed) = the default. */
export function composerTabs<T extends ComposerTabsAgent>(input: {
  agents: T[]
  me: string | null | undefined
  /** Every listed device; only the online coding ones are targets. */
  devices: ComposerTabsDevice[]
  picked: string | null | undefined
  /** The picked target's last known name. */
  pickedName?: string | null
  /** Absent = true. */
  agentsLoaded?: boolean
  devicesLoaded?: boolean
}): ComposerTabs {
  const { copy } = fixture
  const agents = orderedAgents(input.agents, input.me).map(
    (agent): ComposerTab => ({ value: `agent:${agent.id}`, kind: `agent`, label: agent.name, separatorBefore: false })
  )
  const devices = input.devices
    .filter((device) => device.online && device.coding)
    .map((device): ComposerTab => ({ value: `device:${device.id}`, kind: `device`, label: device.name, separatorBefore: false }))
  const target = composerTarget(input.picked)
  const own = target?.kind === `agent` ? agents : target?.kind === `device` ? devices : null
  let state: ComposerTargetState = `ready`
  let notice: string | null = null
  if (target && own && !own.some((tab) => tab.value === input.picked)) {
    const agent = target.kind === `agent`
    const listed = agent ? undefined : input.devices.find((device) => device.id === target.id)
    const name = listed?.name || input.pickedName || null
    own.push({
      value: input.picked!,
      kind: target.kind,
      label: name ?? (agent ? copy.agent : copy.device),
      separatorBefore: false,
    })
    state = (agent ? input.agentsLoaded : input.devicesLoaded) === false ? `loading` : `missing`
    if (state === `missing`) {
      const template = !name
        ? agent
          ? copy.agentUnavailable
          : copy.deviceUnavailable
        : !listed
          ? copy.unavailable
          : listed.online
            ? copy.deviceNoAgent
            : copy.deviceOffline
      notice = template.replace(`{name}`, () => name ?? ``)
    }
  }
  if (devices[0]) devices[0].separatorBefore = true
  const tabs = [{ value: `issue`, kind: `issue`, label: copy.issue, separatorBefore: false } as ComposerTab, ...agents, ...devices]
  return { tabs, selected: target ? input.picked! : defaultTab(tabs), state, notice }
}

/** One place of the top row (#EXP-2974). */
export interface ComposerPlace {
  /** What it stands for; null = the device picker while no device is picked. */
  value: string | null
  kind: ComposerTabKind
  label: string
  separatorBefore: boolean
  /** The recipient: the selected look, and the tick in its menu. */
  selected: boolean
  /** null = a tab: a press selects `value`. Else a picker: a press only
   *  opens the menu of these values. */
  menu: string[] | null
}

export interface ComposerRow {
  /** The three fixed places instead of one tab per target. */
  grouped: boolean
  places: ComposerPlace[]
}

/** The top row over `composerTabs`. `fits` = every tab, at its natural
 *  width, fits the row's room (unmeasured = true). Never changes `selected`. */
export function composerRow(input: {
  tabs: ComposerTab[]
  selected: string
  /** `composerTabs`' state (absent = ready): a target that is not ready is
   *  no row of its menu. */
  state?: ComposerTargetState
  formFactor: ComposerFormFactor
  fits: boolean
}): ComposerRow {
  const { tabs, selected } = input
  const flat = tabs.length <= 1 || (input.fits && tabs.length <= fixture.tabs.maxVisible[input.formFactor])
  if (flat) {
    return { grouped: false, places: tabs.map((tab) => ({ ...tab, selected: tab.value === selected, menu: null })) }
  }
  const places = ([`issue`, `agent`, `device`] as const).flatMap((kind): ComposerPlace[] => {
    const own = tabs.filter((tab) => tab.kind === kind)
    if (own.length === 0) return []
    const current = own.find((tab) => tab.value === selected)
    // An unpicked device place names no machine; an agent place, the default.
    const shown = current ?? (kind === `device` ? undefined : own[0])
    return [
      {
        value: shown?.value ?? null,
        kind,
        label: shown?.label ?? fixture.copy.device,
        separatorBefore: false,
        selected: current !== undefined,
        menu: kind === `issue` ? null : own.filter((tab) => tab !== current || (input.state ?? `ready`) === `ready`).map((tab) => tab.value),
      },
    ]
  })
  return { grouped: true, places }
}

export type ComposerFieldMode = `pick` | `read`
export interface ComposerField {
  id: string
  mode: ComposerFieldMode
}
export interface ComposerBottomRow {
  fields: ComposerField[]
  /** The primary action at the far right, after `+`. */
  action: `create` | `send`
}

/** The bottom row under the text for the selected tab. */
export function composerBottomRow(input: {
  kind: ComposerTabKind
  /** agent: the Assistant (its device and account are its own). */
  assistant?: boolean
  /** agent: its definition pins a model. */
  pinsModel?: boolean
}): ComposerBottomRow {
  const row = fixture.bottomRow
  switch (input.kind) {
    case `issue`:
      return { fields: row.issue.map((id) => ({ id, mode: `pick` })), action: `create` }
    case `device`:
      return { fields: row.device.map((id) => ({ id, mode: `pick` })), action: `send` }
    case `agent`:
      return {
        fields: row.agent.map((id) => ({
          id,
          mode: id === `model` && input.pinsModel !== true ? `pick` : `read`,
        })),
        action: `send`,
      }
  }
}

/** The team filter's state: every team (`all`) or the picked ids. */
export type TeamFilter = `all` | string[]

/** A pick in the team filter. */
export function teamFilterPick(current: TeamFilter, pick: string, teamIds: readonly string[]): TeamFilter {
  if (pick === fixture.teamFilter.allValue) return `all`
  if (!teamIds.includes(pick)) return current
  if (current === `all`) return [pick]
  const next = current.includes(pick) ? current.filter((id) => id !== pick) : [...current, pick]
  const ordered = teamIds.filter((id) => next.includes(id))
  return ordered.length === 0 || ordered.length === teamIds.length ? `all` : ordered
}

/** #EXP-2782: the team filter shows only where it changes something: the
 *  issue tab and a device tab (a plain chat), with more than one team. The
 *  Assistant and a team agent have no team scope. */
export function teamFilterShown(input: { kind: ComposerTabKind; teamCount: number }): boolean {
  return input.kind !== `agent` && input.teamCount > 1
}

/** The filter's trigger label. */
export function teamFilterLabel(current: TeamFilter, teams: readonly { id: string; name: string }[]): string {
  if (current === `all`) return fixture.copy.allTeams
  const names = teams.filter((team) => current.includes(team.id)).map((team) => team.name)
  if (names.length === 1) return names[0]!
  return fixture.copy.teamsCount.replace(`{count}`, String(names.length))
}

export type ComposerDismiss = `escape` | `close` | `outside` | `discard` | `sent`
export interface ComposerDismissResult {
  /** The draft row survives. */
  keep: boolean
  /** The "Draft saved · Reopen" toast shows. */
  toast: boolean
}

/** What closing the composer does to its draft. */
export function composerDismiss(input: { how: ComposerDismiss; hasContent: boolean }): ComposerDismissResult {
  if (input.how === `discard` || input.how === `sent`) return { keep: false, toast: false }
  return { keep: input.hasContent, toast: input.hasContent }
}

/** The draft has content: text, a title, a chip, a file (picks alone never). */
export function composerHasContent(draft: {
  text: string
  title?: string | null
  attachmentIds?: readonly string[] | null
}): boolean {
  return (
    draft.text.trim().length > 0 ||
    (draft.title ?? ``).trim().length > 0 ||
    (draft.attachmentIds?.length ?? 0) > 0
  )
}

export type ComposerPresentation = `fullscreen` | `sheet` | `floating` | `expanded` | `inline`

/** How the composer stands (plan v4): a phone docks it as a sheet, the
 *  Issue tab alone full screen; md+ the home page hosts it inline, every
 *  other opener floats it. */
export function composerPresentation(
  formFactor: ComposerFormFactor,
  expanded: boolean,
  host: `dialog` | `home`,
  kind: ComposerTabKind
): ComposerPresentation {
  if (formFactor === `phone`) return kind === `issue` ? `fullscreen` : `sheet`
  if (expanded) return `expanded`
  return host === `home` ? `inline` : `floating`
}
