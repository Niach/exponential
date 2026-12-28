// #VAPP-181: the app tool BROKER behind `/api/mcp/apps`, the ONE global
// endpoint of every app's exposed MCP tools (@exp/emcp exposes.json +
// access.json + upstream.json; the package format: eUI `exposes`, #VAPP-180).
// The gate (gate.ts) authenticates; this resolves the caller's `apps` grant
// (one team, all apps or a list, read | full), lists the head versions'
// `exposes` as `<app>__<tool>` filtered by grant ∩ member policy ∩ the tool's
// level, and runs a call as the CALLING member: a records query/write of the
// app's own kind, a granted non-destructive `exponential.<noun>.<op>`, or an
// upstream MCP tool with the member's own vaulted credential (a missing link
// answers a connect URL). Every result carries `_meta` provenance; nothing
// chains: one call runs exactly one binding of one app.
// #VAPP-327: an app with a format 7 envelope is read from `apps.express`
// (`publishedReader`): its records read exposes (`body.exposes`) run as
// before, and each exposed ACTION is a tool whose call runs the engine as
// the member (origin `agent`), or, when it is one call of a team MCP
// server's tool (the converter's upstream expose), that tool.
import { currentSpace, SPACE_KEY_MESSAGE } from "@/lib/spaces/context"
import { createHash } from "node:crypto"
import { Client } from "@modelcontextprotocol/client"
import { InMemoryTransport, ProtocolError, ProtocolErrorCode, Server, type CallToolResult, type Tool } from "@modelcontextprotocol/server"
import { and, arrayContains, eq, isNull, or, sql } from "drizzle-orm"
import { actionGrantable, canonicalAction, grantAllows, parseActionName } from "@exp/domain-contract/app-actions"
import { nounCall } from "@exp/mcp-apps/tool-names"
import {
  effectiveAccess,
  grantErrors,
  toolVisible,
  type Grant,
  type GrantAccess,
  type GrantKind,
  type Level,
} from "@exp/emcp/access"
import type { CallOutcome } from "@exp/emcp/audit"
import {
  listToolNames,
  PROVENANCE_KEYS,
  provenanceMeta,
  resolveArgs,
  runVia,
  upstreamCallError,
  validateExposes,
  type ActionRun,
  type AgentRun,
  type Expose,
  type RecordsRun,
  type UpstreamRun,
} from "@exp/emcp/exposes"
import { UPSTREAM_DEVICE, UPSTREAM_ERRORS } from "@exp/emcp/upstream"
import { db } from "@/db/connection"
import { apps, mcpGrants, teamMembers, teams } from "@/db/schema"
import { teamAppLevels } from "@/lib/apps/app-access-level"
import type { EmcpCaller, ServeOptions, ToolProvider } from "@/lib/emcp/gate"
import { resolveMcpToolGates } from "@/lib/emcp/gates"
import { jsonResponse } from "@/lib/emcp/helpers"
import { buildMcpAccess } from "@/lib/emcp/scope"
import { createExponentialMcpServer, type McpUser } from "@/lib/emcp/server"
import { resolveForLaunch } from "@/lib/emcp/upstream/credentials"
import { callUpstreamTool } from "@/lib/emcp/upstream/mcp-client"
import { callOnDevice, loadRoutedServer, routeServer } from "@/lib/emcp/upstream/device-call"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { requestViaApp } from "@/lib/emcp/via-app"
import { fillQueryTemplates } from "@exponential_app/eui/host/query"
import { handOff } from "@/lib/apps/agent-handoff"
import { commitRecordBatch, getAppRecord, listRecords, queryIssuesText, readAppRecordRows, readRefLookups, serverRecordsValue, teamMemberNames, runToday, teamToday, upsertRecord } from "@/lib/apps/records-service"
import { actionTools, engineRunnable, publishedReader, readerExposes, readerPackage, readerUpstreams, type ActionTool } from "@/lib/apps/app-reader"
import { hostArgs, type StoredRow } from "@exp/eengine/express-host"
import type { Invocation } from "@exp/eengine/express"
import { runExpressAction, type ExpressApp, type ExpressRunResult } from "@exp/eengine/express-run"

/** The short error codes a broker answer starts with (`<code>: <words>`),
 * and how the audit reads each (@exp/emcp audit.json `callStatus`). */
export const BROKER_ERRORS: Record<string, CallOutcome> = {
  invalidArguments: { invalid: true },
  notGranted: { denied: true },
  accessTooLow: { denied: true },
  destructive: { denied: true },
  [UPSTREAM_ERRORS.missing]: { upstreamError: true },
  [UPSTREAM_ERRORS.disconnected]: { upstreamError: true },
  [UPSTREAM_ERRORS.failed]: { upstreamError: true },
  // #VAPP-239: another member's device is never spent.
  [UPSTREAM_DEVICE.errors.notOwner]: { denied: true },
  toolError: { error: true },
  // #VAPP-236: an agent hand-off's refusals.
  rateLimited: { denied: true },
  agentMissing: { denied: true },
}

