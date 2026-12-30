// EXP-1490: who sees and calls which app tool. Pure and byte-locked by
// `fixtures/access.json` (its `$comment` is the spec): the grant model of
// `mcp_sign_ins`, the member × app policy and the access rule.

import fixture from "../fixtures/access.json" with { type: "json" }
import type { ToolAccess } from "./exposes"

export const GRANT_KINDS = fixture.grantKinds as readonly GrantKind[]
export const GRANT_ACCESS = fixture.grantAccess as readonly GrantAccess[]
export const POLICY_LEVELS = fixture.levels as readonly Level[]

export type GrantKind = `builtin` | `apps`
/** The consent page's Read only | Full. */
export type GrantAccess = `read` | `full`
export type Level = `none` | `read` | `write`

/** The `mcp_sign_ins` columns this contract reads. */
export interface Grant {
  kind: GrantKind
  allTeams: boolean
  teamIds: readonly string[]
  boardIds: readonly string[]
  allApps: boolean
  appIds: readonly string[]
  access: GrantAccess
}

const RANK: Record<Level, number> = { none: 0, read: 1, write: 2 }

function lower(a: Level, b: Level): Level {
  return RANK[a] <= RANK[b] ? a : b
}

/** A grant's access as a level (`full` = `write`). */
export function grantLevel(access: GrantAccess): Level {
  return access === `full` ? `write` : `read`
}

/** Every reason a grant row is malformed (empty = valid). */
export function grantErrors(grant: Grant): string[] {
  const errors: string[] = []
  if (!GRANT_KINDS.includes(grant.kind)) errors.push(`kind`)
  if (!GRANT_ACCESS.includes(grant.access)) errors.push(`access`)
  if (grant.kind === `apps`) {
    if (grant.allTeams || grant.teamIds.length !== 1) errors.push(`team`)
    if (grant.boardIds.length > 0) errors.push(`boards`)
    if (grant.allApps === grant.appIds.length > 0) errors.push(`apps`)
  } else if (grant.kind === `builtin`) {
    if (grant.allApps || grant.appIds.length > 0) errors.push(`apps`)
    if (grant.access !== `full`) errors.push(`access`)
  }
  return errors
}

/** #FEED-242: what decides a member's level without a row: the app's
 *  default (`apps.default_access`) and whether the member is exempt from
 *  it (the app's creator or a team owner). */
export interface PolicyContext {
  default?: Level | null
  exempt?: boolean
}

/** The member's policy for an app (the Settings › MCP Access table): the
 *  row, else `write` for an exempt member, else the app's default (no
 *  context = `write`). */
export function memberPolicy(row: Level | null | undefined, context: PolicyContext = {}): Level {
  if (row) return row
  if (context.exempt) return `write`
  return context.default ?? `write`
}

export interface AccessInput {
  grant: Grant
  /** The app's id and team. */
  appId: string
  teamId: string
  /** The app is trashed. */
  appDeleted: boolean
  /** The caller's role in the app's team, null = not a member. */
  role: string | null
  /** The caller's policy row for this app, null = none. */
  policy: Level | null
}

/** Effective access to one app = grant ∩ the member's policy; `none` for
 *  an app the grant does not cover, a trashed app, a non-member or a
 *  malformed grant. */
export function effectiveAccess(input: AccessInput): Level {
  const { grant } = input
  if (grant.kind !== `apps` || grantErrors(grant).length > 0) return `none`
  if (input.role === null || input.appDeleted) return `none`
  if (grant.teamIds[0] !== input.teamId) return `none`
  if (!grant.allApps && !grant.appIds.includes(input.appId)) return `none`
  return lower(grantLevel(grant.access), memberPolicy(input.policy))
}

/** May a caller with `level` see (and call) a tool of `access`? A read
 *  token never sees a write tool. */
export function toolVisible(level: Level, access: ToolAccess): boolean {
  return RANK[level] >= RANK[access]
}

export interface AssistantScopeInput {
  /** The member's hidden personal team (the Assistant's own conversation). */
  personalTeamId: string
  /** The teams the member belongs to now, in their order. */
  memberTeamIds: readonly string[]
  /** The composer's Teams pick on the conversation root; null = every team. */
  pickedTeamIds: readonly string[] | null
}

/** The personal (own) team, then the picked teams ∩ the member's (null = all). */
function pickedScope(input: AssistantScopeInput): string[] {
  const picked = input.pickedTeamIds === null ? null : new Set(input.pickedTeamIds)
  const teams = input.memberTeamIds.filter((id) => picked === null || picked.has(id))
  return [...new Set([input.personalTeamId, ...teams])]
}

/** #EXP-1720: the teams an Assistant tree may touch this turn: the
 *  personal team, then the picked teams ∩ the member's (null = all).
 *  #FEED-397: a pick that leaves none of the member's teams (`[]`, the
 *  personal team alone, teams they left) = every team, never the personal
 *  team only. */
