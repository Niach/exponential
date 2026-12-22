// @vitest-environment node
// #VAPP-358 against the REAL migrated Postgres: an app's home-screen widget
// reads its value from the member's records, a tap writes one through the
// app's action and answers the new card; `done` stops the second one.
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { appRecords, apps, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'apps' AND column_name = 'express') AS ok`)
if (!ready.ok) console.info(`[app-widgets.real-db] skipped: ${ready.reason}`)

const { listAppWidgets, readAppWidgets, runAppWidget, widgetValueText, widgetsError } = await import(`@/lib/apps/app-widgets`)
const { expressIssue } = await import(`@/lib/apps/express`)
const { hostView } = await import(`@exp/eengine/express-host`)
const { envelopeHash } = await import(`@exponential_app/eui/host/package7`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `app-widget-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@app-widget.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

const WALK = {
  name: `walk`,
  title: `Walk`,
  color: `#10B981`,
  query: { from: `Log`, mine: true, where: [[`habit`, `eq`, `walk`]], aggregate: { streak: [`streak`, `day`] } },
  value: `streak`,
  label: `day streak`,
  screen: `today`,
  params: { habit: `walk` },
  actions: [{ title: `Done`, action: `log`, args: { habit: `walk` } }],
  done: { from: `Log`, mine: true, where: [[`habit`, `eq`, `walk`], [`day`, `eq`, `\${today}`]] },
}
const PROTEIN = {
  name: `protein`,
  title: `Protein`,
  query: `eaten`,
  value: `grams`,
  unit: `g`,
  params: { habit: `protein` },
  actions: [
    { title: `+30 g shake`, action: `log`, args: { habit: `protein`, value: 30 } },
    { title: `Log…`, action: `log`, args: { habit: `protein` }, input: { param: `value`, kind: `number` } },
  ],
}
const BODY = {
  records: { Log: { fields: { habit: { type: `Text` }, value: { type: `Dec?` }, day: { type: `Date?` } } } },
  actions: {
    log: {
      params: [{ name: `habit`, type: `Text` }, { name: `value`, type: `Dec?` }, { name: `_today`, type: `Date` }],
      uses: [],
      steps: [{ op: `insert`, kind: `Log`, fields: { habit: `habit`, value: `value`, day: `_today` } }],
    },
  },
  queries: { eaten: { from: `Log`, where: [[`habit`, `eq`, `\${habit}`], [`day`, `eq`, `\${today}`]], aggregate: { grams: [`sum`, `value`] } } },
  screens: [{ template: `today`, title: `Today` }],
  widgets: [WALK, PROTEIN] as unknown[],
}
const unsigned = (body: Record<string, unknown>) => ({ format: `exponential-app`, version: 7, kind: `app`, id: `habits`, packageVersion: `1.0.0`, engine: 1, name: `Habits`, body })

