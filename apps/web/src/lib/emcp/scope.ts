import {
  and,
  eq,
  gt,
  inArray,
  isNull,
  or,
  type Column,
  type SQL,
} from "drizzle-orm"
import { fill, rules as eagentRules } from "@exp/eagent/copy"
import type { TreeRootKind } from "@exp/emcp/access"
import { db } from "@/db/connection"
import { mcpSignIns, oauthAccessTokens, oauthRefreshTokens, boards } from "@/db/schema"
import { boardVisible } from "@/lib/board-visibility"
import { getUserTeamIds } from "@/lib/auth/membership"
import { hashOAuthToken } from "@/lib/auth/oauth-token-hash"

// What an /api/mcp request may touch. Session-cookie and UNSCOPED personal
// `expu_` api-key requests are the user's own credentials and get `full`
// access; an OAuth access token (a human MCP client like Claude) is confined
// to the teams/boards its consent grant selected, and so is a SCOPED personal
// key (FEED-76: the same selection, stored at mint in `apikeys.metadata`). A
// token whose sign-in has no row (mcp_sign_ins) gets NOTHING — the holder
// must re-run the consent flow. The scope is enforced in the MCP tool layer;
// neither OAuth tokens nor scoped keys are accepted anywhere else (see
// resolveSession), so the tool layer is the complete surface.
/** `session` (#EXP-2027): a chat's or the Assistant's tree clamp. */
export type McpAccessOrigin = `oauth` | `apiKey` | `agent` | `session`

export interface McpAccess {
  full: boolean
  /** Which credential confined this access — picks the denial wording.
   *  Absent on full access and on test literals (= the OAuth wording). */
  origin?: McpAccessOrigin
  /** Whole-team grants — includes boards created later. */
  fullTeamIds: ReadonlySet<string>
  /** Individually granted boards. */
  grantedBoardIds: ReadonlySet<string>
  /**
   * Teams reachable at all: fully granted ones plus the hosts of
   * individually granted boards (those need team-level aux reads —
   * labels, members — for issue workflows).
   */
  visibleTeamIds: ReadonlySet<string>
  /** #FEED-347: the tree clamp of a plain chat (a person's, or one their own
   *  Assistant started: #FEED-385) on the member's own full credential:
   *  it may still move files between the member's own machines
   *  (`assertTransfersAllowed`). Never set for agent trees, OAuth or scoped keys. */
  ownChat?: boolean
  /** #FEED-382: the credential acts with the member's own rights (their
   *  cookie, an unscoped or session-bound key of theirs, or the agent key
   *  their launcher minted for their Assistant or a team agent), however a
   *  session tree clamped it. Never set for OAuth grants, scoped personal
   *  keys or space keys: those are app/MCP selections, not the member. */
  memberRights?: boolean
}

export const FULL_ACCESS: McpAccess = {
  full: true,
  fullTeamIds: new Set(),
  grantedBoardIds: new Set(),
  visibleTeamIds: new Set(),
}

export const NO_ACCESS: McpAccess = {
  full: false,
  fullTeamIds: new Set(),
  grantedBoardIds: new Set(),
  visibleTeamIds: new Set(),
}

interface GrantShape {
  allTeams: boolean
  teamIds: string[]
  boardIds: string[]
}

// Pure core, unit-testable: `boardTeamIds` maps each granted board
// to its team id (resolved by the caller).
export function buildMcpAccess(
  grant: GrantShape,
  boardTeamIds: ReadonlyMap<string, string>,
  origin: McpAccessOrigin = `oauth`
): McpAccess {
  if (grant.allTeams) return FULL_ACCESS
  const fullTeamIds = new Set(grant.teamIds)
  const grantedBoardIds = new Set(grant.boardIds)
  const visibleTeamIds = new Set(grant.teamIds)
  for (const boardId of grant.boardIds) {
    const teamId = boardTeamIds.get(boardId)
    if (teamId) visibleTeamIds.add(teamId)
  }
  return { full: false, origin, fullTeamIds, grantedBoardIds, visibleTeamIds }
}

export async function resolveMcpAccessForGrant(
  grant: GrantShape | null | undefined,
  origin: McpAccessOrigin = `oauth`
): Promise<McpAccess> {
  if (!grant) return origin === `oauth` ? NO_ACCESS : { ...NO_ACCESS, origin }
  if (grant.allTeams) return FULL_ACCESS
  const map = new Map<string, string>()
  if (grant.boardIds.length > 0) {
    // Trash-aware: a granted board sitting in the 48h trash must not keep
    // its host team visible for team-level aux reads.
    const rows = await db
      .select({ id: boards.id, teamId: boards.teamId })
      .from(boards)
      .where(
        and(inArray(boards.id, grant.boardIds), boardVisible())
      )
    for (const row of rows) map.set(row.id, row.teamId)
  }
  return buildMcpAccess(grant, map, origin)
}

