// #VAPP-184: eMCP's revocation flows (@exp/emcp access.json "REVOCATION
// CASCADES", upstream.json `disconnect`):
// - a member revokes one of their own MCP connections (an owner: anyone's
//   that reaches their team): that sign-in and its access + refresh tokens go
//   in one transaction, so the next request answers 401;
// - a member unlinks an upstream account: RFC 7009 revocation at the
//   provider (best effort), then the credential row goes;
// - a member leaving a team takes their apps sign-ins for it, those
//   sign-ins' tokens and their access policy rows with them
//   (their MCP credentials for the team's servers already go,
//   team-members.ts);
// - a trashed app drops its tools on the next tools/list (apps-broker.ts,
//   the GET stream's list_changed).
// A rotated VAULT_KEY re-seals lazily: the vault sweep (vault-sweep.ts).
import { and, eq, sql } from "drizzle-orm"
import { appAccess, mcpCredentials, mcpGrants, mcpSignIns, type McpCredential, type McpServer, type McpSignIn } from "@/db/schema"
import { legacyOauthAccessTokens, legacyOauthConsents, oauthAccessTokens, oauthConsents, oauthRefreshTokens } from "@/db/auth-schema"
import { decryptCredential } from "@/lib/emcp/upstream/crypto"
import { clientForRefresh, discover, revokeToken, type Db } from "@/lib/emcp/upstream/oauth-client"
import { hostedCallbackUrl } from "@/lib/emcp/upstream/urls"

type Tx = Parameters<Parameters<Db[`transaction`]>[0]>[0]
type Writer = Db | Tx

type SignIn = Pick<McpSignIn, `id` | `userId` | `clientId` | `authorizationCodeId`>

/** One revocation at a time per member: two that end a client's last two
 * sign-ins together would each still see the other one. */
export const lockSignIns = (tx: Writer, userId: string) => tx.execute(sql`SELECT pg_advisory_xact_lock(hashtextextended(${`mcp-sign-ins:${userId}`}, 0))`)

/** End sign-ins: their rows and every access and refresh token issued from
 * them, so the next request answers 401 and the next refresh fails. The
 * client's other sign-ins stay. The consent, the previous table's row and the
 * 1.6 rows belong to the client: they go with its last sign-in, so a rollback
 * cannot revive a revoked client. */
export async function endSignIns(tx: Writer, signIns: SignIn[]): Promise<void> {
  for (const { id, userId, clientId, authorizationCodeId } of signIns) {
    await tx.delete(mcpSignIns).where(eq(mcpSignIns.id, id))
    await tx.delete(oauthAccessTokens).where(and(eq(oauthAccessTokens.userId, userId), eq(oauthAccessTokens.authorizationCodeId, authorizationCodeId)))
    await tx.delete(oauthRefreshTokens).where(and(eq(oauthRefreshTokens.userId, userId), eq(oauthRefreshTokens.authorizationCodeId, authorizationCodeId)))
    await tx.delete(mcpGrants).where(and(eq(mcpGrants.userId, userId), eq(mcpGrants.clientId, clientId)))
    const [left] = await tx
      .select({ id: mcpSignIns.id })
      .from(mcpSignIns)
      .where(and(eq(mcpSignIns.userId, userId), eq(mcpSignIns.clientId, clientId)))
      .limit(1)
    if (left) continue
    await tx.delete(oauthConsents).where(and(eq(oauthConsents.userId, userId), eq(oauthConsents.clientId, clientId)))
    await tx.delete(legacyOauthAccessTokens).where(and(eq(legacyOauthAccessTokens.userId, userId), eq(legacyOauthAccessTokens.clientId, clientId)))
    await tx.delete(legacyOauthConsents).where(and(eq(legacyOauthConsents.userId, userId), eq(legacyOauthConsents.clientId, clientId)))
  }
}

/** Revoke one connection of a member. False when it is already gone. */
export async function revokeSignIn(db: Db, userId: string, signInId: string): Promise<boolean> {
  return db.transaction(async (tx) => {
    await lockSignIns(tx, userId)
    const rows = await tx.select().from(mcpSignIns).where(and(eq(mcpSignIns.id, signInId), eq(mcpSignIns.userId, userId)))
    await endSignIns(tx, rows)
    return rows.length > 0
  })
}

/** A member leaves `teamId`: their apps sign-ins naming it with their
 * tokens, and their access policy rows in it. Runs inside the removal's
 * transaction. */
export async function revokeMemberMcpInTx(tx: Writer, teamId: string, userId: string): Promise<void> {
  await lockSignIns(tx, userId)
  const rows = await tx
    .select()
    .from(mcpSignIns)
    .where(and(eq(mcpSignIns.userId, userId), eq(mcpSignIns.kind, `apps`), sql`${mcpSignIns.teamIds} @> ${JSON.stringify([teamId])}::jsonb`))
  await endSignIns(tx, rows)
  await tx.delete(appAccess).where(and(eq(appAccess.teamId, teamId), eq(appAccess.userId, userId)))
}

/** RFC 7009 at the provider for one stored OAuth credential: the refresh
 * token (which takes its access tokens along), else the access token.
 * Best effort: false when nothing could be revoked. */
export async function revokeAtUpstream(db: Db, server: Pick<McpServer, `url` | `auth`>, row: McpCredential): Promise<boolean> {
  if (server.auth !== `oauth` || !server.url || !row.clientId) return false
  const payload = decryptCredential(row.ciphertext, row)
  const token = payload?.refreshToken ?? payload?.accessToken
  if (!token) return false
  try {
    const { revocationEndpoint } = await discover(server.url)
    if (!revocationEndpoint) return false
    const client = await clientForRefresh(db, row.issuer, row.clientId, hostedCallbackUrl())
    return await revokeToken({ revocationEndpoint, client, token, hint: payload?.refreshToken ? `refresh_token` : `access_token` })
  } catch {
    return false
  }
}

/** Unlink one member's upstream account: revoke at the provider, then
 * delete the credential (whatever the provider answered). */
export async function unlinkUpstream(db: Db, server: McpServer, userId: string): Promise<{ revoked: boolean }> {
  const [row] = await db
    .select()
    .from(mcpCredentials)
    .where(and(eq(mcpCredentials.serverId, server.id), eq(mcpCredentials.userId, userId)))
    .limit(1)
  const revoked = row ? await revokeAtUpstream(db, server, row) : false
  await db.delete(mcpCredentials).where(and(eq(mcpCredentials.serverId, server.id), eq(mcpCredentials.userId, userId)))
  return { revoked }
}