/** The `mcp_grants` row a request runs under, as @exp/emcp reads it. */
export async function appsGrantFor(userId: string, clientId: string): Promise<Grant | null> {
  const [row] = await db
    .select({
      kind: mcpGrants.kind,
      allTeams: mcpGrants.allTeams,
      teamIds: mcpGrants.teamIds,
      boardIds: mcpGrants.boardIds,
      allApps: mcpGrants.allApps,
      appIds: mcpGrants.appIds,
      access: mcpGrants.access,
    })
    .from(mcpGrants)
    .where(and(eq(mcpGrants.userId, userId), eq(mcpGrants.clientId, clientId), eq(mcpGrants.kind, `apps`)))
    .limit(1)
  return row ? { ...row, kind: row.kind as GrantKind, access: row.access as GrantAccess } : null
}

/** A first-party credential (cookie, session bearer, `expu_` key) names its
 * team with `?team=<id|slug>` and reaches every app of it at Full, within
 * what the credential itself reaches. */
async function firstPartyGrant(caller: EmcpCaller, request: Request): Promise<Grant | null> {
  const ref = new URL(request.url).searchParams.get(`team`)?.trim()
  if (!ref) return null
  const isUuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(ref)
  const [team] = await db
    .select({ id: teams.id })
    .from(teams)
    // #EXP-2767: a previous slug names the team too; a current one wins.
    .where(isUuid ? eq(teams.id, ref) : or(eq(teams.slug, ref), arrayContains(teams.previousSlugs, [ref])))
    .orderBy(sql`(${teams.slug} = ${ref}) DESC`)
    .limit(1)
  if (!team) return null
  if (!caller.access.full && !caller.access.visibleTeamIds.has(team.id)) return null
  return { kind: `apps`, allTeams: false, teamIds: [team.id], boardIds: [], allApps: true, appIds: [], access: `full` }
}

/** The caller's apps grant, or null (a token without one, a first-party
 * credential without `?team=`). */
export async function resolveAppsGrant(caller: EmcpCaller, request: Request): Promise<Grant | null> {
  const grant = caller.clientId ? await appsGrantFor(caller.user.id, caller.clientId) : await firstPartyGrant(caller, request)
  return grant && grantErrors(grant).length === 0 ? grant : null
}

export interface BrokerApp {
  id: string
  slug: string
  name: string
  icon: string | null
  color: string | null
  teamId: string
  grantedTools: string[]
  upstreams: string[]
  level: Level
  /** The package's named `queries` (#VAPP-216: a list run's `query`). */
  queries?: Record<string, unknown>
  /** #VAPP-327: the published format 7 app (its exposed actions run on the engine). */
  express?: ExpressApp | null
}

/** One listed tool: its qualified name, its app and its binding. */
export interface BrokerTool {
  name: string
  app: BrokerApp
  expose: Expose
  /** #VAPP-327: an exposed format 7 action (`actionTools`): the engine runs it. */
  action?: ActionTool
}

/** An action binding's operation, when the broker may list it: granted on
 * the app (VAPP-120), grantable, and never another app's (`apps` noun:
 * the broker never chains tools across apps). */
function actionListable(app: BrokerApp, action: string): boolean {
  const target = parseActionName(action)
  if (!target || target.tool === `exponential_apps`) return false
  return actionGrantable(action) && app.grantedTools.some((granted) => canonicalAction(granted) === canonicalAction(action))
}

/** The member's policy per app of a team (Settings › MCP Access, #VAPP-183):
 * app id → level (#FEED-242: the row, else creator/owner Full, else the
 * app's default; `memberPolicy`). */
export async function memberPolicies(userId: string, teamId: string): Promise<Map<string, Level>> {
  return teamAppLevels(db, userId, teamId)
}

/** The tools a grant shows, in listing order (apps by slug), filtered by
 * the member's policy (#VAPP-183) and without the tools an owner switched
 * off. */
