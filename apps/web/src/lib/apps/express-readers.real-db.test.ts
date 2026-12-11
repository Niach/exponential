// @vitest-environment node
// #VAPP-327 against the REAL migrated Postgres: an app EDITED ONLY IN FORMAT
// 7 after the flag day (its frozen format 6 `apps.package` still names the
// old exposes, share, upstream and binding) is served by every server reader
// from `apps.express`: the apps broker lists and runs the envelope's tools
// (an exposed action on the engine as the member, a records read expose, an
// upstream expose), an automation runs the envelope's `on` action instead of
// the trigger's old binding, a public link of the envelope takes a guest's
// submission, an upstream read the envelope declares is permitted, the
// agent hand-off reads the envelope's `exposes`, and an owner grants what the
// envelope declares. An app with only format 6 keeps being read from
// `apps.package` until the cutover.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, apps, appRecords, devices, mcpCalls, teamMembers, teams, users } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/steer`, async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/steer")>()
  return { ...real, getSteerRelayConfig: () => null, relayPostNudge: async () => {}, relayPostKill: async () => {} }
})
vi.mock(`@/lib/integrations/notifications`, async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/integrations/notifications")>()
  return { ...real, fireAndForgetSessionMessageNotify: () => {}, notifyAutomationPaused: async () => {} }
})
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'apps' AND column_name = 'express') AS ok
`)
if (!ready.ok) console.info(`[express-readers.real-db] skipped: ${ready.reason}`)

const { upsertRecord } = await import(`@/lib/apps/records-service`)
const { brokerTools, runBrokerTool } = await import(`@/lib/emcp/apps-broker`)
const { enableShareLink, guestPage, handleShareSubmit, shareRows } = await import(`@/lib/apps/share-links`)
const { readUpstreamBinding } = await import(`@/lib/emcp/upstream-reads`)
const { automationRows } = await import(`@/lib/apps/automations`)
const { forgetListeningApps } = await import(`@/lib/apps/app-events`)
const { resetHandoffSlots } = await import(`@/lib/apps/agent-handoff`)
const { ensureAppAgentInTx } = await import(`@/lib/apps/app-agent`)
const { appsRouter } = await import(`@/lib/trpc/apps`)
const { envelopeHash } = await import(`@exponential_app/eui/host/package7`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `readers7-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@readers7.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

/** The FROZEN format 6 package: what the readers read before #VAPP-327. */
const PACKAGE6 = {
  formatVersion: 6,
  id: `hours`,
  name: `Hours`,
  version: `1.0.0`,
  records: {
    entry: { schema: { type: `object`, properties: { hours: { type: `number` } } } },
    log: { schema: { type: `object`, properties: { line: { type: `string` } } } },
  },
  upstreams: [`linear`],
  share: [{ name: `old_form`, mode: `submit`, kind: `entry` }],
  exposes: [
    {
      name: `log_old`,
      title: `Log (old)`,
      description: `The format 6 tool`,
      input: { type: `object`, properties: { hours: { type: `number` } } },
      access: `write`,
      run: { records: { op: `upsert`, kind: `entry`, data: { hours: `\${input.hours}` } } },
    },
  ],
  functions: [`records_*`],
  templates: {},
}

/** The app as an editor left it, in format 7 only. */
const BODY = {
  records: {
    Entry: { fields: { hours: { type: `Dec` }, note: { type: `Text?` } } },
    Log: { fields: { line: { type: `Text` } } },
  },
  ports: {
    github: { kind: `mcp`, ops: [`get_issue`], scope: { server: `github` } },
    exp: { kind: `exponential`, ops: [`issues.list`] },
  },
  actions: {
    log_hours: {
      params: [
        { name: `hours`, type: `Dec` },
        { name: `note`, type: `Text?` },
      ],
      uses: [],
      expose: { description: `Log hours`, access: `write` },
      steps: [{ op: `insert`, kind: `Entry`, fields: { hours: `hours`, note: `note` } }],
    },
    fetch_issue: {
      params: [{ name: `number`, type: `Int` }],
      uses: [`github`],
      expose: { description: `Fetch an issue`, access: `read` },
      steps: [{ op: `port`, port: `github`, call: `get_issue`, args: { number: `number`, label: `fill("#{p0}", {p0: text(number)})` } }],
    },
    stamp: {
      params: [{ name: `record`, type: `Ref<Entry>` }],
      uses: [],
      on: [{ record: { kind: `Entry`, change: `insert` } }],
      steps: [{ op: `insert`, kind: `Log`, fields: { line: `"stamped by the envelope"` } }],
    },
  },
  share: [{ name: `hours_form`, mode: `submit`, kind: `Entry`, fields: [`hours`, `note`] }],
  sources: [`records:*`, `upstream:github/*`],
  exposes: [
    {
      name: `list_entries`,
      title: `Entries`,
      description: `Every entry`,
      input: { type: `object`, properties: {} },
      access: `read`,
      run: { records: { op: `list`, kind: `Entry` } },
    },
    {
      name: `ask_helper`,
      title: `Ask the helper`,
      description: `Hand a question to the helper`,
      input: { type: `object`, properties: { question: { type: `string` } }, required: [`question`] },
      access: `write`,
      run: { agent: `helper`, prompt: `Answer \${input.question}.` },
    },
  ],
  templates: {},
}

