// @vitest-environment node
// #VAPP-324: the format 7 flag day's migration, the upsert's refusal of
// format 6 and the records service's kind alias against the real migrated
// Postgres. Each case rolls back and walks its own seeded team only.
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"
import { describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { inRollback, probeRealDb, type RealDbTx } from "@/test/real-db"

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'apps' AND column_name = 'express') AS ok`)
if (!ready.ok) console.info(`[express-migrate.real-db] skipped: ${ready.reason}`)

const { runExpress7Migration, formatExpress7Report, rollbackExpress7, migrateExpress7Once } = await import(`@/lib/apps/express-migrate`)
const { storedKindOf } = await import(`@/lib/apps/records-service`)
const { writeVersionInTx, publishVersionInTx } = await import(`@/lib/trpc/apps`)
const { FORMAT6_RETIRED, versionWrite } = await import(`@/lib/apps/express`)

const ROOT = join(dirname(fileURLToPath(import.meta.url)), `..`, `..`, `..`, `..`, `..`, `..`)
const TIME_TRACKER = JSON.parse(readFileSync(join(ROOT, `samples/apps/time-tracker.app.json`), `utf8`)).package
const id8 = () => crypto.randomUUID().slice(0, 8)
const HELD = {
  formatVersion: 6,
  id: `acme.held`,
  name: `Held`,
  version: `1.0.0`,
  catalogId: TIME_TRACKER.catalogId,
  templates: {},
  sources: [],
  functions: [`records_*`],
  records: { entry: { schema: { type: `object`, properties: { hours: { type: `number` } }, required: [`hours`] } } },
  actions: { go: { params: { type: `object`, properties: {} }, steps: [{ require: `data.rows.size() > 0`, message: `x` }] } },
}

type Client = Parameters<typeof runExpress7Migration>[0]

async function seed(tx: RealDbTx) {
  const userId = `express7-${id8()}`
  await tx.execute(sql`INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at) VALUES (${userId}, 'Tester', ${`${userId}@express7.test`}, true, false, now(), now())`)
  const teamId = (await tx.execute<{ id: string }>(sql`INSERT INTO teams (name, slug) VALUES ('Express', ${`express-${id8()}`}) RETURNING id`)).rows[0]!.id
  await tx.execute(sql`INSERT INTO team_members (team_id, user_id, role) VALUES (${teamId}, ${userId}, 'owner')`)
  const app = async (slug: string, pkg: unknown, draft: unknown = null) => {
    const head = draft ? 2 : 1
    const id = (
      await tx.execute<{ id: string }>(sql`
        INSERT INTO apps (team_id, slug, name, package, draft_package, head_version, published_version, created_by)
        VALUES (${teamId}, ${slug}, ${slug}, ${JSON.stringify(pkg)}::jsonb, ${draft ? JSON.stringify(draft) : null}::jsonb, ${head}, 1, ${userId}) RETURNING id`)
    ).rows[0]!.id
    await tx.execute(sql`INSERT INTO app_versions (app_id, team_id, number, package) VALUES (${id}, ${teamId}, 1, ${JSON.stringify(pkg)}::jsonb)`)
    if (draft) await tx.execute(sql`INSERT INTO app_versions (app_id, team_id, number, package) VALUES (${id}, ${teamId}, 2, ${JSON.stringify(draft)}::jsonb)`)
    return id
  }
  return { userId, teamId, app }
}

const appRow = async (tx: RealDbTx, id: string) =>
  (await tx.execute<{ package: unknown; draft_package: unknown; express: Record<string, unknown> | null; express_draft: Record<string, unknown> | null; express_hash: string | null; head_version: number; published_version: number }>(sql`SELECT * FROM apps WHERE id = ${id}::uuid`)).rows[0]!
const versions = async (tx: RealDbTx, id: string) =>
  (await tx.execute<{ number: number; format: number; package_hash: string | null; superseded_at: string | null }>(sql`SELECT number, format, package_hash, superseded_at FROM app_versions WHERE app_id = ${id}::uuid ORDER BY number`)).rows

describe.skipIf(!ready.ok)(`express-migrate on a real database`, () => {
  it(`a dry run writes nothing, the apply converts, keeps format 6 superseded, and a second run is current`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const draft = { ...TIME_TRACKER, version: `1.1.0`, name: `Time tracker 2` }
      const tracker = await s.app(`tracker-${id8()}`, TIME_TRACKER, draft)
      const held = await s.app(`held-${id8()}`, HELD)
      await tx.execute(sql`INSERT INTO app_records (app_id, team_id, kind, data, created_by, author_id) VALUES (${tracker}, ${s.teamId}, 'entry', '{"date":"2026-11-02","hours":7.5}'::jsonb, ${s.userId}, ${s.userId})`)
      const before = JSON.stringify([await appRow(tx, tracker), await versions(tx, tracker)])

      const dry = await runExpress7Migration(tx as Client, { apply: false, teamId: s.teamId })
      expect(JSON.stringify([await appRow(tx, tracker), await versions(tx, tracker)])).toBe(before)
      expect(dry.totals).toMatchObject({ apps: 2, migrate: 1, held: 1, failed: 0, versionsWritten: 0, records: 1 })
      const t = dry.apps.find((a) => a.id === tracker)!
      expect(t.kinds).toEqual({ entry: `Entry`, project: `Project`, settings: `Settings` })
      expect(t.published).toMatchObject({ from: 1, number: 3, reused: false })
      expect(t.head).toMatchObject({ from: 2, number: 4, reused: false })
      expect(formatExpress7Report(dry)).toContain(`held`)

      const applied = await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      expect(applied.ok).toBe(true)
      expect(applied.apps.find((a) => a.id === tracker)!.published!.hash).toBe(t.published!.hash)
      const row = await appRow(tx, tracker)
      expect(row.package).toEqual(TIME_TRACKER)
      expect(row.draft_package).toEqual(draft)
      expect(row.express).toMatchObject({ format: `exponential-app`, version: 7, hash: t.published!.hash })
      expect(row.express_hash).toBe(t.published!.hash)
      expect(row.express_draft).toMatchObject({ hash: t.head!.hash })
      expect([row.published_version, row.head_version]).toEqual([3, 4])
      const v = await versions(tx, tracker)
      expect(v.map((x) => [x.number, x.format, x.package_hash, x.superseded_at !== null])).toEqual([
        [1, 6, null, true],
        [2, 6, null, true],
        [3, 7, t.published!.hash, false],
        [4, 7, t.head!.hash, false],
      ])
      // Held: a draft only, nothing published.
      const h = await appRow(tx, held)
      expect(h.express).toBeNull()
      expect(h.express_draft).toMatchObject({ format: `exponential-app` })
      expect(h.published_version).toBe(1)

      const again = await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      expect(again.totals).toMatchObject({ current: 2, versionsWritten: 0 })
      expect((await versions(tx, tracker)).length).toBe(4)
    })
  })

  it(`the rollback restores the format 6 pointers exactly, and the migration re-applies`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const draft = { ...TIME_TRACKER, version: `1.1.0`, name: `Time tracker 2` }
      const tracker = await s.app(`tracker-${id8()}`, TIME_TRACKER, draft)
      const before = JSON.stringify([await appRow(tx, tracker), await versions(tx, tracker)])
      await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      const dry = await rollbackExpress7(tx as Client, { apply: false, teamId: s.teamId })
      expect(dry.apps).toMatchObject([{ id: tracker, published: 1, head: 2 }])
      expect(dry.apps[0]!.dropped.map((d) => d.number)).toEqual([3, 4])
      await rollbackExpress7(tx as Client, { apply: true, teamId: s.teamId })
      const after = await appRow(tx, tracker)
      expect([after.published_version, after.head_version, after.express, after.express_draft, after.express_hash]).toEqual([1, 2, null, null, null])
      expect(JSON.stringify([await appRow(tx, tracker), await versions(tx, tracker)]).length).toBeGreaterThan(0)
      expect((await versions(tx, tracker)).map((v) => [v.number, v.format, v.superseded_at])).toEqual([
        [1, 6, null],
        [2, 6, null],
      ])
      expect(before).toContain(`"published_version":1`)
      const again = await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      expect(again.totals).toMatchObject({ migrate: 1, versionsWritten: 2 })
    })
  })

  it(`a format 6 write converts: the version is format 7, and its publish keeps apps.package on the source`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const tracker = await s.app(`tracker-${id8()}`, TIME_TRACKER)
      await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      const { loadApp } = await import(`@/lib/apps/records-service`)
      const edited = { ...TIME_TRACKER, version: `1.2.0`, name: `Edited` }
      const w = await versionWrite(edited)
      const { number } = await writeVersionInTx(tx as never, await loadApp(tx as never, { id: tracker }), w.envelope, { note: null, sessionId: null, createdBy: s.userId, byOwner: true, package6: w.package6 })
      expect((await appRow(tx, tracker)).draft_package).toEqual(edited)
      await publishVersionInTx(tx as never, { id: tracker }, { number, byOwner: true, userId: s.userId })
      const row = await appRow(tx, tracker)
      expect(row.package).toEqual(edited)
      expect(row.express_hash).toBe(w.envelope.hash)
      expect(row.draft_package).toBeNull()
    })
  })

  // #VAPP-328: the staging dry run's two stoppers.
  it(`holds an app the web renderer would refuse ("needs an update"), and skips a trashed pre-format-6 app with a note`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      // A stored package a later rule refuses: its RecordTable reads a kind its sources leave out.
      const unpainted = {
        ...HELD,
        id: `acme.unpainted`,
        actions: {},
        sources: [`exp:me`],
        templates: { main: { components: [{ id: `root`, component: `RecordTable`, kind: `entry`, editable: false }] } },
      }
      const broken = await s.app(`broken-${id8()}`, unpainted)
      const old = await s.app(`old-${id8()}`, { id: `acme.old`, name: `Old`, templates: {} })
      await tx.execute(sql`UPDATE apps SET deleted_at = now() WHERE id = ${old}::uuid`)
      const dry = await runExpress7Migration(tx as Client, { apply: false, teamId: s.teamId })
      expect(dry.ok).toBe(true)
      const b = dry.apps.find((a) => a.id === broken)!
      expect(b.status).toBe(`held`)
      expect(b.reason).toMatch(/the web renderer refuses it \(needs an update\): \/templates\/main\/components\/0 RecordTable reads records:Entry: list it in sources/)
      expect(dry.apps.find((a) => a.id === old)).toMatchObject({ status: `skip`, trashed: true, reason: expect.stringMatching(/predates format 6/) })
      expect(formatExpress7Report(dry)).toContain(`(trashed)`)
    })
  })

  // #VAPP-328: prod `arbeitsstunden` (132,563 B in format 6) converts to 134,539 B.
  it(`an app the conversion grows past the package cap is published whole with overCap; its next save is refused`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const big = { ...TIME_TRACKER, templates: { ...TIME_TRACKER.templates, pad: { components: [{ id: `root`, component: `Text`, text: `x`.repeat(131_072) }] } } }
      const id = await s.app(`big-${id8()}`, big)
      const applied = await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      expect(applied.ok).toBe(true)
      const a = applied.apps.find((x) => x.id === id)!
      expect(a.status).toBe(`migrate`)
      expect(a.published!.overCap).toBeGreaterThan(131_072)
      expect(a.published!.warnings.overCap).toBe(1)
      expect(formatExpress7Report(applied)).toContain(`overCap: ${a.published!.overCap}`)
      const row = await appRow(tx, id)
      expect(row.express_hash).toBe(a.published!.hash)
      await expect(versionWrite(row.express)).rejects.toThrow(/the cap is 131072: simplify it/)
    })
  })

  // #VAPP-339: prod `arbeitsstunden`: held, then reworked by hand and published as a format 7 envelope.
  it(`leaves alone an app whose published version is a format 7 write it did not make (a re-run never unpublishes it)`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const slug = `held-${id8()}`
      const held = await s.app(slug, HELD)
      expect((await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })).apps[0]).toMatchObject({ status: `held` })
      // The editor publishes a reworked format 7 envelope (no format 6 source): apps.package stays on HELD.
      const { loadApp } = await import(`@/lib/apps/records-service`)
      const rework = (await versionWrite(TIME_TRACKER)).envelope
      const { number } = await writeVersionInTx(tx as never, await loadApp(tx as never, { id: held }), rework, { note: `Rework`, sessionId: null, createdBy: s.userId, byOwner: true })
      await publishVersionInTx(tx as never, { id: held }, { number, byOwner: true, userId: s.userId })
      const before = await appRow(tx, held)
      expect(before.package).toEqual(HELD)
      expect(before.express_hash).toBe(rework.hash)
      const rows = await versions(tx, held)

      for (const only of [undefined, [slug]]) {
        const again = await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId, only })
        expect(again.apps[0]).toMatchObject({ status: `current`, reason: expect.stringMatching(new RegExp(`v${number} \\(the published version\\) is a format 7 write`)) })
        expect(again.totals).toMatchObject({ current: 1, held: 0, versionsWritten: 0 })
      }
      const after = await appRow(tx, held)
      expect([after.express_hash, after.express, after.express_draft, after.published_version]).toEqual([before.express_hash, before.express, before.express_draft, number])
      expect(await versions(tx, held)).toEqual(rows)
    })
  })

  // #VAPP-360: a package an earlier converter wrote (its optional params overwrite the stored value).
  const KEPT = /\\"(\w+)\\" in orElse\(_cleared, \[\]\) \? \1 : orElse\(\1, \w+\.\1\)/g
  const asEarlierConverter = async (tx: RealDbTx, id: string) => {
    const row = await appRow(tx, id)
    const old = JSON.parse(JSON.stringify(row.express).replace(KEPT, `$1`)) as Record<string, unknown>
    expect(old).not.toEqual(row.express)
    old.hash = `blake3:${`0`.repeat(64)}`
    await tx.execute(sql`UPDATE apps SET express = ${JSON.stringify(old)}::jsonb, express_hash = ${old.hash as string} WHERE id = ${id}::uuid`)
    await tx.execute(sql`UPDATE app_versions SET package = ${JSON.stringify(old)}::jsonb, package_hash = ${old.hash as string} WHERE app_id = ${id}::uuid AND format = 7`)
  }

  it(`converts an unedited app again as a new version, and counts the values it set to null`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const id = await s.app(`tracker-${id8()}`, TIME_TRACKER)
      await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      await asEarlierConverter(tx, id)
      const rec = (await tx.execute<{ id: string }>(sql`INSERT INTO app_records (app_id, team_id, kind, data, created_by, author_id) VALUES (${id}, ${s.teamId}, 'entry', '{"date":"2026-11-02","hours":7.5,"note":"old"}'::jsonb, ${s.userId}, ${s.userId}) RETURNING id`)).rows[0]!.id
      for (const [patch, before] of [[`{"note":null}`, `{"note":"old"}`], [`{"note":null}`, `{}`], [`{"note":"new"}`, `{"note":"old"}`]])
        await tx.execute(sql`INSERT INTO app_record_events (record_id, app_id, team_id, kind, op, via, patch, before) VALUES (${rec}, ${id}, ${s.teamId}, 'entry', 'update', 'app', ${patch}::jsonb, ${before}::jsonb)`)
      const dry = await runExpress7Migration(tx as Client, { apply: false, teamId: s.teamId })
      expect(dry.apps[0]).toMatchObject({ status: `migrate`, leftOutWrites: 4, overwritten: 1 })
      expect(formatExpress7Report(dry)).toContain(`left-out values, team ${s.teamId}: apps 1 (a later version 0, of those converted from format 6 on write 0), stored values set to null since: at most 1`)
      const was = await versions(tx, id)
      expect((await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })).totals).toMatchObject({ migrate: 1, versionsWritten: 1 })
      expect((await versions(tx, id)).slice(0, was.length)).toEqual(was)
      expect(JSON.stringify((await appRow(tx, id)).express)).toMatch(KEPT)
      expect((await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })).apps[0]).toMatchObject({ status: `current` })
    })
  })

  it(`a self-hosted instance that ran the first migration runs once more, then never again`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const id = await s.app(`tracker-${id8()}`, TIME_TRACKER)
      await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      await asEarlierConverter(tx, id)
      await tx.execute(sql`DELETE FROM data_migrations WHERE name LIKE 'express7%'`)
      await tx.execute(sql`INSERT INTO data_migrations (name, report) VALUES ('express7', '{}'::jsonb)`)
      expect((await migrateExpress7Once(tx as Client))!.apps.find((a) => a.id === id)).toMatchObject({ status: `migrate` })
      expect(JSON.stringify((await appRow(tx, id)).express)).toMatch(KEPT)
      expect(await migrateExpress7Once(tx as Client)).toBeNull()
    })
  })

  it(`a served app that a later check holds keeps serving what it has`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const id = await s.app(`tracker-${id8()}`, TIME_TRACKER)
      await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      await tx.execute(sql`UPDATE apps SET package = ${JSON.stringify(HELD)}::jsonb WHERE id = ${id}::uuid`)
      const before = JSON.stringify([await appRow(tx, id), await versions(tx, id)])
      const again = await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      expect(again.apps[0]).toMatchObject({ status: `held` })
      expect(JSON.stringify([await appRow(tx, id), await versions(tx, id)])).toBe(before)
    })
  })

  it(`publishHeld publishes a held app`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const slug = `held-${id8()}`
      const held = await s.app(slug, HELD)
      await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId, publishHeld: [slug] })
      expect((await appRow(tx, held)).express).toMatchObject({ format: `exponential-app` })
    })
  })

  it(`a format 6 version write is refused; PascalCase kinds resolve to the stored spelling`, async () => {
    await inRollback(async (tx) => {
      const s = await seed(tx)
      const tracker = await s.app(`tracker-${id8()}`, TIME_TRACKER)
      await runExpress7Migration(tx as Client, { apply: true, teamId: s.teamId })
      const { loadApp } = await import(`@/lib/apps/records-service`)
      const app = await loadApp(tx as never, { id: tracker })
      await expect(writeVersionInTx(tx as never, app, TIME_TRACKER, { note: null, sessionId: null, createdBy: s.userId, byOwner: true })).rejects.toThrow(FORMAT6_RETIRED)
      // The records service's alias: a format 7 host's `Entry` is the stored `entry`.
      expect(storedKindOf(app, `Entry`)).toBe(`entry`)
      expect(storedKindOf(app, `entry`)).toBe(`entry`)
      expect(storedKindOf({ package: null, express: app.express }, `Entry`)).toBe(`Entry`)
    })
  })
})
