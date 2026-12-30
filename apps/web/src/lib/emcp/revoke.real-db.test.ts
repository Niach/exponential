// @vitest-environment node
// #VAPP-184: the revocation flows against the REAL migrated Postgres: a
// revoked connection answers 401 on its next call and leaves the client's others alone;
// an owner revokes a member's, a member cannot; a member leaving the team loses their apps grant,
// policy rows and orphaned tokens (the builtin grant stays); unlinking an
// upstream revokes at the provider (RFC 7009) and deletes the credential.
import { hashOAuthToken } from "@/lib/auth/oauth-token-hash"
import { afterAll, afterEach, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { appAccess, apps, boards, mcpCredentials, mcpSignIns, mcpServers, teamMembers, teams } from "@/db/schema"
import { oauthAccessTokens, oauthConsents } from "@/db/auth-schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'app_access') AS ok
`)
if (!ready.ok) console.info(`[revoke.real-db] skipped: ${ready.reason}`)

const { Route } = await import(`@/routes/api/mcp_/apps`)
const post = (Route.options.server as { handlers: { POST: (ctx: { request: Request }) => Promise<Response> } }).handlers.POST
const { caller } = await import(`./tools`)
const { revokeSignIn, unlinkUpstream } = await import(`./revoke`)
const { mcpAuditsSettled } = await import(`./audit`)
const { storeOauthTokens } = await import(`./upstream/credentials`)
const { fakeProvider, MCP_URL, AS_ISSUER } = await import(`./upstream/test-provider`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[], clients: [] as string[] }

async function user(): Promise<string> {
  const id = `revoke-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@revoke.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

/** One sign-in's token, issued from `codeId` (a client may have several). */
async function client(userId: string, clientId = `client-${id8()}`): Promise<{ clientId: string; codeId: string; token: string }> {
  const token = `tok-${crypto.randomUUID()}`
  const codeId = `code-${id8()}`
  if (!made.clients.includes(clientId)) {
    await db.execute(sql`
      INSERT INTO oauth2_clients (id, name, client_id, redirect_uris, token_endpoint_auth_method, disabled, created_at, updated_at)
      VALUES (${clientId}, 'Claude Code', ${clientId}, ARRAY['http://localhost/cb'], 'none', false, now(), now())
    `)
    made.clients.push(clientId)
  }
  await db.insert(oauthAccessTokens).values({
    id: `at-${id8()}`,
    token: hashOAuthToken(token),
    clientId,
    userId,
    authorizationCodeId: codeId,
    scopes: [`openid`],
    expiresAt: new Date(Date.now() + 3_600_000),
    createdAt: new Date(),
  })
  return { clientId, codeId, token }
}

async function world() {
  const owner = await user()
  const mate = await user()
  const [row] = await db.insert(teams).values({ name: `Revoke`, slug: `revoke-${id8()}` }).returning({ id: teams.id })
  const teamId = row!.id
  made.teams.push(teamId)
  const [, mateRow] = await db
    .insert(teamMembers)
    .values([
      { teamId, userId: owner, role: `owner` },
      { teamId, userId: mate, role: `member` },
    ])
    .returning({ id: teamMembers.id })
  const [app] = await db
    .insert(apps)
    .values({
      teamId,
      slug: `notes`,
      name: `Notes`,
      headVersion: 1,
      package: {
        records: { note: { schema: { type: `object` } } },
        exposes: [{ name: `list`, title: `List`, description: `Notes.`, input: { type: `object` }, access: `read`, run: { records: { op: `list`, kind: `note` } } }],
      } as never,
    })
    .returning({ id: apps.id })
  return { owner, mate, mateMemberId: mateRow!.id, teamId, appId: app!.id }
}

type SignedIn = { clientId: string; codeId: string }
const signIn = async (userId: string, { clientId, codeId }: SignedIn, limits: Partial<typeof mcpSignIns.$inferInsert>) =>
  (await db.insert(mcpSignIns).values({ userId, clientId, authorizationCodeId: codeId, ...limits }).returning({ id: mcpSignIns.id }))[0]!.id
const appsSignIn = (userId: string, c: SignedIn, teamId: string) => signIn(userId, c, { kind: `apps`, teamIds: [teamId], allApps: true, access: `full` })

async function list(token: string) {
  return post({
    request: new Request(`http://localhost/api/mcp/apps`, {
      method: `POST`,
      headers: { authorization: `Bearer ${token}`, "content-type": `application/json`, accept: `application/json, text/event-stream` },
      body: JSON.stringify({ jsonrpc: `2.0`, id: 1, method: `tools/list`, params: {} }),
    }),
  })
}

async function asUser(id: string) {
  const [row] = await db.execute(sql`SELECT id, name, email, image, email_verified AS "emailVerified", is_admin AS "isAdmin" FROM users WHERE id = ${id}`).then((r) => r.rows)
  return caller(row as never, new Request(`http://localhost/api/trpc`))
}

afterEach(() => vi.unstubAllGlobals())
afterAll(async () => {
  if (!ready.ok) return
  if (made.clients.length) await db.execute(sql`DELETE FROM oauth2_clients WHERE client_id IN ${sql.raw(`('${made.clients.join(`','`)}')`)}`)
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`MCP revocation (real db, VAPP-184)`, () => {
  it(`a member revokes one connection of a client: it answers 401, the other one stays`, async () => {
    const w = await world()
    const first = await client(w.mate)
    const second = await client(w.mate, first.clientId)
    const firstId = await appsSignIn(w.mate, first, w.teamId)
    const secondId = await appsSignIn(w.mate, second, w.teamId)

    const mate = await asUser(w.mate)
    const mine = await mate.mcpClients.list({ teamId: w.teamId, scope: `mine` })
    expect(mine.clients.map((c) => c.clientId).sort()).toEqual([firstId, secondId].sort())
    expect(new Set(mine.clients.map((c) => c.name)).size).toBe(2)
    for (const c of mine.clients) {
      expect(c).toMatchObject({ userId: w.mate, kinds: [`apps`], appsAccess: `full` })
      expect(c.name).toMatch(/^Claude Code · Revoke · \d+ \w+/)
    }
    await expect(mate.mcpClients.list({ teamId: w.teamId, scope: `everyone` })).rejects.toThrow(/owner/)

    // A list from before each connection had a row names the OAuth client: no guess.
    await expect(mate.mcpClients.revoke({ clientId: first.clientId, teamId: w.teamId })).rejects.toMatchObject({ code: `CONFLICT` })
    await mate.mcpClients.revoke({ clientId: firstId, teamId: w.teamId })
    expect([(await list(first.token)).status, (await list(second.token)).status]).toEqual([401, 200])
    expect((await mate.mcpClients.list({ teamId: w.teamId, scope: `mine` })).clients).toEqual([expect.objectContaining({ clientId: secondId, name: `Claude Code` })])
    // Now it is the only one, so the old list's id is clear.
    await mate.mcpClients.revoke({ clientId: first.clientId, teamId: w.teamId })
    expect((await list(second.token)).status).toBe(401)
    expect(await db.select().from(oauthAccessTokens).where(eq(oauthAccessTokens.clientId, first.clientId))).toHaveLength(0)
    await expect(mate.mcpClients.revoke({ clientId: secondId, teamId: w.teamId })).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  it(`the list leaves out a sign-in that can no longer make a request`, async () => {
    const w = await world()
    const c = await client(w.mate)
    await appsSignIn(w.mate, c, w.teamId)
    const mate = await asUser(w.mate)
    await db.update(oauthAccessTokens).set({ expiresAt: new Date(Date.now() - 1000) }).where(eq(oauthAccessTokens.clientId, c.clientId))
    expect((await mate.mcpClients.list({ teamId: w.teamId })).clients).toHaveLength(1) // just consented: the code may still be exchanged
    await db.update(mcpSignIns).set({ createdAt: new Date(Date.now() - 3_600_000) }).where(eq(mcpSignIns.clientId, c.clientId))
    expect((await mate.mcpClients.list({ teamId: w.teamId })).clients).toHaveLength(0)
  })

  it(`an owner sees and revokes a member's client; a member cannot revoke someone else's`, async () => {
    const w = await world()
    const own = await client(w.owner)
    const ownId = await appsSignIn(w.owner, own, w.teamId)
    const theirs = await client(w.mate)
    const theirsId = await appsSignIn(w.mate, theirs, w.teamId)

    const mate = await asUser(w.mate)
    await expect(mate.mcpClients.revoke({ clientId: ownId, teamId: w.teamId, userId: w.owner })).rejects.toThrow(/owner/)
    // Someone else's connection id is not one of the caller's.
    await expect(mate.mcpClients.revoke({ clientId: ownId, teamId: w.teamId })).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect((await list(own.token)).status).toBe(200)

    const owner = await asUser(w.owner)
    const everyone = await owner.mcpClients.list({ teamId: w.teamId, scope: `everyone` })
    expect(everyone.clients.map((c) => c.userId).sort()).toEqual([w.mate, w.owner].sort())
    await owner.mcpClients.revoke({ clientId: theirsId, teamId: w.teamId, userId: w.mate })
    expect((await list(theirs.token)).status).toBe(401)
  })

  it(`an owner sees and revokes a connection limited to a board of the team, and never one that only reaches elsewhere`, async () => {
    const w = await world()
    const [other] = await db.insert(teams).values({ name: `Private`, slug: `revoke-${id8()}` }).returning({ id: teams.id })
    made.teams.push(other!.id)
    const board = async (teamId: string, name: string) => (await db.insert(boards).values({ teamId, name, slug: `b-${id8()}`, prefix: `R${name.slice(0, 3).toUpperCase()}` }).returning({ id: boards.id }))[0]!.id
    const [web, api, secret] = [await board(w.teamId, `Web`), await board(w.teamId, `API`), await board(other!.id, `Secret`)]
    const first = await client(w.mate)
    const onBoard = await signIn(w.mate, first, { boardIds: [secret, web] })
    const onTwo = await signIn(w.mate, await client(w.mate, first.clientId), { teamIds: [other!.id], boardIds: [web, api] })
    const elsewhere = await signIn(w.mate, await client(w.mate, first.clientId), { teamIds: [other!.id], boardIds: [secret] })

    await db.execute(sql`INSERT INTO mcp_calls (user_id, client_id, tool, status, latency_ms, args_hash) VALUES (${w.mate}, ${first.clientId}, 't', 'ok', 1, 'x')`)
    const owner = await asUser(w.owner)
    const { clients } = await owner.mcpClients.list({ teamId: w.teamId, scope: `everyone` })
    expect(clients.map((c) => c.clientId).sort()).toEqual([onBoard, onTwo].sort())
    // A call no connection is named for is shown on none.
    expect(clients.map((c) => c.lastUsedAt)).toEqual([null, null])
    // The names say what each reaches here, not where else the member works.
    expect(clients.find((c) => c.clientId === onBoard)!.name).toMatch(/^Claude Code · Web · /)
    expect(clients.find((c) => c.clientId === onTwo)!.name).toMatch(/^Claude Code · Web \+1 · /)
    await expect(owner.mcpClients.revoke({ clientId: elsewhere, teamId: w.teamId, userId: w.mate })).rejects.toMatchObject({ code: `NOT_FOUND` })
    await owner.mcpClients.revoke({ clientId: onBoard, teamId: w.teamId, userId: w.mate })
    expect((await db.select({ id: mcpSignIns.id }).from(mcpSignIns).where(eq(mcpSignIns.userId, w.mate))).map((r) => r.id).sort()).toEqual([onTwo, elsewhere].sort())
  })

  it(`last used: the connection that called, not the client's other one`, async () => {
    const w = await world()
    const first = await client(w.mate)
    const second = await client(w.mate, first.clientId)
    const [used, idle] = [await appsSignIn(w.mate, first, w.teamId), await appsSignIn(w.mate, second, w.teamId)]
    await post({
      request: new Request(`http://localhost/api/mcp/apps`, {
        method: `POST`,
        headers: { authorization: `Bearer ${first.token}`, "content-type": `application/json`, accept: `application/json, text/event-stream` },
        body: JSON.stringify({ jsonrpc: `2.0`, id: 1, method: `tools/call`, params: { name: `notes__list`, arguments: {} } }),
      }),
    })
    await mcpAuditsSettled()
    const { clients } = await (await asUser(w.mate)).mcpClients.list({ teamId: w.teamId })
    const at = Object.fromEntries(clients.map((c) => [c.clientId, c.lastUsedAt]))
    expect(at[idle]).toBeNull()
    expect(Math.abs(Date.now() - Date.parse(at[used]!))).toBeLessThan(60_000)
    await db.execute(sql`DELETE FROM mcp_calls WHERE user_id = ${w.mate}`)
  })

  it(`the names say nothing of a team the member is not in`, async () => {
    const w = await world()
    const [left] = await db.insert(teams).values({ name: `Left`, slug: `revoke-${id8()}` }).returning({ id: teams.id })
    made.teams.push(left!.id)
    const first = await client(w.mate)
    await signIn(w.mate, first, { teamIds: [left!.id] })
    await signIn(w.mate, await client(w.mate, first.clientId), { teamIds: [w.teamId] })
    const { clients } = await (await asUser(w.mate)).mcpClients.list({ teamId: w.teamId })
    expect(clients.map((c) => c.name.replace(/\d+ \w+$/, `date`)).sort()).toEqual([`Claude Code · Revoke · date`, `Claude Code · date`])
  })

  it(`two revocations at once still end what belongs to the client`, async () => {
    const w = await world()
    const first = await client(w.mate)
    const ids = [await signIn(w.mate, first, { allTeams: true }), await signIn(w.mate, await client(w.mate, first.clientId), { allTeams: true })]
    await db.insert(oauthConsents).values({ id: `consent-${id8()}`, clientId: first.clientId, userId: w.mate, scopes: [`openid`], createdAt: new Date(), updatedAt: new Date() })
    expect(await Promise.all(ids.map((id) => revokeSignIn(db, w.mate, id)))).toEqual([true, true])
    expect(await db.select().from(oauthConsents).where(eq(oauthConsents.clientId, first.clientId))).toHaveLength(0)
  })

  it(`a member leaving the team loses the apps sign-in with its tokens and policy rows; the builtin one stays`, async () => {
    const w = await world()
    const appsOnly = await client(w.mate)
    await appsSignIn(w.mate, appsOnly, w.teamId)
    const builtin = await client(w.mate, appsOnly.clientId)
    await signIn(w.mate, builtin, { allTeams: true })
    await db.insert(appAccess).values({ appId: w.appId, teamId: w.teamId, userId: w.mate, level: `read` })

    await (await asUser(w.owner)).teamMembers.remove({ memberId: w.mateMemberId })

    expect(await db.select().from(mcpSignIns).where(and(eq(mcpSignIns.userId, w.mate), eq(mcpSignIns.kind, `apps`)))).toHaveLength(0)
    expect(await db.select().from(appAccess).where(eq(appAccess.userId, w.mate))).toHaveLength(0)
    // The other connection keeps its token (it still reaches the member's other teams).
    expect((await db.select().from(oauthAccessTokens).where(eq(oauthAccessTokens.clientId, appsOnly.clientId))).map((t) => t.authorizationCodeId)).toEqual([builtin.codeId])
    expect(await db.select().from(mcpSignIns).where(eq(mcpSignIns.clientId, builtin.clientId))).toHaveLength(1)
  })

  it(`unlinking an upstream revokes the refresh token at the provider and deletes the credential`, async () => {
    const w = await world()
    const provider = fakeProvider()
    vi.stubGlobal(`fetch`, provider.fetch)
    const [server] = await db
      .insert(mcpServers)
      .values({ teamId: w.teamId, name: `crm`, transport: `http`, url: MCP_URL, auth: `oauth` })
      .returning()
    await storeOauthTokens(db, {
      serverId: server!.id,
      userId: w.mate,
      teamId: w.teamId,
      issuer: AS_ISSUER,
      clientId: `cimd-client`,
      tokenEndpoint: `${AS_ISSUER}/token`,
      tokens: { accessToken: `at-1`, refreshToken: `rt-1`, tokenType: `Bearer`, expiresAt: new Date(Date.now() + 3_600_000) } as never,
    })

    expect(await unlinkUpstream(db, server!, w.mate)).toEqual({ revoked: true })
    expect(provider.revocationForms.map((f) => [f.get(`token`), f.get(`token_type_hint`), f.get(`client_id`)])).toEqual([[`rt-1`, `refresh_token`, `cimd-client`]])
    expect(await db.select().from(mcpCredentials).where(eq(mcpCredentials.serverId, server!.id))).toHaveLength(0)

    // A provider without a revocation endpoint: the row still goes.
    vi.stubGlobal(`fetch`, fakeProvider({ metadata: { revocation_endpoint: undefined } }).fetch)
    await storeOauthTokens(db, {
      serverId: server!.id,
      userId: w.mate,
      teamId: w.teamId,
      issuer: AS_ISSUER,
      clientId: `cimd-client`,
      tokenEndpoint: `${AS_ISSUER}/token`,
      tokens: { accessToken: `at-2`, refreshToken: null, tokenType: `Bearer`, expiresAt: null } as never,
    })
    expect(await unlinkUpstream(db, server!, w.mate)).toEqual({ revoked: false })
    expect(await db.select().from(mcpCredentials).where(eq(mcpCredentials.serverId, server!.id))).toHaveLength(0)
  })
})

describe.skipIf(!ready.ok)(`Settings › MCP reads (real db, VAPP-185)`, () => {
  it(`activity: an owner reads the team's calls, a member their own; servers name the apps that use them`, async () => {
    const w = await world()
    const { clientId } = await client(w.mate)
    await db.execute(sql`
      INSERT INTO mcp_calls (team_id, user_id, client_id, app_id, tool, status, latency_ms, args_hash)
      VALUES (${w.teamId}, ${w.mate}, ${clientId}, ${w.appId}, 'notes__list', 'ok', 5, 'sha256:a'),
             (${w.teamId}, ${w.owner}, NULL, NULL, 'exponential_issues', 'denied', 5, 'sha256:b')
    `)
    const owner = await (await asUser(w.owner)).mcpActivity.list({ teamId: w.teamId })
    expect(owner.owner).toBe(true)
    expect(owner.calls.map((c) => [c.tool, c.appName, c.clientName]).sort()).toEqual([
      [`exponential_issues`, null, null],
      [`notes__list`, `Notes`, `Claude Code`],
    ])
    const mine = await (await asUser(w.mate)).mcpActivity.list({ teamId: w.teamId })
    expect(mine.calls.map((c) => c.tool)).toEqual([`notes__list`])
    await db.execute(sql`DELETE FROM mcp_calls WHERE team_id = ${w.teamId}`)

    await db.insert(mcpServers).values({ teamId: w.teamId, name: `crm`, transport: `http`, url: MCP_URL, auth: `none` })
    await db.update(apps).set({ package: sql`package || '{"upstreams":["crm"]}'::jsonb` }).where(eq(apps.id, w.appId))
    const servers = await (await asUser(w.mate)).mcpServers.list({ teamId: w.teamId })
    expect(servers.map((s) => [s.name, s.usedBy])).toEqual([[`crm`, [`Notes`]]])
  })
})