export async function brokerTools(
  userId: string,
  grant: Grant
): Promise<{ teamId: string; teamSlug: string; tools: BrokerTool[] }> {
  const teamId = grant.teamIds[0]!
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, teamId)).limit(1)
  const [member] = await db
    .select({ role: teamMembers.role })
    .from(teamMembers)
    .where(and(eq(teamMembers.teamId, teamId), eq(teamMembers.userId, userId)))
    .limit(1)
  const rows = await db
    .select({
      id: apps.id,
      slug: apps.slug,
      name: apps.name,
      icon: apps.icon,
      color: apps.color,
      teamId: apps.teamId,
      package: apps.package,
      draftPackage: apps.draftPackage,
      express: apps.express,
      grantedTools: apps.grantedTools,
      disabledTools: apps.mcpDisabledTools,
    })
    .from(apps)
    .where(and(eq(apps.teamId, teamId), isNull(apps.deletedAt)))
  const policies = await memberPolicies(userId, teamId)
  const listed: { app: BrokerApp; exposes: Expose[]; actions: Map<string, ActionTool>; disabled: Set<string> }[] = []
  for (const row of rows) {
    // #VAPP-327: the published envelope, else the format 6 package.
    const reader = publishedReader(row)
    const pkg = readerPackage(reader) as { records?: Record<string, unknown>; queries?: unknown }
    const upstreams = readerUpstreams(reader)
    const bindings = readerExposes(reader)
    // Saved packages were validated; a binding that no longer is (a stale
    // row) is simply not offered.
    const broken = new Set(validateExposes(bindings, { kinds: Object.keys(pkg.records ?? {}), upstreams }).map((e) => e.index))
    const exposes = broken.has(null) ? [] : bindings.filter((_, i) => !broken.has(i))
    const taken = new Set(exposes.map((e) => e.name))
    const actions = new Map(actionTools(reader).filter((t) => !taken.has(t.expose.name)).map((t) => [t.expose.name, t]))
    if (exposes.length === 0 && actions.size === 0) continue
    const level = effectiveAccess({ grant, appId: row.id, teamId: row.teamId, appDeleted: false, role: member?.role ?? null, policy: policies.get(row.id) ?? null })
    listed.push({
      app: { id: row.id, slug: row.slug, name: row.name, icon: row.icon, color: row.color, teamId: row.teamId, grantedTools: row.grantedTools, upstreams, level, queries: isPlainObject(pkg.queries) ? pkg.queries : undefined, express: reader?.express ?? null },
      exposes: [...exposes, ...[...actions.values()].map((t) => t.expose)],
      actions,
      disabled: new Set(row.disabledTools),
    })
  }
  // Names over every offered binding (stable whatever this caller sees),
  // then only what this caller may see.
  const bySlug = new Map(listed.map((l) => [l.app.slug, l]))
  const tools: BrokerTool[] = []
  for (const named of listToolNames(listed.map((l) => ({ slug: l.app.slug, exposes: l.exposes })))) {
    const entry = bySlug.get(named.app)!
    const expose = entry.exposes.find((e) => e.name === named.tool)!
    const action = entry.actions.get(expose.name)
    if (entry.disabled.has(expose.name)) continue
    if (!toolVisible(entry.app.level, expose.access)) continue
    if (!action && runVia(expose.run) === `action` && !actionListable(entry.app, (expose.run as ActionRun).action)) continue
    tools.push({ name: named.name, app: entry.app, expose, ...(action ? { action } : {}) })
  }
  return { teamId, teamSlug: team?.slug ?? ``, tools }
}

/** A listed tool as MCP's tools/list shows it: the version's frozen words,
 * the input schema, the read-only/destructive hints, the provenance. */
export function toolDefinition(tool: BrokerTool): Tool {
  const via = runVia(tool.expose.run)
  return {
    name: tool.name,
    title: tool.expose.title,
    description: tool.expose.description,
    inputSchema: tool.expose.input as Tool[`inputSchema`],
    annotations: {
      title: tool.expose.title,
      readOnlyHint: tool.expose.access === `read`,
      destructiveHint: false,
      openWorldHint: via === `upstream`,
    },
    _meta: provenanceMeta(tool.app.slug, tool.expose),
  }
}

/** A stable hash of what a caller is shown: a new head version, a trashed
 * app, a grant or policy change moves it (`notifications/tools/list_changed`). */
export function toolsFingerprint(tools: readonly BrokerTool[]): string {
  return createHash(`sha256`).update(JSON.stringify(tools.map(toolDefinition))).digest(`hex`)
}

const json = (value: unknown) => JSON.stringify(value)

function answer(tool: BrokerTool, value: unknown): CallToolResult {
  return {
    content: [{ type: `text`, text: json(value) }],
    structuredContent: (value && typeof value === `object` && !Array.isArray(value) ? value : { value }) as Record<string, unknown>,
    _meta: provenanceMeta(tool.app.slug, tool.expose),
  }
}

/** A broker refusal or failure: `<code>: <words>`, the provenance kept. */
export function brokerError(tool: BrokerTool, code: string, words: string): CallToolResult {
  return { isError: true, content: [{ type: `text`, text: `${code}: ${words}` }], _meta: provenanceMeta(tool.app.slug, tool.expose) }
}

function withProvenance(tool: BrokerTool, result: Record<string, unknown>): CallToolResult {
  const meta = result._meta && typeof result._meta === `object` ? (result._meta as Record<string, unknown>) : {}
  return { ...(result as CallToolResult), _meta: { ...meta, ...provenanceMeta(tool.app.slug, tool.expose) } }
}

/** The call's arguments against the tool's input schema: an object holding
 * every `required` key. Null = fine, else the words. */
export function argumentsError(expose: Expose, args: unknown): string | null {
  if (args === null || typeof args !== `object` || Array.isArray(args)) return `arguments are an object`
  const missing = (expose.input.required ?? []).filter((key) => !Object.prototype.hasOwnProperty.call(args, key))
  return missing.length > 0 ? `missing ${missing.join(`, `)}` : null
}

