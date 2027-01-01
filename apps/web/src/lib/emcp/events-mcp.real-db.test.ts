// @vitest-environment node
// #EXP-2678 (event core P2): SEP-3415 `io.modelcontextprotocol/events` on
// `/api/mcp` against the REAL migrated Postgres, through the route and the
// gate, as an external 2026-07-28 host: server/discover declares it,
// events/list lists the builtins and the team's own names, events/poll
// resumes by cursor and refuses what the spec refuses, and events/stream
// pushes a committed row live (the LISTEN events_seq dispatcher).
import { hashOAuthToken } from "@/lib/auth/oauth-token-hash"
import { afterAll, describe, expect, it, vi } from "vitest"
import { sql } from "drizzle-orm"
import protocol from "@exp/emcp/fixtures/protocol.json" with { type: "json" }
import { EVENTS_ERRORS, EVENTS_EXTENSION, SUBSCRIPTION_ID_META } from "@exp/emcp/events"
import { db } from "@/db/connection"
import { boards, mcpSignIns, teamMembers, teams } from "@/db/schema"
import { eventsVisible, probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = 'idx_events_tx_seq') AS ok`)
if (!ready.ok) console.info(`[events-mcp.real-db] skipped: ${ready.reason}`)

const { Route } = await import(`@/routes/api/mcp`)
const post = (Route.options.server as { handlers: { POST: (ctx: { request: Request }) => Promise<Response> } }).handlers.POST
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)
const { emitEventInTx } = await import(`@/lib/events`)
const { eventDispatcher } = await import(`@/lib/events-dispatcher`)

const MODERN = `2026-07-28`
const id8 = () => crypto.randomUUID().slice(0, 8)
// #EXP-2701: CI runs the real-DB files side by side on ONE database. A row
// is read only once every transaction older than it has finished (the
// horizon, events-feed.ts), so another file's open transaction delays it by
// seconds: wait for rows, never assume the next read has them.
vi.setConfig({ testTimeout: 60_000 })
const made = { teams: [] as string[], users: [] as string[], clients: [] as string[] }

async function world() {
  // (the issue identity rides payloads; a board makes board filters real)
  const userId = `ext-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@ext.test`}, true, false, now(), now())
  `)
  made.users.push(userId)
  const slug = `ext-${id8()}`
  const [team] = await db.insert(teams).values({ name: `Ext`, slug }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
  invalidateMembershipCaches()
  const clientId = `client-${id8()}`
  await db.execute(sql`
    INSERT INTO oauth2_clients (id, name, client_id, redirect_uris, token_endpoint_auth_method, disabled, created_at, updated_at)
    VALUES (${clientId}, 'Claude Code', ${clientId}, ARRAY['http://localhost/cb'], 'none', false, now(), now())
  `)
  made.clients.push(clientId)
  const token = `tok-${crypto.randomUUID()}`
  await db.execute(sql`
    INSERT INTO oauth2_access_tokens (id, token, client_id, authorization_code_id, user_id, scopes, expires_at, created_at)
    VALUES (${`at-${id8()}`}, ${hashOAuthToken(token)}, ${clientId}, ${clientId}, ${userId}, ARRAY['openid'], now() + interval '1 hour', now())
  `)
  await db.insert(mcpSignIns).values({ userId, clientId, authorizationCodeId: clientId, kind: `builtin`, teamIds: [team!.id] })
  const [board] = await db.insert(boards).values({ teamId: team!.id, name: `Core`, slug: `core-${id8()}`, prefix: `EV` }).returning({ id: boards.id })
  return { token, userId, clientId, teamId: team!.id, slug, boardId: board!.id }
}

function envelope(capabilities: Record<string, unknown>) {
  return {
    [protocol.metaKeys.protocolVersion]: MODERN,
    [protocol.metaKeys.clientInfo]: { name: `claude-code`, version: `2.1.332` },
    [protocol.metaKeys.clientCapabilities]: capabilities,
  }
}

const HOST = { extensions: { [EVENTS_EXTENSION]: {} } }

type Rpc = { result?: Record<string, any>; error?: { code: number; message: string; data?: unknown } }