// Resolve an OAuth access token (already stripped of "Bearer ") to its user +
// scope. Returns null for unknown, expired or revoked tokens: clients hold a
// refresh token and recover from the resulting 401. The provider stores only
// the token's hash (better-auth 1.7 oauth-provider, opaque tokens).
export async function resolveMcpTokenAccess(
  bearerToken: string
): Promise<{ userId: string; clientId: string; signInId: string; access: McpAccess; resources: string[] | null } | null> {
  const [token] = await db
    .select({
      userId: oauthAccessTokens.userId,
      clientId: oauthAccessTokens.clientId,
      authorizationCodeId: oauthAccessTokens.authorizationCodeId,
      // #EXP-1153: the RFC 8707 resources it was minted for (the gate holds
      // a plugin-only token to the plugin's endpoint).
      resources: oauthAccessTokens.resources,
    })
    .from(oauthAccessTokens)
    .where(
      and(
        eq(oauthAccessTokens.token, hashOAuthToken(bearerToken)),
        gt(oauthAccessTokens.expiresAt, new Date()),
        isNull(oauthAccessTokens.revoked)
      )
    )
    .limit(1)
  if (!token?.userId) return null

  // The sign-in this token came from, never another one of the same client.
  const [signIn] = token.authorizationCodeId
    ? await db
        .select({
          id: mcpSignIns.id,
          kind: mcpSignIns.kind,
          allTeams: mcpSignIns.allTeams,
          teamIds: mcpSignIns.teamIds,
          boardIds: mcpSignIns.boardIds,
        })
        .from(mcpSignIns)
        .where(
          and(
            eq(mcpSignIns.authorizationCodeId, token.authorizationCodeId),
            eq(mcpSignIns.userId, token.userId),
            eq(mcpSignIns.clientId, token.clientId)
          )
        )
        .limit(1)
    : []
  if (!signIn) {
    // A consent writes its sign-in before the client gets the code, so this
    // token's is gone for good. Its refresh token goes too: the client is
    // told to sign in again instead of refreshing towards the same 401.
    const { userId, clientId, authorizationCodeId: code } = token
    await db.transaction(async (tx) => {
      for (const table of [oauthAccessTokens, oauthRefreshTokens]) {
        await tx.delete(table).where(
          and(eq(table.userId, userId), eq(table.clientId, clientId), code ? eq(table.authorizationCodeId, code) : isNull(table.authorizationCodeId))
        )
      }
    })
    return null
  }

  return {
    userId: token.userId,
    clientId: token.clientId,
    signInId: signIn.id,
    // #VAPP-181: /api/mcp reads a builtin grant only.
    access: await withinMemberTeams(await resolveMcpAccessForGrant(signIn.kind === `builtin` ? signIn : null), token.userId),
    resources: token.resources ?? null,
  }
}

// Both wordings keep "not granted access": clients and tests key on it.
const deniedMessage = (target: string, access: McpAccess) =>
  access.origin === `session`
    ? fill(eagentRules.copy.sessionNotGranted, { target })
    : access.origin === `agent`
    ? `This agent session was not granted access to ${target}: a team agent works only in its own team.`
    : access.origin === `apiKey`
    ? `This API key was not granted access to ${target}. Create a new key under Settings → Security with a wider team/board selection (a key's scope cannot be changed).`
    : `This MCP connection was not granted access to ${target}. Re-authenticate the MCP server and adjust the team/board selection on the consent screen.`

/**
 * #EXP-1383: an AGENT-tree session (its root has `agent_id`) is confined to
 * its own team whatever credential carried it: full access becomes that one
 * team, a confined grant keeps only what it held inside it. Pure;
 * `boardTeamIds` maps the grant's individually granted boards to their team.
 */
export function clampMcpAccessToTeam(
  access: McpAccess,
  teamId: string,
  boardTeamIds: ReadonlyMap<string, string> = new Map()
): McpAccess {
  return clampMcpAccessToTeams(access, [teamId], boardTeamIds)
}

/** #EXP-1720: `clampMcpAccessToTeam` over a tree's teams (the Assistant's
 *  scope, emcp access.json `assistantScope`). */
export function clampMcpAccessToTeams(
  access: McpAccess,
  teamIds: readonly string[],
  boardTeamIds: ReadonlyMap<string, string> = new Map(),
  origin: McpAccessOrigin = `agent`
): McpAccess {
  const allowed = new Set(teamIds)
  if (access.full) {
    return buildMcpAccess({ allTeams: false, teamIds: [...allowed], boardIds: [] }, new Map(), origin)
  }
  const grantedBoardIds = new Set(
    [...access.grantedBoardIds].filter((boardId) => allowed.has(boardTeamIds.get(boardId) ?? ``))
  )
  const fullTeamIds = new Set([...access.fullTeamIds].filter((id) => allowed.has(id)))
  const visibleTeamIds = new Set([...access.visibleTeamIds].filter((id) => allowed.has(id)))
  return { full: false, origin, fullTeamIds, grantedBoardIds, visibleTeamIds }
}