export interface BrokerContext {
  user: McpUser
  request: Request
  teamId: string
  teamSlug: string
  /** #VAPP-236: an agent run's brief source (default `tool <name>`) and
   *  the record it is about (an automation's record trigger). */
  handoff?: { source: string; ref?: { kind: string; id: string } | null }
}

const isPlainObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** The keys of a records run that are not query keys. */
const RUN_ONLY_KEYS = new Set([`op`, `kind`, `id`, `data`, `query`])

/** A call's input as `${name}` template params (a named query's own
 *  templates): strings as-is, numbers and booleans printed, the rest JSON. */
const templateParams = (input: Record<string, unknown>): Record<string, string> =>
  Object.fromEntries(
    Object.entries(input)
      .filter(([, v]) => v !== undefined && v !== null)
      .map(([k, v]) => [k, typeof v === `string` ? v : typeof v === `number` || typeof v === `boolean` ? String(v) : JSON.stringify(v)])
  )

/** #VAPP-216 (Q4): a records list run → the Q1 JSON query + the jsonb
 *  containment prefilter. `query: "<name>"` starts from the package's named
 *  query (its `${param}` templates filled from the call's input); every
 *  other key of the run (resolved: `${input.x}`) is a query key and wins.
 *  `where` as an object = containment (the server's prefilter, as before);
 *  as a list = the query's conditions. */