function envelope(body: Record<string, unknown>) {
  const unsigned = { format: `exponential-app`, version: 7, kind: `app`, id: `hours`, packageVersion: `2.0.0`, engine: 1, name: `Hours`, body }
  return { ...unsigned, hash: envelopeHash(unsigned) }
}

async function world(opts: { express?: boolean } = {}) {
  const owner = await user()
  const member = await user()
  const [row] = await db.insert(teams).values({ name: `Readers 7`, slug: `readers7-${id8()}` }).returning({ id: teams.id })
  const teamId = row!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values([
    { teamId, userId: owner, role: `owner` },
    { teamId, userId: member, role: `member` },
  ])
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `desktop`, lastSeenAt: new Date(), isDefault: true, sharedTeamIds: [teamId] })
  const env = envelope(BODY)
  const [app] = await db
    .insert(apps)
    .values({
      teamId,
      slug: `hours-${id8()}`,
      name: `Hours`,
      package: PACKAGE6 as never,
      ...(opts.express === false ? {} : { express: env as never, expressHash: env.hash }),
      headVersion: 2,
      publishedVersion: 2,
      publishedBy: owner,
      createdBy: owner,
    })
    .returning()
  await db.transaction((tx) => ensureAppAgentInTx(tx, app!.id))
  const [withAgent] = await db.select({ agentId: apps.agentId }).from(apps).where(eq(apps.id, app!.id))
  forgetListeningApps()
  return { owner, member, teamId, app: app!, agentId: withAgent!.agentId! }
}

const grantOf = (teamId: string) => ({ kind: `apps` as const, allTeams: false, teamIds: [teamId], boardIds: [], allApps: true, appIds: [], access: `full` as const })
const ctxOf = async (userId: string, teamId: string) => {
  const [u] = await db.select().from(users).where(eq(users.id, userId))
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, teamId))
  return { user: u!, request: new Request(`http://x.test/api/mcp/apps`), teamId, teamSlug: team!.slug }
}
const rows = (appId: string, kind: string) => db.select({ data: appRecords.data, authorId: appRecords.authorId, viaAppId: appRecords.viaAppId }).from(appRecords).where(and(eq(appRecords.appId, appId), eq(appRecords.kind, kind)))
const text = (r: { content?: unknown }) => ((r.content as { text?: string }[] | undefined)?.[0]?.text ?? ``)

