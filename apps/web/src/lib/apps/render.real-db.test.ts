// @vitest-environment node
// #FEED-420 against the REAL migrated Postgres: saves go through the router
// (`apps.create` / `apps.upsertPackage`), then `apps render` and the bundle
// `apps screenshot` sends to the device show the version they name, also
// when a format 7 save follows a format 6 one, or no format 6 one exists.
import { afterAll, describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'apps' AND column_name = 'express') AS ok
`)
if (!ready.ok) console.info(`[render.real-db] skipped: ${ready.reason}`)

const { appsRouter } = await import(`@/lib/trpc/apps`)
const { upsertRecord } = await import(`@/lib/apps/records-service`)
const { renderAppScreen, resolveAppScreen } = await import(`@/lib/apps/render`)
const { screenshotBundle } = await import(`@/lib/apps/screenshot`)
const { convertPackage6 } = await import(`@exponential_app/eui/host/package7`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

const PACKAGE6 = {
  formatVersion: 6,
  id: `hours`,
  name: `Hours`,
  version: `1.0.0`,
  catalogId: `https://ui.exponential.at/catalogs/exponential-app/v1`,
  sources: [`records:*`],
  records: { entry: { schema: { type: `object`, properties: { label: { type: `string` } }, required: [`label`] } } },
  screens: [{ template: `main`, title: `Hours` }],
  templates: {
    main: {
      bindings: [{ path: `/entries`, source: `records:entry` }],
      components: [
        { id: `root`, component: `Stack`, children: [`list`] },
        { id: `list`, component: `List`, children: { componentId: `row`, path: `/entries/rows` } },
        { id: `row`, component: `Row`, title: { "@path": `label` } },
      ],
    },
  },
}

/** The package in format 7, a button added to its screen. */
function envelope7(button: string): Record<string, unknown> {
  const { hash: _hash, ...env } = structuredClone(convertPackage6({ package: structuredClone(PACKAGE6), triggers: null }).envelope) as Record<string, unknown>
  const { components } = (env.body as { templates: { main: { components: Record<string, unknown>[] } } }).templates.main
  ;(components.find((c) => c.id === `root`)!.children as string[]).push(`added`)
  components.push({ id: `added`, component: `Button`, label: button })
  return env
}

async function world() {
  const userId = `render7-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@render7.test`}, true, false, now(), now())
  `)
  made.users.push(userId)
  const [team] = await db.insert(teams).values({ name: `Render 7`, slug: `render7-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId, role: `owner` })
  const caller = appsRouter.createCaller({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) } as never)
  const ask = { userId, teamId, slug: `hours` }
  return {
    ...ask,
    caller,
    render: (version?: `head` | `published`) => renderAppScreen({ ...ask, version }),
    shot: async (version?: `head` | `published`) => JSON.stringify(screenshotBundle(await resolveAppScreen({ ...ask, version }), `phone`)),
  }
}

afterAll(async () => {
  if (!ready.ok) return
  for (const id of made.teams) await db.execute(sql`DELETE FROM teams WHERE id = ${id}`)
  for (const id of made.users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
})

describe.skipIf(!ready.ok)(`apps render and screenshot after a format 7 save (real db)`, () => {
  it(`a format 6 save, then a format 7 one: head shows the new screen over the stored records`, async () => {
    const w = await world()
    const { app } = await w.caller.create({ teamId: w.teamId, slug: w.slug, name: `Hours`, package: PACKAGE6 })
    await upsertRecord(w.userId, { id: app.id }, { kind: `entry`, data: { label: `Monday` } })
    const { version } = await w.caller.upsertPackage({ id: app.id, package: envelope7(`Add entry`) })

    const head = await w.render(`head`)
    expect(head.version).toBe(version)
    expect(head.outline).toContain(`Add entry`)
    expect(head.outline).toContain(`Monday`)
    expect(head.issues).toEqual([])
    const shot = await w.shot(`head`)
    expect(shot).toContain(`Add entry`)
    expect(shot).toContain(`Monday`)

    expect((await w.render(`published`)).outline).not.toContain(`Add entry`)
    await w.caller.publish({ id: app.id })
    expect((await w.render(`published`)).outline).toContain(`Add entry`)
    expect(await w.shot(`published`)).toContain(`Add entry`)
  })

  it(`an app with only format 7 versions`, async () => {
    const w = await world()
    const { app } = await w.caller.create({ teamId: w.teamId, slug: w.slug, name: `Hours` })
    await w.caller.upsertPackage({ id: app.id, package: envelope7(`Add entry`) })
    await upsertRecord(w.userId, { id: app.id }, { kind: `Entry`, data: { label: `Monday` } })
    const head = await w.render()
    expect(head.version).toBe(1)
    expect(head.outline).toContain(`Add entry`)
    expect(head.outline).toContain(`Monday`)
    expect(await w.shot()).toContain(`Add entry`)
    await expect(w.render(`published`)).rejects.toThrow(/not published yet/)
  })
})
