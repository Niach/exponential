// The MCP sign-ins of `mcp_sign_ins` (@exp/emcp access.json): one consent = one
// row = one connection, bound to the authorization code that consent minted.
// oauth-provider stores the code's hash on every token it issues from it and
// carries it through each refresh, so a token always resolves to the limits
// its own consent chose, whatever else signs in with the same client id.
import { and, eq, exists, gt, inArray, isNull, or, sql, type SQL } from "drizzle-orm"
import { boards, mcpGrants, mcpSignIns, teams, type McpSignIn } from "@/db/schema"
import { oauthAccessTokens, oauthRefreshTokens } from "@/db/auth-schema"
import { hashOAuthToken } from "@/lib/auth/oauth-token-hash"
import type { db as Database } from "@/db/connection"
import { holdSignInInTx } from "@/lib/auth/device-sign-ins"
import { wayOfSignIn } from "@/lib/auth/signed-in-with"
import { TRPCError } from "@trpc/server"

type Db = typeof Database

export type SignInLimits = Pick<McpSignIn, `kind`> &
  Partial<Pick<McpSignIn, `allTeams` | `teamIds` | `boardIds` | `allApps` | `appIds` | `access`>>

/** The stored id of the code a completed consent hands the client, or null
 *  when the consent answered with something else (a login page, an error). */
export function consentCodeId(redirectURI: string): string | null {
  const code = URL.canParse(redirectURI) ? new URL(redirectURI).searchParams.get(`code`) : null
  return code ? hashOAuthToken(code) : null
}

/** Writes the sign-in a completed consent created. It must exist before the
 *  redirect leaves the server; a consent without a code writes nothing. */
export async function writeSignIn(db: Db, by: { userId: string; signInId: string }, clientId: string, redirectURI: string, limits: SignInLimits): Promise<void> {
  const { userId } = by
  const authorizationCodeId = consentCodeId(redirectURI)
  if (!authorizationCodeId) return
  await db.transaction(async (tx) => {
    // The browser's sign-in ended meanwhile: so does what it started.
    if (!(await holdSignInInTx(tx, userId, by.signInId))) throw new TRPCError({ code: `UNAUTHORIZED` })
    await tx.insert(mcpSignIns).values({ userId, clientId, authorizationCodeId, signedInWith: await wayOfSignIn(tx, by.signInId), ...limits })
    // The previous table's row is not needed once the client signs in here.
    await tx.delete(mcpGrants).where(and(eq(mcpGrants.userId, userId), eq(mcpGrants.clientId, clientId)))
  })
}

/** Longer than a code lives (10 minutes): a consent not exchanged yet. */
const PENDING_MS = 15 * 60_000

/** A sign-in that can still make a request: a live token, or a fresh code. A
 *  refresh token rotated a moment ago counts: the provider ends it before it
 *  stores the next one. */
export function signInIsLive(db: Db, now = new Date()): SQL {
  const refresh = db
    .select({ one: sql`1` })
    .from(oauthRefreshTokens)
    .where(and(eq(oauthRefreshTokens.authorizationCodeId, mcpSignIns.authorizationCodeId), or(isNull(oauthRefreshTokens.revoked), gt(oauthRefreshTokens.rotationReplayExpiresAt, now)), gt(oauthRefreshTokens.expiresAt, now)))
  const access = db
    .select({ one: sql`1` })
    .from(oauthAccessTokens)
    .where(and(eq(oauthAccessTokens.authorizationCodeId, mcpSignIns.authorizationCodeId), isNull(oauthAccessTokens.revoked), gt(oauthAccessTokens.expiresAt, now)))
  return or(exists(refresh), exists(access), gt(mcpSignIns.createdAt, new Date(now.getTime() - PENDING_MS)))!
}

/** A sign-in that reaches `teamId`: everything, the team, or a board of it. */
export const reachesTeam = (teamId: string): SQL =>
  or(
    eq(mcpSignIns.allTeams, true),
    sql`${mcpSignIns.teamIds} @> ${JSON.stringify([teamId])}::jsonb`,
    sql`EXISTS (SELECT 1 FROM ${boards} WHERE ${boards.teamId} = ${teamId} AND ${mcpSignIns.boardIds} ? ${boards.id}::text)`
  )!

type Reach = Pick<McpSignIn, `id` | `allTeams` | `teamIds` | `boardIds`>

/** What each sign-in reaches, by name (`Everything`, `Core`, `Web +2`).
 *  Names come from `visibleTeamIds` only: the viewer's teams of now (Mine),
 *  or the one team an owner looks at. */
export async function reachLabels(db: Db, signIns: Reach[], visibleTeamIds: readonly string[]): Promise<Map<string, string>> {
  const ids = (key: `teamIds` | `boardIds`) => [...new Set(signIns.flatMap((s) => s[key]))]
  const teamIds = ids(`teamIds`).filter((id) => visibleTeamIds.includes(id))
  const boardIds = ids(`boardIds`)
  const teamRows = teamIds.length ? await db.select({ id: teams.id, name: teams.name }).from(teams).where(inArray(teams.id, teamIds)) : []
  const boardRows = boardIds.length && visibleTeamIds.length
    ? await db.select({ id: boards.id, name: boards.name }).from(boards).where(and(inArray(boards.id, boardIds), inArray(boards.teamId, [...visibleTeamIds])))
    : []
  const teamName = new Map(teamRows.map((t) => [t.id, t.name]))
  const boardName = new Map(boardRows.map((b) => [b.id, b.name]))
  return new Map(
    signIns.map((s) => {
      if (s.allTeams) return [s.id, `Everything`]
      const names = [...s.teamIds.map((id) => teamName.get(id)), ...s.boardIds.map((id) => boardName.get(id))].filter((n) => n !== undefined)
      return [s.id, names.length > 1 ? `${names[0]} +${names.length - 1}` : (names[0] ?? ``)]
    })
  )
}

const day = new Intl.DateTimeFormat(`en-GB`, { day: `numeric`, month: `short`, timeZone: `UTC` })
const time = new Intl.DateTimeFormat(`en-GB`, { hour: `2-digit`, minute: `2-digit`, timeZone: `UTC` })

export function groupBy<T>(rows: T[], key: (row: T) => string): Map<string, T[]> {
  const out = new Map<string, T[]>()
  for (const row of rows) {
    const group = out.get(key(row))
    if (group) group.push(row)
    else out.set(key(row), [row])
  }
  return out
}

/** The names a list shows: a member's only connection of a client keeps its
 *  plain name; several say what each reaches and when it signed in (the time
 *  too when that is still the same, then a number). */
export function connectionNames(rows: { id: string; userId: string; name: string; reach: string; at: Date }[]): Map<string, string> {
  const forms: ((r: (typeof rows)[number]) => string)[] = [
    (r) => r.name,
    (r) => [r.name, r.reach, day.format(r.at)].filter(Boolean).join(` · `),
    (r) => [r.name, r.reach, `${day.format(r.at)} ${time.format(r.at)} UTC`].filter(Boolean).join(` · `),
  ]
  const out = new Map<string, string>()
  let open = rows
  for (const form of forms) {
    const groups = groupBy(open, (r) => `${r.userId}\n${form(r)}`)
    for (const group of groups.values()) if (group.length === 1) out.set(group[0]!.id, form(group[0]!))
    open = [...groups.values()].filter((g) => g.length > 1).flat()
  }
  const last = forms.at(-1)!
  for (const group of groupBy(open, (r) => `${r.userId}\n${last(r)}`).values()) {
    group.forEach((r, i) => out.set(r.id, `${last(r)} (${i + 1})`))
  }
  return out
}