async function world() {
  const owner = await user()
  const member = await user()
  const [row] = await db.insert(teams).values({ name: `App widget`, slug: `appwidget-${id8()}` }).returning({ id: teams.id })
  const teamId = row!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values([{ teamId, userId: owner, role: `owner` }, { teamId, userId: member, role: `member` }])
  const pkg = unsigned(BODY)
  const envelope = { ...pkg, hash: envelopeHash(pkg) }
  const [app] = await db
    .insert(apps)
    .values({ teamId, slug: `habits-${id8()}`, name: `Habits`, icon: `heart`, color: `#F59E0B`, headVersion: 1, publishedVersion: 1, publishedBy: owner, createdBy: owner, express: envelope as never, expressHash: envelope.hash })
    .returning({ id: apps.id })
  return { owner, member, teamId, appId: app!.id }
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) {
    await db.execute(sql`DELETE FROM mcp_calls WHERE team_id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
    await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  }
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe(`widgetsError`, () => {
  const view = (hostView(unsigned(BODY)) as { view: unknown }).view
  const check = (widget: Record<string, unknown>) => widgetsError({ ...BODY, widgets: [widget] }, view)

  it(`accepts the fixture app`, async () => {
    expect(widgetsError(BODY, view)).toBeNull()
    expect(await expressIssue(unsigned(BODY))).toBeNull()
    expect(await expressIssue(unsigned({ ...BODY, widgets: [{ ...WALK, value: `nope` }] }))).toContain(`/widgets/0/value`)
  })

  it(`names what is wrong`, () => {
    expect(check({ ...WALK, size: `big` })).toBe(`/widgets/0/size is unknown`)
    expect(check({ ...WALK, title: `x`.repeat(41) })).toContain(`/widgets/0/title`)
    expect(check({ ...WALK, color: `red` })).toContain(`/widgets/0/color`)
    expect(check({ ...WALK, screen: `nope` })).toContain(`/widgets/0/screen`)
    expect(check({ ...WALK, query: `nope` })).toContain(`names no query of the app`)
    expect(check({ ...WALK, query: { from: `Nope` } })).toContain(`/widgets/0/query`)
    expect(check({ ...WALK, done: { from: `Log`, wher: [] } })).toContain(`/widgets/0/done`)
    expect(check({ ...WALK, actions: [{ title: `Done`, action: `nope` }] })).toContain(`nope is not an action of the app`)
    expect(check({ ...WALK, actions: [{ title: `Done`, action: `log`, args: { mood: 1 } }] })).toContain(`log has no param mood`)
    expect(widgetsError({ ...BODY, widgets: [WALK, WALK] }, view)).toBe(`/widgets/1/name is a duplicate`)
  })

  it(`says a value the way the card shows it`, () => {
    expect([3, 72.456, 12345, `2026-12-21`, null, ` `].map(widgetValueText)).toEqual([`3`, `72.46`, `12,345`, `2026-12-21`, null, null])
  })
})

describe.skipIf(!ready.ok)(`an app's home-screen widgets (real db)`, () => {
  const records = (appId: string) => db.select().from(appRecords).where(eq(appRecords.appId, appId))

  it(`lists what the member's published apps offer, to members only`, async () => {
    const w = await world()
    expect(await listAppWidgets(w.member)).toEqual([
      { appId: w.appId, name: `walk`, appName: `Habits`, teamId: w.teamId, teamName: `App widget`, title: `Walk`, icon: `heart`, color: `#10B981` },
      { appId: w.appId, name: `protein`, appName: `Habits`, teamId: w.teamId, teamName: `App widget`, title: `Protein`, icon: `heart`, color: `#F59E0B` },
    ])
    const stranger = await user()
    expect(await listAppWidgets(stranger)).toEqual([])
    expect(await readAppWidgets(stranger, [{ appId: w.appId, name: `walk` }])).toEqual([null])
    await expect(runAppWidget(stranger, { appId: w.appId, name: `walk`, action: 0, title: `Done`, writeId: crypto.randomUUID() })).rejects.toMatchObject({ code: `NOT_FOUND` })
    expect(await readAppWidgets(w.member, [{ appId: w.appId, name: `gone` }])).toEqual([null])
  })

  it(`Done writes the member's record once a day and answers the new card: no session`, async () => {
    const w = await world()
    const ref = { appId: w.appId, name: `walk` }
    const [open] = await readAppWidgets(w.member, [ref])
    expect(open).toMatchObject({ screen: `today`, params: { habit: `walk` }, card: { title: `Walk`, value: `0`, label: `day streak`, done: false, actions: [{ title: `Done`, input: null }] } })
    const tap = { ...ref, action: 0, title: `Done`, writeId: crypto.randomUUID() }
    expect((await runAppWidget(w.member, tap)).card).toMatchObject({ value: `1`, done: true })
    // The retry of that tap, and a new one from an old card.
    expect((await runAppWidget(w.member, tap)).card).toMatchObject({ value: `1`, done: true })
    await runAppWidget(w.member, { ...tap, writeId: crypto.randomUUID() })
    const written = await records(w.appId)
    expect(written).toHaveLength(1)
    expect(written[0]).toMatchObject({ authorId: w.member, viaAppId: w.appId, data: { habit: `walk` } })
    // `mine`: the owner's own card is still open.
    expect((await readAppWidgets(w.owner, [ref]))[0]!.card).toMatchObject({ value: `0`, done: false })
    expect(await db.select().from(sessions).where(eq(sessions.teamId, w.teamId))).toEqual([])
  })

  it(`without done every tap adds; a retry does not; a typed value is read`, async () => {
    const w = await world()
    const ref = { appId: w.appId, name: `protein` }
    const tap = (action: number, title: string, value?: string, writeId = crypto.randomUUID()) => runAppWidget(w.member, { ...ref, action, title, value, writeId })
    const id = crypto.randomUUID()
    expect((await tap(0, `+30 g shake`, undefined, id)).card.value).toBe(`30`)
    expect((await tap(0, `+30 g shake`, undefined, id)).card.value).toBe(`30`)
    expect((await tap(0, `+30 g shake`)).card.value).toBe(`60`)
    expect((await tap(1, `Log…`, `12,5`)).card).toMatchObject({ value: `72.5`, unit: `g`, done: false })
    await expect(tap(1, `Log…`, `lots`)).rejects.toMatchObject({ code: `BAD_REQUEST` })
    await expect(tap(0, `Done`)).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    expect(await records(w.appId)).toHaveLength(3)
  })
})
