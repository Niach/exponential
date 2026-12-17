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
  /** In the row, in order. */
  visible: ComposerTab[]
  /** In the `···` menu, in order. */
  overflow: ComposerTab[]
  /** The selected tab's value (never empty). */
  selected: string
}

/** The default tab: the Assistant, else the first agent, else Issue. */
function defaultTab(tabs: ComposerTab[]): string {
  return tabs.find((tab) => tab.kind === `agent`)?.value ?? `issue`
}

/** The top row for a viewer. `picked` = the last pick or the opener's seed
 *  (null/unknown = the default). */
export function composerTabs<T extends ComposerTabsAgent>(input: {
  agents: T[]
  me: string | null | undefined
  devices: ComposerTabsDevice[]
  picked: string | null | undefined
  formFactor: ComposerFormFactor
}): ComposerTabs {
  const issue: ComposerTab = { value: `issue`, kind: `issue`, label: fixture.copy.issue, separatorBefore: false }
  const agents = orderedAgents(input.agents, input.me).map(
    (agent): ComposerTab => ({ value: `agent:${agent.id}`, kind: `agent`, label: agent.name, separatorBefore: false })
  )
  const devices = input.devices
    .filter((device) => device.online && device.coding)
    .map((device, index): ComposerTab => ({
      value: `device:${device.id}`,
      kind: `device`,
      label: device.name,
      separatorBefore: index === 0,
    }))
  const all = [issue, ...agents, ...devices]
  const selected = input.picked && all.some((tab) => tab.value === input.picked) ? input.picked : defaultTab(all)
  const limit = fixture.tabs.maxVisible[input.formFactor]
  if (all.length <= limit) return { visible: all, overflow: [], selected }
  const visible = all.slice(0, limit)
  // The selected tab is never hidden: it takes the last visible place.
  if (!visible.some((tab) => tab.value === selected)) {
    visible[limit - 1] = all.find((tab) => tab.value === selected)!
  }
  const shown = new Set(visible.map((tab) => tab.value))
  // A divider only before the first device the row actually shows.
  let seenDevice = false
  const fixed = visible.map((tab) => {
    const first = tab.kind === `device` && !seenDevice
    if (tab.kind === `device`) seenDevice = true
    return { ...tab, separatorBefore: first }
  })
  const overflow = all.filter((tab) => !shown.has(tab.value)).map((tab) => ({ ...tab, separatorBefore: false }))
  return { visible: fixed, overflow, selected }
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