let rpcId = 0
async function rpc(token: string, method: string, params: Record<string, unknown> = {}, capabilities: Record<string, unknown> = HOST): Promise<Rpc> {
  const message = { jsonrpc: `2.0`, id: ++rpcId, method, params: { ...params, _meta: envelope(capabilities) } }
  const headers: Record<string, string> = {
    authorization: `Bearer ${token}`,
    "content-type": `application/json`,
    accept: `application/json, text/event-stream`,
    "mcp-protocol-version": MODERN,
    "mcp-method": method,
  }
  const name = (params.name ?? params.taskId ?? params.uri) as string | undefined
  if (typeof name === `string`) headers[`mcp-name`] = name
  const response = await post({ request: new Request(`http://localhost/api/mcp`, { method: `POST`, headers, body: JSON.stringify(message) }) })
  const text = await response.text()
  const json = text.startsWith(`event:`) || text.includes(`\ndata:`) ? JSON.parse(text.split(`\n`).find((line) => line.startsWith(`data:`))!.slice(5)) : JSON.parse(text)
  return json as Rpc
}


async function emit(teamId: string, name: string, payload: Record<string, unknown>) {
  return db.transaction((tx) => emitEventInTx(tx, { teamId, name, payload, emittedBy: { server: true } }))
}

/** Reads SSE frames off a stream until `until` holds (or 10 s pass). */
/** events/poll until it returns rows (the horizon may lag, see above). */
async function pollUntil(token: string, params: Record<string, unknown>) {
  const deadline = Date.now() + 45_000
  for (;;) {
    const answer = await rpc(token, `events/poll`, params)
    if (answer.error || answer.result!.events.length > 0 || Date.now() > deadline) return answer
    // An empty page keeps the cursor at or before the rows still to come.
    await new Promise((resolve) => setTimeout(resolve, 100))
  }
}

/** Reads SSE frames off a stream until `until` holds; throws with what it
 *  saw after 45 s. #EXP-2701: ONE read is in flight per reader across calls
 *  (a timed-out `read()` raced and dropped used to swallow the next chunk,
 *  the very frame the test waited for), and a partial frame carries over. */
const readerState = new WeakMap<ReadableStreamDefaultReader<Uint8Array>, { buffer: string; pending: ReturnType<ReadableStreamDefaultReader<Uint8Array>[`read`]> | null; decoder: TextDecoder }>()
async function frames(reader: ReadableStreamDefaultReader<Uint8Array>, until: (all: any[]) => boolean): Promise<any[]> {
  let state = readerState.get(reader)
  if (!state) readerState.set(reader, (state = { buffer: ``, pending: null, decoder: new TextDecoder() }))
  const all: any[] = []
  const deadline = Date.now() + 45_000
  while (!until(all)) {
    if (Date.now() > deadline) throw new Error(`no matching SSE frame within 45 s; saw ${JSON.stringify(all.map((f) => f.method ?? Object.keys(f)))}`)
    state.pending ??= reader.read()
    const chunk = await Promise.race([state.pending, new Promise<null>((resolve) => setTimeout(() => resolve(null), 200))])
    if (!chunk) continue
    state.pending = null
    if (chunk.done) break
    state.buffer += state.decoder.decode(chunk.value, { stream: true })
    let at: number
    while ((at = state.buffer.indexOf(`\n\n`)) >= 0) {
      const frame = state.buffer.slice(0, at)
      state.buffer = state.buffer.slice(at + 2)
      const data = frame.split(`\n`).find((line) => line.startsWith(`data: `))
      if (data) all.push(JSON.parse(data.slice(6)))
    }
  }
  return all
}