/** `clampMcpAccessToTeams` with the granted boards' teams looked up. */
export async function resolveMcpAccessClampedToTeams(
  access: McpAccess,
  teamIds: readonly string[],
  origin: McpAccessOrigin = `agent`
): Promise<McpAccess> {
  const map = new Map<string, string>()
  if (!access.full && access.grantedBoardIds.size > 0) {
    const rows = await db
      .select({ id: boards.id, teamId: boards.teamId })
      .from(boards)
      .where(inArray(boards.id, [...access.grantedBoardIds]))
    for (const row of rows) map.set(row.id, row.teamId)
  }
  return clampMcpAccessToTeams(access, teamIds, map, origin)
}

/** A grant or scoped key reaches the teams the person is in now: the one it
 *  was given for may be gone, and is back with their membership. */
export async function withinMemberTeams(access: McpAccess, userId: string): Promise<McpAccess> {
  if (access.full || (access.visibleTeamIds.size === 0 && access.grantedBoardIds.size === 0)) return access
  // With the personal team: an Assistant's key reaches it.
  const mine = new Set(await getUserTeamIds(userId))
  if (access.grantedBoardIds.size === 0 && [...access.visibleTeamIds].every((id) => mine.has(id))) return access
  return resolveMcpAccessClampedToTeams(access, [...mine], access.origin ?? `oauth`)
}

/**
 * NEW-85: the REPORTER fallback (an issue the caller reported through a
 * widget, read and answered outside any team) is not covered by a grant's
 * team/board selection, so only the user's own full-access credential in a
 * session a person drives may take it: never a board-confined OAuth grant, a
 * scoped key or an agent's clamped access, never an unattended run (a child,
 * or a root another session watches: SLOP-4 "a person behind it"). `caller`
 * = the X-Exp-Session-Id session (null = no header = the person's own client).
 */
export function reporterFallbackAllowed(
  access: McpAccess,
  caller: { unattended: boolean } | null
): boolean {
  return access.full && caller?.unattended !== true
}

/** #FEED-382: the refusal of a reporter reply (`audience: "reporter"`) on
 *  an issue outside what this connection may email for. */
export const REPORTER_REPLY_DENIED =
  `audience "reporter" emails someone outside the team, so it needs the member's own rights over the issue's whole team: this connection is an app/MCP grant, a scoped API key, or confined to other teams/boards. Send it from the member's own session or their Assistant (in a team it works in), or re-authorize the connection with all teams (Settings → Security for a key). Post a team comment instead.`

/** #FEED-382 (SLOP-4): may this connection email the reporter of an issue in
 *  `teamId`? Full access may; so may a member-rights credential (the
 *  Assistant, a team agent, a chat on the member's own key) whose access
 *  covers the issue's WHOLE team. An OAuth grant or scoped key confined to
 *  teams/boards never may, nor anything confined away from that team. The
 *  unattended rule (a person behind it) is checked beside this. */
export function reporterReplyAllowed(access: McpAccess, teamId: string): boolean {
  if (access.full) return true
  return access.memberRights === true && access.fullTeamIds.has(teamId)
}

export function isTeamVisible(access: McpAccess, teamId: string) {
  return access.full || access.visibleTeamIds.has(teamId)
}

export function isTeamFullyGranted(
  access: McpAccess,
  teamId: string
) {
  return access.full || access.fullTeamIds.has(teamId)
}

export function isBoardGranted(
  access: McpAccess,
  boardId: string,
  teamId: string
) {
  return (
    access.full ||
    access.grantedBoardIds.has(boardId) ||
    access.fullTeamIds.has(teamId)
  )
}

/** Team-level reads needed by issue workflows: labels, members, repos. */
export function assertTeamVisible(access: McpAccess, teamId: string) {
  if (!isTeamVisible(access, teamId)) {
    throw new Error(deniedMessage(`this team`, access))
  }
}

/** Team-level mutations: settings, invites, labels, repos, new boards. */
export function assertTeamFullyGranted(
  access: McpAccess,
  teamId: string
) {
  if (!isTeamFullyGranted(access, teamId)) {
    throw new Error(
      deniedMessage(`team-level operations in this team`, access)
    )
  }
}

export function assertBoardGranted(
  access: McpAccess,
  boardId: string,
  teamId: string
) {
  if (!isBoardGranted(access, boardId, teamId)) {
    throw new Error(deniedMessage(`this board`, access))
  }
}

