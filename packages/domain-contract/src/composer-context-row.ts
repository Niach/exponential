// #EXP-2668: the composer's CONTEXT ROW under the card (team · device ·
// account). Pure and locked by `fixtures/composer-context-row.json`, whose
// `$comment` holds the rules; replayed by desktop `domain::composer_context_row`,
// iOS ExpCore `ComposerContextRow.swift` and Android `domain/ComposerContextRow.kt`.

import fixture from "../fixtures-runtime/composer-context-row.json" with { type: "json" }

export const COMPOSER_CONTEXT_ROW = fixture

export type ContextRowStart = `teams` | `team-read` | null
export type ContextRowDevice = `pick` | `move` | `read`
/** #EXP-2746: null = no account value (a phone's `local` agent has no login). */
export type ContextRowAccount = `pick` | `switch` | `read` | null

export interface ContextRowInput {
  surface: `launch` | `session` | `agent`
  /** launch: composer-home.json `agentRow`'s pick. */
  recipient?: `temporary` | `assistant` | `agent`
  /** The viewer is in several teams. */
  multiTeam?: boolean
  /** session / agent: composer-menu.json's `assistant` condition (the
   *  viewer's Assistant or a plain chat of theirs: the teams pick). */
  teamsPick?: boolean
  /** session: an app editor's composer. */
  editor?: boolean
  /** session: the session (an editor: its root) is live. */
  live?: boolean
  canSteer?: boolean
  deviceOnline?: boolean
  /** #EXP-2746: the picked (launch) or session device is a phone running
   *  its `local` agent: no login, so no account value. */
  local?: boolean
}

export interface ContextRow {
  start: ContextRowStart
  device: ContextRowDevice
  account: ContextRowAccount
}

export function contextRow(input: ContextRowInput): ContextRow {
  const row = baseContextRow(input)
  return input.local === true ? { ...row, account: null } : row
}

function baseContextRow(input: ContextRowInput): ContextRow {
  const multi = input.multiTeam === true
  const steer = input.canSteer === true && input.deviceOnline === true
  if (input.surface === `launch`) {
    switch (input.recipient ?? `temporary`) {
      case `temporary`:
        return { start: multi ? `teams` : null, device: `pick`, account: `pick` }
      case `assistant`:
        return { start: multi ? `teams` : null, device: `read`, account: `read` }
      case `agent`:
        return { start: `team-read`, device: `read`, account: `read` }
    }
  }
  // #EXP-2763: an existing chat never picks teams (only a NEW chat does).
  const start: ContextRowStart = null
  if (input.surface === `agent`) return { start, device: `read`, account: steer ? `switch` : `read` }
  if (input.editor === true) {
    return input.live === true ? { start, device: `read`, account: `switch` } : { start, device: `pick`, account: `pick` }
  }
  const live = input.live === true && steer
  return { start, device: live ? `move` : `read`, account: live ? `switch` : `read` }
}