afterAll(async () => {
  eventDispatcher.stop()
  if (!ready.ok) return
  if (made.clients.length) await db.execute(sql`DELETE FROM oauth2_clients WHERE client_id IN ${sql.raw(`('${made.clients.join(`','`)}')`)}`)
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`/api/mcp events (real db, #EXP-2678)`, () => {
  it(`server/discover declares the extension; events/list names the builtins and the team's own`, async () => {
    const w = await world()
    await emit(w.teamId, `ui-changed`, { screen: `home` })
    const discover = await rpc(w.token, `server/discover`)
    expect(discover.result!.capabilities.extensions[EVENTS_EXTENSION]).toEqual({ listChanged: true })
    const list = await rpc(w.token, `events/list`)
    expect(list.error).toBeUndefined()
    const byName = new Map((list.result!.events as any[]).map((d) => [d.name, d]))
    expect(byName.get(`issue.updated`)).toMatchObject({ delivery: [`poll`, `push`], inputSchema: { type: `object` }, payloadSchema: { type: `object` } })
    expect(byName.has(`ui-changed`)).toBe(true)
  })

  it(`events/poll: null = from now, then the new rows in order, filtered by board`, async () => {
    const w = await world()
    const first = await rpc(w.token, `events/poll`, { name: `issue.updated`, arguments: { boardId: w.boardId }, cursor: null })
    expect(first.result).toMatchObject({ resultType: `complete`, events: [], truncated: false, hasMore: false })
    const other = crypto.randomUUID()
    const a = await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: w.boardId, fields: [`title`] })
    await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: other, fields: [`title`] })
    const b = await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: w.boardId, fields: [`priority`] })
    // #EXP-3036: a page of one says hasMore only once BOTH rows are below the
    // horizon; with just the first one there, hasMore false is the right answer.
    await eventsVisible([a.txId, b.txId])
    const next = await pollUntil(w.token, { name: `issue.updated`, arguments: { boardId: w.boardId }, cursor: first.result!.cursor, maxEvents: 1 })
    expect(next.result!.events.map((e: any) => e.eventId)).toEqual([a.id])
    expect(next.result!.hasMore).toBe(true)
    const rest = await pollUntil(w.token, { name: `issue.updated`, arguments: { boardId: w.boardId }, cursor: next.result!.cursor })
    expect(rest.result!.events.map((e: any) => e.eventId)).toEqual([b.id])
    expect(rest.result!.events[0]).toMatchObject({ name: `issue.updated`, data: { fields: [`priority`] } })
    expect(typeof rest.result!.events[0].timestamp).toBe(`string`)
    const again = await rpc(w.token, `events/poll`, { name: `issue.updated`, arguments: { boardId: w.boardId }, cursor: rest.result!.cursor })
    expect(again.result!.events).toEqual([])
  })

  it(`refusals: a malformed cursor, an unknown name, a team the caller cannot see`, async () => {
    const w = await world()
    const bad = await rpc(w.token, `events/poll`, { name: `issue.updated`, arguments: {}, cursor: `nope` })
    expect(bad.error!.code).toBe(EVENTS_ERRORS.invalidParams)
    const unknown = await rpc(w.token, `events/poll`, { name: `never.emitted.${id8()}`, arguments: {}, cursor: null })
    expect(unknown.error!.code).toBe(EVENTS_ERRORS.notFound)
    const stranger = await world()
    const foreign = await rpc(w.token, `events/poll`, { name: `issue.updated`, arguments: { teamId: stranger.teamId }, cursor: null })
    expect(foreign.error!.code).toBe(EVENTS_ERRORS.forbidden)
    const badArgs = await rpc(w.token, `events/poll`, { name: `issue.updated`, arguments: { board: 1 }, cursor: null })
    expect(badArgs.error!.code).toBe(EVENTS_ERRORS.invalidParams)
  })

  it(`events/stream: active first, then a committed row live, each frame carrying the subscription id`, async () => {
    const w = await world()
    const message = { jsonrpc: `2.0`, id: 77, method: `events/stream`, params: { name: `issue.updated`, arguments: { boardId: w.boardId }, cursor: null, heartbeatMs: 5000, _meta: envelope(HOST) } }
    const abort = new AbortController()
    const response = await post({
      request: new Request(`http://localhost/api/mcp`, {
        method: `POST`,
        signal: abort.signal,
        headers: { authorization: `Bearer ${w.token}`, "content-type": `application/json`, accept: `application/json, text/event-stream`, "mcp-protocol-version": MODERN, "mcp-method": `events/stream`, "mcp-name": `issue.updated` },
        body: JSON.stringify(message),
      }),
    })
    expect(response.headers.get(`content-type`)).toContain(`text/event-stream`)
    const reader = response.body!.getReader()
    const opened = await frames(reader, (all) => all.length >= 1)
    expect(opened[0]).toMatchObject({ method: `notifications/events/active`, params: { truncated: false, heartbeatMs: 5000, _meta: { [SUBSCRIPTION_ID_META]: 77 } } })
    const row = await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: w.boardId, fields: [`title`] })
    await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: crypto.randomUUID(), fields: [`title`] })
    const live = await frames(reader, (all) => all.some((f) => f.method === `notifications/events/event`))
    const event = live.find((f) => f.method === `notifications/events/event`)
    expect(event.params).toMatchObject({ eventId: row.id, name: `issue.updated`, _meta: { [SUBSCRIPTION_ID_META]: 77 } })
    expect(typeof event.params.cursor).toBe(`string`)
    abort.abort()
    await reader.cancel().catch(() => {})
  })

  it(`events/stream refuses an invalid subscription with a JSON-RPC error and no stream`, async () => {
    const w = await world()
    const answer = await rpc(w.token, `events/stream`, { name: `issue.updated`, arguments: { board: 1 }, cursor: null })
    expect(answer.error!.code).toBe(EVENTS_ERRORS.invalidParams)
  })
})