/** #FEED-347: mark `clamped` (a session tree's clamp of `base`) as a
 *  plain chat on the member's own full credential. `treeKind` = what the
 *  tree is (lib/sessions/tree-teams.ts `treeRootKind`): only a `chat`, one a
 *  person started or their own Assistant did (#FEED-385); never a team
 *  agent's tree nor the Assistant's conversation. `ownCredential` = the
 *  credential is the member's own (session-bound launcher key, cookie or
 *  unscoped personal key: no OAuth client, no scoped or agent key). */
export function markOwnChatAccess(
  clamped: McpAccess,
  base: McpAccess,
  treeKind: TreeRootKind | null,
  ownCredential: boolean
): McpAccess {
  if (!ownCredential || !base.full || treeKind !== `chat` || clamped.origin !== `session`) return clamped
  return { ...clamped, ownChat: true }
}

/** Transfers between the member's own machines (#FEED-347): full access, or
 *  a plain chat on the member's own full credential (`markOwnChatAccess`). */
export function assertTransfersAllowed(access: McpAccess) {
  if (access.ownChat === true) return
  assertFullAccess(access)
}

/** Operations spanning every team (create team, whole inbox). */
export function assertFullAccess(access: McpAccess) {
  if (!access.full) {
    throw new Error(
      deniedMessage(`data outside its granted teams/boards`, access)
    )
  }
}

export function filterVisibleTeamIds(
  access: McpAccess,
  teamIds: string[]
): string[] {
  if (access.full) return teamIds
  return teamIds.filter((id) => access.visibleTeamIds.has(id))
}

// ── Row scoping (EXP-639) ────────────────────────────────────────────────────
// ONE encoding of "which rows may this connection touch", in the two forms the
// tools need: a SQL filter for list queries and its row-level twin for
// single-row reads. Both answer the same three questions — is the row's board
// granted, is its whole team granted, or is it a BOARD-LESS row of the
// caller's own inside a visible team. That last arm exists because batch,
// action and chat runs carry `board_id` NULL: without it a board-confined
// grant could start a batch run it could never read back, list or kill.

/** `grantScopeFilter` found no clause at all: the grant reaches nothing, so
 *  the caller returns an empty list WITHOUT querying. */
export const GRANT_MATCHES_NOTHING = false

/** A grant that selected no board and no team reaches nothing at all — the
 *  board-less arm below EXTENDS a grant, it never stands in for one. */
function grantsNothing(access: McpAccess): boolean {
  return (
    !access.full &&
    access.grantedBoardIds.size === 0 &&
    access.fullTeamIds.size === 0
  )
}

export interface GrantScopeColumns {
  /** The row's board — NULLABLE where a row may have none. */
  boardCol: Column
  /** The row's team. */
  teamCol: Column
  /**
   * Owner columns (`user_id` / `host_user_id`). Passed WITH `userId` they
   * admit the caller's own board-less rows inside a visible team; omitted,
   * board-less rows need a whole-team grant (the notifications encoding,
   * whose join already drops issue-less rows).
   */
  ownerCols?: readonly Column[]
  userId?: string
}

/**
 * The grant as a WHERE fragment. `undefined` = unrestricted (full access);
 * `GRANT_MATCHES_NOTHING` = the grant covers nothing, so skip the query.
 * Filtering in SQL is deliberate: a post-limit JS filter under-fills pages and
 * makes offset pagination skip in-scope rows.
 */
export function grantScopeFilter(
  access: McpAccess,
  cols: GrantScopeColumns
): SQL | undefined | typeof GRANT_MATCHES_NOTHING {
  if (access.full) return undefined
  if (grantsNothing(access)) return GRANT_MATCHES_NOTHING
  const clauses: SQL[] = []
  const grantedBoardIds = [...access.grantedBoardIds]
  if (grantedBoardIds.length > 0) {
    clauses.push(inArray(cols.boardCol, grantedBoardIds))
  }
  const fullTeamIds = [...access.fullTeamIds]
  if (fullTeamIds.length > 0) {
    clauses.push(inArray(cols.teamCol, fullTeamIds))
  }
  const visibleTeamIds = [...access.visibleTeamIds]
  const { ownerCols, userId } = cols
  if (ownerCols?.length && userId && visibleTeamIds.length > 0) {
    clauses.push(
      and(
        isNull(cols.boardCol),
        inArray(cols.teamCol, visibleTeamIds),
        or(...ownerCols.map((col) => eq(col, userId)))!
      )!
    )
  }
  if (clauses.length === 0) return GRANT_MATCHES_NOTHING
  return or(...clauses)!
}

export interface GrantScopeRow {
  teamId: string | null
  boardId: string | null
  userId?: string | null
}
