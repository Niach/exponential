// #EXP-1456: where an inbox row (and its push) opens ×4. An issue row opens
// its issue; an issue-less row naming a session opens that session (an
// agent's question or plan, a mention, a wall); #EXP-1534: an `agent_signed_out`
// row opens its device's settings; `sessionTarget` is the
// session entity ref's rule; #VAPP-356: an app's own notification opens the
// app on its screen. fixtures/inbox-route.json; mirrors: desktop
// `domain::inbox_route`, iOS `InboxRoute.swift`, Android `domain/InboxRoute.kt`.

import fixture from "../fixtures-runtime/inbox-route.json" with { type: "json" }
import { DOCK_ICONS } from "./dock"
import type { NeedsYouRow } from "./needs-you"

export interface InboxRouteRow {
  type: string
  issueId: string | null
  sessionId: string | null
  /** #EXP-1534: the devices row an `agent_signed_out` row is about. */
  deviceId?: string | null
  /** #VAPP-356: the app an app's own notification is from, its screen
   *  (null = the app's home) and that screen's params. */
  appId?: string | null
  appScreen?: string | null
  appParams?: Readonly<Record<string, string>> | null
}

/** #VAPP-356: an app on one of its screens (null = its home). */
export interface AppTarget {
  appId: string
  screen: string | null
  params: Record<string, string>
}

export type InboxRowTarget =
  | { kind: `issue`; issueId: string; face: `results` | null }
  | { kind: `session`; sessionId: string }
  | { kind: `device`; deviceId: string }
  | ({ kind: `app` } & AppTarget)
  | { kind: `none` }

/** The issue-less types an inbox lists. */
const SESSION_ROW_TYPES = new Set([`agent_message`, `session_blocked`])

export function inboxRowTarget(row: InboxRouteRow): InboxRowTarget {
  if (row.issueId) {
    return {
      kind: `issue`,
      issueId: row.issueId,
      face: row.type === `agent_message` ? `results` : null,
    }
  }
  if (SESSION_ROW_TYPES.has(row.type) && row.sessionId) {
    return { kind: `session`, sessionId: row.sessionId }
  }
  if (row.type === `agent_signed_out` && row.deviceId) {
    return { kind: `device`, deviceId: row.deviceId }
  }
  if (row.type === `agent_message` && row.appId) {
    return { kind: `app`, appId: row.appId, screen: row.appScreen || null, params: { ...row.appParams } }
  }
  return { kind: `none` }
}

const PUSH_APP_KEYS = { appId: `appId`, screen: `appScreen`, params: `appParams` } as const

/** #VAPP-356: what an app's push carries in its data. */
export function appPushData(target: AppTarget): Record<string, string> {
  return {
    [PUSH_APP_KEYS.appId]: target.appId,
    ...(target.screen ? { [PUSH_APP_KEYS.screen]: target.screen } : {}),
    ...(Object.keys(target.params).length ? { [PUSH_APP_KEYS.params]: JSON.stringify(target.params) } : {}),
  }
}

/** #VAPP-356: the app screen a tapped push opens; null = no app's push. */
export function pushAppTarget(data: Readonly<Record<string, string>>): AppTarget | null {
  const appId = data[PUSH_APP_KEYS.appId]
  if (!appId || data.issueId || data.sessionId) return null
  const params: Record<string, string> = {}
  try {
    const parsed: unknown = JSON.parse(data[PUSH_APP_KEYS.params] ?? `{}`)
    if (parsed && typeof parsed === `object` && !Array.isArray(parsed)) for (const [name, value] of Object.entries(parsed)) if (typeof value === `string`) params[name] = value
  } catch {
    // Malformed = no params: the screen still opens.
  }
  return { appId, screen: data[PUSH_APP_KEYS.screen] || null, params }
}

/** #EXP-1987: whether team `teamId`'s inbox (null = every team) lists a row,
 *  its badge and Mark all read alike. `row.teamId` = the row's own team, else
 *  its issue's board's team (null = unknown); `teamIds` = the synced teams
 *  rows (never a personal team). `agent_signed_out` and a session row of a
 *  team the viewer does not sync (the Assistant's chat in the personal team)
 *  list in every team. fixtures/inbox-route.json `listCases`. */
export function inboxRowListed(
  row: { type: string; teamId: string | null; issueId: string | null },
  teamId: string | null,
  teamIds: readonly string[]
): boolean {
  if (row.issueId) return row.teamId !== null && (teamId === null || row.teamId === teamId)
  if (row.type === `agent_signed_out`) return true
  if (!SESSION_ROW_TYPES.has(row.type)) return false
  if (teamId === null) return true
  return row.teamId === teamId || row.teamId === null || !teamIds.includes(row.teamId)
}

export type SessionTarget =
  | { kind: `agent`; agentId: string }
  | { kind: `chat`; chatId: string; sessionId: string | null }
  | { kind: `session`; sessionId: string }

/** Where a session opens (S-3): the viewer's own agent conversation root =
 *  the agent's page, a chat's root or child = the chat, anything else
 *  under an agent = the session itself. `agentId` + `userId` are the root's.
 *  #EXP-1990: a team agent's group chat (`groupChat`: the root is its
 *  agent's `agents.groupChatId`) is every member's chat with it. */
export function sessionTarget(
  session: { id: string; rootId: string | null; agentId: string | null; userId: string | null; groupChat?: boolean },
  viewerId: string | null
): SessionTarget {
  const rootId = session.rootId ?? session.id
  if (session.agentId) {
    return rootId === session.id && (session.userId === viewerId || session.groupChat === true)
      ? { kind: `agent`, agentId: session.agentId }
      : { kind: `session`, sessionId: session.id }
  }
  return { kind: `chat`, chatId: rootId, sessionId: rootId === session.id ? null : session.id }
}

/** #EXP-2974: the waiting questions and plans over the notifications. */
export const INBOX_NEEDS_YOU = fixture.needsYou

export interface InboxNeedsYouRow {
  messageId: string
  icon: string
  label: string
  title: string
  age: string
}

/** The section over the notifications of team `teamId`'s inbox (null = every
 *  team): the newest waiting rows and how many wait in all, null = none.
 *  `rows` = THE needs-you fold's, newest first; a row's `teamId` null = the
 *  Assistant's, listed in every team. */
export function inboxNeedsYou(
  rows: readonly (Pick<NeedsYouRow, `messageId` | `kind` | `title` | `chat` | `age`> & { teamId: string | null })[],
  teamId: string | null
): { count: number; rows: InboxNeedsYouRow[] } | null {
  const listed = rows.filter((row) => teamId === null || row.teamId === null || row.teamId === teamId)
  if (listed.length === 0) return null
  const { copy, max } = INBOX_NEEDS_YOU
  return {
    count: listed.length,
    rows: listed.slice(0, max).map((row) => ({
      messageId: row.messageId,
      icon: row.kind === `plan` ? DOCK_ICONS.plan : DOCK_ICONS.question,
      label: [row.kind === `plan` ? copy.plan : copy.question, row.chat.trim()].filter(Boolean).join(copy.separator),
      title: row.title,
      age: row.age,
    })),
  }
}