export function listQuery(tool: BrokerTool, input: Record<string, unknown>): { query: Record<string, unknown>; contains: Record<string, unknown> } | { code: string; error: string } {
  const run = (tool.expose.run as RecordsRun).records as Record<string, unknown>
  let query: Record<string, unknown> = {}
  if (run.query !== undefined) {
    const named = typeof run.query === `string` ? tool.app.queries?.[run.query] : undefined
    if (!isPlainObject(named)) return { code: `toolError`, error: `the app has no query ${JSON.stringify(run.query)}` }
    query = fillQueryTemplates(named, templateParams(input)) as Record<string, unknown>
  }
  const own = Object.fromEntries(Object.entries(run).filter(([key]) => !RUN_ONLY_KEYS.has(key)))
  const resolved = resolveArgs(own, input) as Record<string, unknown>
  let contains: Record<string, unknown> = {}
  if (isPlainObject(resolved.where)) {
    contains = resolved.where
    delete resolved.where
  }
  query = { ...query, ...resolved }
  if (query.from === undefined || query.from === null) query.from = run.kind
  return { query, contains }
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

async function runRecords(ctx: BrokerContext, tool: BrokerTool, input: Record<string, unknown>): Promise<CallToolResult> {
  const run = (tool.expose.run as RecordsRun).records
  const resolved = resolveArgs({ id: run.id, data: run.data }, input) as { id?: unknown; data?: unknown }
  // #VAPP-193: every read and write runs through the records service.
  const app = { id: tool.app.id, teamId: tool.app.teamId }
  if (run.op === `get`) {
    if (typeof resolved.id !== `string` || !UUID.test(resolved.id)) return brokerError(tool, `invalidArguments`, `a record id is a uuid`)
    const row = await getAppRecord(app, run.kind, resolved.id, ctx.user.id)
    return row ? answer(tool, { record: row }) : brokerError(tool, `toolError`, `record not found`)
  }
  if (run.op === `list`) {
    const built = listQuery(tool, input)
    if (`error` in built) return brokerError(tool, built.code, built.error)
    const { rows, truncated } = await readAppRecordRows(app, run.kind, built.contains, ctx.user.id)
    const lookups = await readRefLookups(app, run.kind, built.query, rows, ctx.user.id)
    const out = serverRecordsValue(rows, run.kind, built.query, { me: ctx.user.id, names: await teamMemberNames(app.teamId), today: await teamToday(app.teamId), ...lookups })
    if (out.value === null) return brokerError(tool, `invalidArguments`, `the query is invalid: ${queryIssuesText(out.issues)}`)
    return answer(tool, truncated ? { ...out.value, truncated } : out.value)
  }
  // upsert: the records service's own validation, quota and patch merge.
  if (!resolved.data || typeof resolved.data !== `object` || Array.isArray(resolved.data)) return brokerError(tool, `invalidArguments`, `data is an object`)
  if (resolved.id !== undefined && (typeof resolved.id !== `string` || !UUID.test(resolved.id))) return brokerError(tool, `invalidArguments`, `a record id is a uuid`)
  try {
    const out = await upsertRecord(ctx.user.id, { id: tool.app.id }, {
      kind: run.kind,
      data: resolved.data as Record<string, unknown>,
      recordId: resolved.id as string | undefined,
      // VAPP-229: the app's own exposed tool created it = "via <app>".
      viaAppId: tool.app.id,
    })
    return answer(tool, { id: out.id, created: out.created })
  } catch (e) {
    return brokerError(tool, `toolError`, e instanceof Error ? e.message.slice(0, 500) : `the write failed`)
  }
}

/** One of Exponential's own tools, run in-process as the member, confined to
 * the grant's team (the same handlers, checks and attribution as /api/mcp). */
export async function callExponentialTool(ctx: BrokerContext, appId: string, name: string, args: Record<string, unknown>): Promise<Record<string, unknown>> {
  const access = buildMcpAccess({ allTeams: false, teamIds: [ctx.teamId], boardIds: [] }, new Map())
  const gates = await resolveMcpToolGates(ctx.user.id, access, null)
  // #VAPP-186: what this run writes reads "via <app>".
  const server = createExponentialMcpServer(ctx.user, requestViaApp(ctx.request, appId), access, null, gates)
  const [clientSide, serverSide] = InMemoryTransport.createLinkedPair()
  const client = new Client({ name: `exponential-apps-broker`, version: `1.0.0` })
  try {
    await server.connect(serverSide)
    await client.connect(clientSide)
    return (await client.callTool({ name, arguments: args })) as Record<string, unknown>
  } finally {
    await client.close().catch(() => {})
    await server.close().catch(() => {})
  }
}

async function runAction(ctx: BrokerContext, tool: BrokerTool, input: Record<string, unknown>): Promise<CallToolResult> {
  const run = tool.expose.run as ActionRun
  const args = (resolveArgs(run.args ?? {}, input) ?? {}) as Record<string, unknown>
  if (!actionListable(tool.app, run.action) || !grantAllows(tool.app.grantedTools, run.action, args)) {
    return brokerError(tool, `notGranted`, `${run.action} is not granted on ${tool.app.name} (a team owner grants it on the app's settings page; a destructive call never runs)`)
  }
  const target = parseActionName(run.action)!
  try {
    // #VAPP-293: a write op runs on the noun's `_write` twin.
    const call = nounCall(target.tool, target.op ? { ...args, op: target.op } : args)
    const result = await callExponentialTool(ctx, tool.app.id, call.name, call.args)
    return withProvenance(tool, result)
  } catch (e) {
    return brokerError(tool, `toolError`, e instanceof Error ? e.message.slice(0, 500) : `the operation failed`)
  }
}

function connectUrl(ctx: BrokerContext): string {
  return `${appBaseUrl()}/t/${ctx.teamSlug}/settings/mcp`
}

/** `resolved` = the call's args already computed (#VAPP-327: an exposed
 *  format 7 action's CEL args), else the binding's templates over `input`. */
async function runUpstream(ctx: BrokerContext, tool: BrokerTool, input: Record<string, unknown>, resolved?: Record<string, unknown>): Promise<CallToolResult> {
  const run = tool.expose.run as UpstreamRun
  const args = resolved ?? ((resolveArgs(run.args ?? {}, input) ?? {}) as Record<string, unknown>)
  // #VAPP-254: the app's mapping, else exactly that name; messages and
  // provenance name the REAL server.
  const server = tool.app.upstreams.includes(run.upstream) ? await loadRoutedServer(ctx.teamId, run.upstream, tool.app.id) : null
  if (!server) return brokerError(tool, UPSTREAM_ERRORS.missing, `no team MCP server fills ${run.upstream} (an owner picks one on the app's Settings or adds it under Settings › MCP: ${connectUrl(ctx)})`)
  const realServer = { [PROVENANCE_KEYS.upstream]: server.name }
  // #VAPP-239 (M2): a device-routed server runs on its owner's device.
  const route = routeServer(server, ctx.user.id)
  if (`error` in route) return brokerError(tool, route.error, route.message)
  if (route.route === `device`) {
    const out = await callOnDevice({
      userId: ctx.user.id,
      server: server as typeof server & { device: NonNullable<typeof server.device> },
      tool: run.tool,
      args,
      veto: { kind: `call`, access: tool.expose.access },
    })
    if (`result` in out) {
      const result = withProvenance(tool, out.result as CallToolResult)
      result._meta = { ...(result._meta ?? {}), ...realServer, [PROVENANCE_KEYS.device]: server.device!.label }
      return result
    }
    return brokerError(tool, out.error, out.error === UPSTREAM_ERRORS.disconnected ? `${out.message}: ${connectUrl(ctx)}` : out.message)
  }
  const launch = await resolveForLaunch(db, { userId: ctx.user.id, teamIds: [ctx.teamId], serverIds: [server.id] })
  const entry = launch.servers[0]
  if (!entry?.url) {
    return brokerError(tool, UPSTREAM_ERRORS.disconnected, `connect your ${server.name} account first: ${connectUrl(ctx)}`)
  }
  const headers = Object.fromEntries(entry.headers.map((h) => [h.name, h.value]))
  const called = await callUpstreamTool(entry.url, headers, run.tool, args, (annotations) => upstreamCallError(tool.expose, annotations))
  if (called.ok) {
    const result = withProvenance(tool, called.result)
    result._meta = { ...(result._meta ?? {}), ...realServer }
    return result
  }
  if (called.reason === `vetoed`) return brokerError(tool, called.error, `${server.name}'s ${run.tool} says it is ${called.error === `destructive` ? `destructive` : `not read-only`}: this tool does not run it`)
  if (called.reason === `refused`) return brokerError(tool, UPSTREAM_ERRORS.disconnected, `${server.name} refused your connection; reconnect: ${connectUrl(ctx)}`)
  return brokerError(tool, UPSTREAM_ERRORS.failed, `${server.name}: ${called.error}`)
}

/** #VAPP-236 (A2): hand the input to a team agent as the member. */
async function runAgent(ctx: BrokerContext, tool: BrokerTool, input: Record<string, unknown>): Promise<CallToolResult> {
  const out = await handOff({
    app: tool.app,
    userId: ctx.user.id,
    run: tool.expose.run as AgentRun,
    input,
    source: ctx.handoff?.source ?? `tool ${tool.expose.name}`,
    ref: ctx.handoff?.ref ?? null,
  })
  return `sessionId` in out ? answer(tool, { sessionId: out.sessionId }) : brokerError(tool, out.code, out.error)
}

/** Run one listed tool for the member. */
export async function runBrokerTool(ctx: BrokerContext, tool: BrokerTool, args: unknown): Promise<CallToolResult> {
  const invalid = argumentsError(tool.expose, args ?? {})
  if (invalid) return brokerError(tool, `invalidArguments`, invalid)
  const input = (args ?? {}) as Record<string, unknown>
  if (tool.action) return runExposedAction(ctx, tool, tool.action, input)
  const via = runVia(tool.expose.run)
  if (via === `records`) return runRecords(ctx, tool, input)
  if (via === `action`) return runAction(ctx, tool, input)
  if (via === `agent`) return runAgent(ctx, tool, input)
  return runUpstream(ctx, tool, input)
}

// ── #VAPP-327: format 7 actions on the server ──────────────────────────────

/** The app's rows one engine run reads, as its runner may read them. */
const RUN_ROWS_MAX = 5_000

export interface ServerActionRun {
  app: { id: string; teamId: string; grantedTools: string[] }
  express: ExpressApp
  /** Who the run acts as (a member for a tool, the sponsor for an automation). */
  userId: string
  action: string
  args: Record<string, unknown>
  origin: Invocation[`origin`]
  /** The commit's idempotency key (#VAPP-357); absent = a fresh one. */
  writeId?: string
  /** The in-process MCP context its `exponential` calls run in. */
  ctx: BrokerContext
}

/** One format 7 action run on the SERVER (an exposed tool, an automation,
 *  an app handler): the engine over the app's rows as `userId` reads them,
 *  its writes committed as ONE `apps.records.batch` as `userId` reading
 *  "via <app>", its `exponential` calls only what an owner granted the app
 *  (a call nobody granted refuses the whole run: `notGranted`), run as
 *  `userId` after the commit. `ui` effects are a screen's: dropped. */
export async function runServerAction(run: ServerActionRun): Promise<ExpressRunResult & { message?: string }> {
  const { serverEngine } = await import(`@/lib/apps/express-migrate/engine-check`)
  const listed = await listRecords(run.userId, { id: run.app.id }, { limit: RUN_ROWS_MAX, offset: 0 })
  const rows = listed.records as unknown as StoredRow[]
  const today = await runToday(run.app.teamId, run.userId)
  let message: string | undefined
  const result = await runExpressAction(engineRunnable(run.express), run.app.id, run.action, run.args, {
    engine: await serverEngine(),
    rows,
    origin: run.origin,
    device: `server`,
    commit: async (writes, writeId) => {
      await commitRecordBatch(run.userId, { id: run.app.id }, writes, db, writeId, `action`, run.app.id)
    },
    ui: () => {},
    ...(run.writeId ? { writeId: () => run.writeId! } : {}),
    failed: (words) => {
      message = words
    },
    gate: async (call) => (actionGrantable(call.function) && grantAllows(run.app.grantedTools, call.function, call.args) ? null : `notGranted`),
    call: async (call) => {
      const target = parseActionName(call.function)
      if (!target) throw new Error(`unknown function ${call.function}`)
      const routed = nounCall(target.tool, target.op ? { ...call.args, op: target.op } : call.args)
      const answer = await callExponentialTool(run.ctx, run.app.id, routed.name, routed.args)
      if (answer.isError) throw new Error(String((answer.content as Array<{ text?: string }> | undefined)?.[0]?.text ?? `the call failed`).slice(0, 500))
      const text = (answer.content as Array<{ type: string; text?: string }> | undefined)?.find((c) => c.type === `text`)?.text
      try {
        return answer.structuredContent ?? (text ? JSON.parse(text) : null)
      } catch {
        return text ?? null
      }
    },
    inputs: () => ({ today, me: run.userId }),
  }).catch((e: unknown) => ({ error: e instanceof Error ? e.message : String(e) }) as ExpressRunResult)
  return `ok` in result ? result : { ...result, message: message ?? result.error }
}

/** An engine value (its JSON form) → the format 6 JSON form a tool gets. */
const storedValue = (type: string, v: unknown): unknown => {
  const t = type.replace(/\?$/, ``)
  if ((t === `Dec` || t === `Money`) && typeof v === `string`) return Number(v)
  if (t.startsWith(`List<`) && Array.isArray(v)) return v.map((x) => storedValue(t.slice(5, -1), x))
  return v
}

/** #VAPP-327: one exposed format 7 action for the member: the engine (origin
 *  `agent`), or its one team MCP server call with the args the engine
 *  evaluates over the params. */
async function runExposedAction(ctx: BrokerContext, tool: BrokerTool, action: ActionTool, input: Record<string, unknown>): Promise<CallToolResult> {
  const express = tool.app.express
  if (!express) return brokerError(tool, `toolError`, `the app is not published`)
  if (action.upstream) {
    const { serverEngine } = await import(`@/lib/apps/express-migrate/engine-check`)
    const engine = await serverEngine()
    const def = (express.engineBody.actions as Record<string, { params?: { name: string; type: string }[] }>)[action.action]
    const params = def?.params ?? []
    const today = await teamToday(tool.app.teamId)
    const engineArgs = hostArgs({ body: express.body, action: action.action, args: input, inputs: { now: new Date().toISOString(), me: ctx.user.id, ...(today ? { today } : {}) } })
    const env = Object.fromEntries(params.map((p) => [p.name, { type: p.type, value: engineArgs[p.name] ?? null }]))
    const args: Record<string, unknown> = {}
    for (const [key, expr] of Object.entries(action.upstream.args)) {
      const out = engine.eval({ expr, env })
      if (`error` in out) return brokerError(tool, `invalidArguments`, `${key}: ${out.error}`)
      if (out.value !== null) args[key] = storedValue(out.type, out.value)
    }
    return runUpstream(ctx, tool, input, args)
  }
  const out = await runServerAction({ app: tool.app, express, userId: ctx.user.id, action: action.action, args: input, origin: `agent`, ctx })
  if (`ok` in out) {
    const changes = out.writes.map((w) => (w.op === `delete` ? { op: `delete`, id: w.id } : { op: w.id ? `update` : `create`, kind: w.kind, id: w.id ?? w.newId }))
    return answer(tool, { ok: true, changes })
  }
  if (out.message === `notGranted`) return brokerError(tool, `notGranted`, `${action.action} calls an operation that is not granted on ${tool.app.name} (a team owner grants it on the app's settings page)`)
  return brokerError(tool, `toolError`, (out.message ?? out.error).slice(0, 500))
}

const errorText = (result: { content?: unknown }): string => {
  const first = Array.isArray(result.content) ? (result.content.find((c) => c && typeof c === `object` && (c as { type?: unknown }).type === `text`) as { text?: unknown } | undefined) : undefined
  return typeof first?.text === `string` ? first.text : ``
}

/** An app call's audit outcome + code from its JSON-RPC response. */
export function classifyAppToolResponse(response: unknown): { outcome: CallOutcome; error: string | null } {
  if (!response || typeof response !== `object`) return { outcome: { error: true }, error: `noAnswer` }
  const r = response as { result?: unknown; error?: { code?: unknown; message?: unknown } }
  if (r.error) {
    const unknown = r.error.code === ProtocolErrorCode.InvalidParams && typeof r.error.message === `string` && /Tool \S+ not found/.test(r.error.message)
    return unknown ? { outcome: { denied: true }, error: `unknownTool` } : { outcome: { error: true }, error: `rpcError` }
  }
  const result = (r.result && typeof r.result === `object` ? r.result : {}) as { isError?: unknown; content?: unknown; _meta?: Record<string, unknown> }
  if (result.isError !== true) return { outcome: {}, error: null }
  const code = errorText(result).match(/^([A-Za-z]+): /)?.[1]
  if (code && BROKER_ERRORS[code]) return { outcome: BROKER_ERRORS[code]!, error: code }
  // An upstream's own error answer, passed through.
  if (result._meta?.[PROVENANCE_KEYS.via] === `upstream`) return { outcome: { upstreamError: true }, error: UPSTREAM_ERRORS.failed }
  return { outcome: { error: true }, error: `toolError` }
}

const noGrant = () =>
  jsonResponse(403, {
    jsonrpc: `2.0`,
    error: {
      code: -32000,
      message: `This connection has no apps grant: reconnect it and pick a team and its apps on the consent page (a first-party key names its team with ?team=<slug>).`,
    },
    id: null,
  })

/** The MCP server of one request: tools/list and tools/call over the
 * caller's broker tools. */
export function createAppsMcpServer(ctx: BrokerContext, tools: readonly BrokerTool[]): Server {
  const server = new Server(
    { name: `exponential-apps`, version: `0.1.0` },
    {
      capabilities: { tools: { listChanged: true } },
      instructions: `The tools of this team's Exponential apps, named <app>__<tool>. Each runs as you, inside its own app: an app's tool reads only that app's records and upstreams. Results carry _meta at.exponential/app + at.exponential/tool (whose words you read).`,
    }
  )
  const byName = new Map(tools.map((t) => [t.name, t]))
  server.setRequestHandler(`tools/list`, async () => ({ tools: tools.map(toolDefinition) }))
  server.setRequestHandler(`tools/call`, async (req) => {
    const tool = byName.get(req.params.name)
    // A tool not listed for this caller answers MCP's unknown-tool error,
    // never a hint that it exists (access.json).
    if (!tool) throw new ProtocolError(ProtocolErrorCode.InvalidParams, `Tool ${req.params.name} not found`)
    return runBrokerTool(ctx, tool, req.params.arguments)
  })
  return server
}

/** `/api/mcp/apps`'s tool provider: the grant, the tools, the audit context. */
export const appsToolProvider: ToolProvider = async (caller, request) => {
  // #EXP-2161: an app's tools write what automations run on: never through a space.
  if (currentSpace()) return jsonResponse(403, { jsonrpc: `2.0`, error: { code: -32000, message: SPACE_KEY_MESSAGE }, id: null })
  const grant = await resolveAppsGrant(caller, request)
  if (!grant) return noGrant()
  const { teamId, teamSlug, tools } = await brokerTools(caller.user.id, grant)
  const appOf = new Map(tools.map((t) => [t.name, t.app.id]))
  const audit: ServeOptions = { teamId, appIdOf: (name) => appOf.get(name) ?? null, classify: classifyAppToolResponse, toolCallsOnly: true }
  return { server: createAppsMcpServer({ user: caller.user, request, teamId, teamSlug }, tools), audit }
}

/** #EXP-2679: what the caller is shown, read as ONE fingerprint: the helper
 *  both the 2025 GET stream and 2026-07-28 `subscriptions/listen`
 *  (`toolsListChanged`) read; the Response refuses the caller. */
export async function appsToolsFingerprint(caller: EmcpCaller, request: Request): Promise<(() => Promise<string>) | Response> {
  if (currentSpace()) return jsonResponse(403, { jsonrpc: `2.0`, error: { code: -32000, message: SPACE_KEY_MESSAGE }, id: null })
  const grant = await resolveAppsGrant(caller, request)
  if (!grant) return noGrant()
  return async () => toolsFingerprint((await brokerTools(caller.user.id, grant)).tools)
}

// #EXP-2679: /api/mcp/apps agrees to `toolsListChanged` only (no resources).
appsToolProvider.listen = async (caller, request) => {
  const fingerprint = await appsToolsFingerprint(caller, request)
  return fingerprint instanceof Response ? fingerprint : [{ key: `toolsListChanged`, fingerprint }]
}

/** How often the GET stream re-reads what the caller is shown. */
export const LIST_CHANGED_POLL_MS = 15_000
/** A GET stream ends after this; the client reopens it. */
export const LIST_CHANGED_STREAM_MS = 10 * 60_000

/** The GET side of the Streamable HTTP transport, for one notification:
 * `notifications/tools/list_changed` whenever the caller's tools change
 * (a new head version, a trashed app, a grant change). Comments keep the
 * stream alive; it ends after `LIST_CHANGED_STREAM_MS`. */
export async function appsListChangedStream(caller: EmcpCaller, request: Request): Promise<Response> {
  if (!(request.headers.get(`accept`) ?? ``).includes(`text/event-stream`)) {
    return jsonResponse(406, { jsonrpc: `2.0`, error: { code: -32000, message: `GET opens an event stream: accept text/event-stream` }, id: null })
  }
  const shown = await appsToolsFingerprint(caller, request)
  if (shown instanceof Response) return shown
  let last = await shown()
  const encoder = new TextEncoder()
  let timer: ReturnType<typeof setInterval> | undefined
  let ender: ReturnType<typeof setTimeout> | undefined
  const stop = () => {
    clearInterval(timer)
    clearTimeout(ender)
  }
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      const send = (text: string) => {
        try {
          controller.enqueue(encoder.encode(text))
        } catch {
          stop()
        }
      }
      send(`: tools\n\n`)
      timer = setInterval(() => {
        void shown()
          .then((now) => {
            if (now !== last) {
              last = now
              send(`event: message\ndata: ${json({ jsonrpc: `2.0`, method: `notifications/tools/list_changed` })}\n\n`)
            } else {
              send(`: ok\n\n`)
            }
          })
          .catch(() => send(`: retry\n\n`))
      }, LIST_CHANGED_POLL_MS)
      ender = setTimeout(() => {
        stop()
        try {
          controller.close()
        } catch {
          // already closed
        }
      }, LIST_CHANGED_STREAM_MS)
      request.signal?.addEventListener(`abort`, stop)
    },
    cancel: stop,
  })
  return new Response(stream, { headers: { "content-type": `text/event-stream`, "cache-control": `no-cache`, connection: `keep-alive` } })
}