export function assistantScope(input: AssistantScopeInput): string[] {
  const teams = pickedScope(input)
  return teams.length > 1 || input.pickedTeamIds === null ? teams : pickedScope({ ...input, pickedTeamIds: null })
}

/** #EXP-2027: what a tree's ROOT is: the Assistant's conversation, a team
 *  agent's tree, or a plain chat (no acting agent, or the Assistant's). */
export type TreeRootKind = `assistant` | `agent` | `chat`

export interface TreeScopeInput {
  root: TreeRootKind
  /** The root's own team (the Assistant's: the personal team). */
  ownTeamId: string
  /** The teams the member belongs to now, in their order. */
  memberTeamIds: readonly string[]
  /** The root's stored Teams pick (`sessions.scope_team_ids`). */
  pickedTeamIds: readonly string[] | null
}

/** #EXP-2027 (access.json `treeScope`): the teams a tree may touch: the
 *  Assistant's = `assistantScope` (null or none left = all); a team agent's = its own
 *  team; a chat's = its own team, then its pick ∩ the member's (null =
 *  none picked). */
export function treeScope(input: TreeScopeInput): string[] {
  if (input.root === `agent`) return [input.ownTeamId]
  const scope = { personalTeamId: input.ownTeamId, memberTeamIds: input.memberTeamIds }
  if (input.root === `chat`) return pickedScope({ ...scope, pickedTeamIds: input.pickedTeamIds ?? [] })
  return assistantScope({ ...scope, pickedTeamIds: input.pickedTeamIds })
}

export interface ActingSessionInput {
  /** The session the request's key is bound to (`users.mintPersonalApiKey`
   *  `sessionId`); null = an unbound credential. */
  keySessionId: string | null
  /** The request's `X-Exp-Session-Id`, parsed; null = absent. */
  headerSessionId: string | null
  /** Whether the session the request would speak for (the bound one, else
   *  the header's) resolves as the caller's own. */
  resolves: boolean
}

export type ActingSessionVerdict = { speaksFor: string | null } | { refused: `mismatch` | `unknown` }

/** #EXP-2028 (access.json `actingSession`): the session a request speaks
 *  for. A bound key speaks for its session with or without the header (one
 *  naming another session is refused, a bound session that no longer
 *  resolves too); an unbound credential speaks for the header's session when
 *  it resolves, else for none. */
export function actingSession(input: ActingSessionInput): ActingSessionVerdict {
  if (input.keySessionId !== null) {
    if (input.headerSessionId !== null && input.headerSessionId !== input.keySessionId) return { refused: `mismatch` }
    return input.resolves ? { speaksFor: input.keySessionId } : { refused: `unknown` }
  }
  return { speaksFor: input.headerSessionId !== null && input.resolves ? input.headerSessionId : null }
}

/** #EXP-2107 + #EXP-2586: what a session of another tree does to its
 *  member's own Assistant conversation (the personal team). */
export type OwnAssistantOp = `message` | `answer` | `stop` | `read` | `watch` | `start`

export interface OwnAssistantInput {
  /** What the CALLER's tree is. */
  root: TreeRootKind
  /** The request is the caller tree's own member's (never a shared device's host). */
  sameMember: boolean
  op: OwnAssistantOp
  /** A team agent's tree: its agent is owned by that member. */
  agentOwnedByMember: boolean
  /** A team agent's tree: its team is in the Assistant's scope. */
  agentTeamInScope: boolean
}

/** `answerInOwn` = refused with copy agentToAssistant (answer in your own conversation). */
export type OwnAssistantVerdict = `allow` | `refuse` | `answerInOwn`

/** #EXP-2107 / #EXP-2586 (access.json `ownAssistant`): a plain chat
 *  addresses its member's Assistant (never starts there); a team agent's
 *  tree only MESSAGES it, when the agent is that member's and its team is in
 *  the Assistant's scope; anything else from an agent tree hears where to
 *  answer instead. */
export function ownAssistant(input: OwnAssistantInput): OwnAssistantVerdict {
  if (!input.sameMember || input.op === `start`) return `refuse`
  if (input.root === `chat`) return `allow`
  if (input.root !== `agent`) return `refuse`
  return input.op === `message` && input.agentOwnedByMember && input.agentTeamInScope ? `allow` : `answerInOwn`
}

/** #EXP-2586: the keys of a plain message (text, files, a seal, its mentions). */
const MESSAGE_KEYS = new Set([`sessionId`, `text`, `attachmentIds`, `wakeOn`, `seal`, `sealedName`, `mentionUserIds`, `refIssueIds`])

/** What a send to a session asks of it (`sessions_send` input): a
 *  `message`, or more (an answer, a forward, a pick, a resume: `answer`). */
export function ownAssistantSendOp(input: Record<string, unknown>): `message` | `answer` {
  return Object.entries(input).some(([key, value]) => value !== undefined && !MESSAGE_KEYS.has(key)) ? `answer` : `message`
}