async function until<T>(read: () => Promise<T[]>, count: number): Promise<T[]> {
  for (let i = 0; i < 200; i++) {
    const got = await read()
    if (got.length >= count) return got
    await new Promise((r) => setTimeout(r, 50))
  }
  return read()
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) {
    await db.execute(sql`DELETE FROM mcp_calls WHERE team_id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
    await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  }
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`the server's readers on an app edited only in format 7 (real db)`, () => {
  it(`the broker lists the envelope's tools, never the frozen format 6 ones`, async () => {
    const w = await world()
    const { tools } = await brokerTools(w.member, grantOf(w.teamId))
    const mine = tools.filter((t) => t.app.id === w.app.id).map((t) => t.expose.name).sort()
    expect(mine).toEqual([`ask_helper`, `fetch_issue`, `list_entries`, `log_hours`])
    const logHours = tools.find((t) => t.expose.name === `log_hours`)!
    expect(logHours.expose.input).toEqual({ type: `object`, properties: { hours: { type: `number` }, note: { type: `string` } }, required: [`hours`] })
  })

  it(`an exposed action runs on the engine as the member; the envelope's read expose lists it`, async () => {
    const w = await world()
    const { tools } = await brokerTools(w.member, grantOf(w.teamId))
    const ctx = await ctxOf(w.member, w.teamId)
    const out = await runBrokerTool(ctx, tools.find((t) => t.expose.name === `log_hours`)!, { hours: 7.25, note: `review` })
    expect(out.isError).toBeFalsy()
    expect(out.structuredContent).toMatchObject({ ok: true, changes: [{ op: `create`, kind: `Entry` }] })
    // The stored kind is the format 6 spelling until the cutover.
    const [entry] = await rows(w.app.id, `entry`)
    expect(entry).toMatchObject({ data: { hours: 7.25, note: `review` }, authorId: w.member, viaAppId: w.app.id })
    const listed = await runBrokerTool(ctx, tools.find((t) => t.expose.name === `list_entries`)!, {})
    expect(listed.isError).toBeFalsy()
    expect(JSON.stringify(listed.structuredContent)).toContain(`7.25`)
  })

  it(`an upstream expose calls the envelope's server with the args the engine evaluates`, async () => {
    const w = await world()
    const { tools } = await brokerTools(w.member, grantOf(w.teamId))
    const out = await runBrokerTool(await ctxOf(w.member, w.teamId), tools.find((t) => t.expose.name === `fetch_issue`)!, { number: 12 })
    // No team server is named github: the upstream path answered, not the engine.
    expect(text(out)).toMatch(/^upstreamMissing: no team MCP server fills github/)
    expect(out._meta).toMatchObject({ "at.exponential/via": `upstream` })
  })

  it(`a record trigger runs the envelope's on-action, not its stale binding`, async () => {
    const w = await world()
    const trigger = { id: crypto.randomUUID(), enabled: true, kind: `record`, record: `entry`, op: `create`, run: { records: { op: `upsert`, kind: `log`, data: { line: `the stale binding` } } } }
    await db.update(agents).set({ triggers: [trigger] as never }).where(eq(agents.id, w.agentId))
    forgetListeningApps()
    await upsertRecord(w.member, { id: w.app.id }, { kind: `Entry`, data: { hours: 1 } })
    const [log] = await until(() => rows(w.app.id, `log`), 1)
    expect(log?.data).toEqual({ line: `stamped by the envelope` })
    expect(log?.authorId).toBe(w.owner)
    const audit = await until(() => db.select().from(mcpCalls).where(and(eq(mcpCalls.appId, w.app.id), eq(mcpCalls.status, `ok`))), 1)
    expect(audit[0]?.tool).toBe(`action:stamp`)
    const [row] = await automationRows({ id: w.app.id })
    expect(row?.tool).toBe(`action:stamp`)
  })

  it(`the envelope's public link takes a guest's submission`, async () => {
    const w = await world()
    expect((await shareRows(w.app)).map((r) => r.name)).toEqual([`hours_form`])
    await enableShareLink(w.owner, w.app, `hours_form`)
    const [row] = await shareRows(w.app)
    const token = row!.url!.split(`/s/`)[1]!
    const page = await guestPage(token)
    expect(page?.mode).toBe(`submit`)
    expect(Object.keys((page!.package.records as Record<string, { schema: { properties: object } }>).entry!.schema.properties).sort()).toEqual([`hours`, `note`])
    const res = await handleShareSubmit(new Request(`http://x.test/api/share/${token}`, { method: `POST`, body: JSON.stringify({ data: { hours: 3, note: `guest` } }) }), token)
    expect(res.status).toBe(200)
    expect((await rows(w.app.id, `entry`)).map((r) => r.data)).toEqual([{ hours: 3, note: `guest` }])
  })

  it(`an upstream read is permitted by the envelope's ports, no longer by the frozen upstreams`, async () => {
    const w = await world()
    const seven = await readUpstreamBinding(w.member, w.app, `upstream:github/get_issue?number=1`)
    expect(seven).toMatchObject({ ok: false, error: `upstreamMissing`, server: `github` })
    const six = await readUpstreamBinding(w.member, w.app, `upstream:linear/list_issues`)
    expect(six).toMatchObject({ ok: false, error: `notDeclared` })
  })

  it(`the agent hand-off reads the envelope's exposes`, async () => {
    const w = await world()
    resetHandoffSlots()
    const caller = appsRouter.createCaller({ session: { user: { id: w.member } }, db, request: new Request(`http://x.test`) } as never)
    // Declared by the envelope: the hand-off looks for its agent.
    await expect(caller.handoff({ id: w.app.id, tool: `ask_helper`, input: { question: `why?` } })).rejects.toThrow(/the team has no agent "helper"/)
    // The frozen format 6 tool is gone.
    await expect(caller.handoff({ id: w.app.id, tool: `log_old`, input: {} })).rejects.toThrow(/has no agent hand-off/)
  })

  it(`an owner grants what the envelope declares`, async () => {
    const w = await world()
    const caller = appsRouter.createCaller({ session: { user: { id: w.owner } }, db, request: new Request(`http://x.test`) } as never)
    const out = await caller.update({ id: w.app.id, grantedTools: [`exponential_issues_list`], headVersion: 2 })
    expect(out.app.grantedTools).toEqual([`exponential_issues_list`])
  })

  it(`an app with only format 6 is still read from apps.package`, async () => {
    const w = await world({ express: false })
    const { tools } = await brokerTools(w.member, grantOf(w.teamId))
    expect(tools.filter((t) => t.app.id === w.app.id).map((t) => t.expose.name)).toEqual([`log_old`])
    expect((await shareRows(w.app)).map((r) => r.name)).toEqual([`old_form`])
    expect(await readUpstreamBinding(w.member, w.app, `upstream:github/get_issue`)).toMatchObject({ ok: false, error: `notDeclared` })
  })
})
