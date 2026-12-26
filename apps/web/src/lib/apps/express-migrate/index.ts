// #VAPP-324: the format 7 flag day's stored-data migration
// (docs/spec/apps-flag-day.md). `scripts/express-flag-day.ts` runs it on the
// cloud (a dry run first, then `--apply`); a self-hosted instance runs it
// once at boot (`migrateExpress7Once`).
//
// Per app, in its own transaction with the app row locked:
//   - its PUBLISHED format 6 package (`apps.package`) and, when the head is
//     ahead, its HEAD (`apps.draft_package`) go through the mechanical
//     converter (#3834, `convertPackage6`, with the app agent's triggers) and
//     become format 7 versions: new `app_versions` rows (format 7,
//     `package_hash` = the envelope's content address) numbered after the
//     head; `apps.express` / `express_hash` / `express_draft` serve them;
//   - every format 6 version stays where it is, marked `superseded_at` (the
//     rollback re-serves them: docs/spec/apps-flag-day.md);
//   - `apps.package` / `draft_package` and every record stay as they are:
//     clients older than the cutover keep running them (path b).
// An app whose ACTIONS lose something in the conversion (a converter issue
// outside `/tests`: the app reads surface state or a host binding) is HELD:
// its converted head lands on `express_draft` only, nothing is published, and
// the report names it for a person (its editor reworks it by hand), unless
// `publishHeld` lists it. So is an app the engine refuses (engine-check.ts)
// or the web renderer would not paint (renderer-check.ts, #VAPP-328). Issues under `/tests` only drop those tests (the
// records service keeps enforcing the policies they checked).
//
// Idempotent: the converter is deterministic, so a version whose hash the app
// already holds is reused, an app already serving the converted packages is
// `current`, and superseded rows keep their first mark. A dry run is one
// read-only transaction.

import { and, asc, eq, inArray, isNull, sql } from "drizzle-orm"
import { convertPackage6, envelopeHash, kindName7, type ConvertIssue } from "@exponential_app/eui/host/package7"
import type { db as appDb } from "@/db/connection"
import { agents, appRecords, appVersions, apps, dataMigrations } from "@/db/schema"
import { expressIssue, packageBytes } from "@/lib/apps/express"
import { APP_PACKAGE_MAX_BYTES } from "@exp/domain-contract/apps"
import { engineFindings, leftOutFields, portLines, portsLine, screenCallsLine, sealedWritesLine } from "./engine-check"
import { rendererFindings } from "./renderer-check"

export type MigrationDb = Pick<typeof appDb, `execute` | `transaction` | `select` | `delete`>

export interface ConvertedVersion {
  /** The format 6 version it came from. */
  from: number
  /** The format 7 version number it is (or will be) stored as. */
  number: number
  hash: string
  /** Reused: the app already holds a format 7 row with this hash. */
  reused: boolean
  issues: ConvertIssue[]
  warnings: Record<string, number>
  /** #VAPP-328: its bytes, when the conversion grew it past the package cap (published whole). */
  overCap?: number
}

export interface AppReport {
  id: string
  slug: string
  teamId: string
  trashed: boolean
  /** `current` = already serves exactly these packages; `migrate` = written
   *  (or would be); `held` = converted, but its actions lost something: a
   *  draft only, for a person; `skip` = no format 6 package; `failed`. */
  status: `current` | `migrate` | `held` | `skip` | `failed`
  reason?: string
  publishedFrom: number
  headFrom: number
  published?: ConvertedVersion
  head?: ConvertedVersion
  /** Stored kind → its format 7 name (the records keep the stored one until the cutover). */
  kinds: Record<string, string>
  /** #VAPP-340: the converted ports' status line (`name: kind served | screen upstream | expose upstream (broker) | UNSERVED`), absent when none. */
  ports?: string
  /** #VAPP-340: the screens' direct host calls (`name served | UNSERVED`), absent when none. */
  screenCalls?: string
  /** #VAPP-342: the app's writes into a session (`name sealed | UNSEALED`), absent when none. */
  sealedWrites?: string
  /** #VAPP-360: `update` fields of the format 7 package it serves NOW that a left-out optional param overwrites with null, absent when none. */
  leftOutWrites?: number
  /** Stored values of those fields that an update has set to null since the app serves format 7 (a form that emptied one counts too: at most this many were lost). */
  overwritten?: number
  /** Edited since the conversion: this script leaves it alone. */
  edited?: boolean
  /** That later version was itself converted from a format 6 package on its write (`app_versions.package6`), not written in format 7. */
  fromFormat6?: boolean
  records: Record<string, number>
  supersededVersions: number
}

export interface Express7Report {
  mode: `dry-run` | `apply`
  startedAt: string
  finishedAt: string
  ok: boolean
  totals: { apps: number; current: number; migrate: number; held: number; skip: number; failed: number; versionsWritten: number; versionsSuperseded: number; records: number }
  apps: AppReport[]
}

export interface Express7Options {
  apply: boolean
  /** Held apps (id or slug) to publish anyway. */
  publishHeld?: readonly string[]
  /** Only these apps (id or slug); default every app. */
  only?: readonly string[]
  /** The engine guard (default on; off only where the wasm is not built). */
  engineCheck?: boolean
  /** Only this team's apps (the real-DB tests run side by side). */
  teamId?: string
  now?: Date
}

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** Converter issues that change what an action does (outside `/tests`). */
export const actionIssues = (issues: readonly ConvertIssue[]) => issues.filter((i) => !i.path.startsWith(`/tests`))

const countCodes = (list: readonly ConvertIssue[]) => list.reduce<Record<string, number>>((acc, w) => ((acc[w.code] = (acc[w.code] ?? 0) + 1), acc), {})

/** One format 6 package → its hashed format 7 envelope (or why not). */
export async function convertStored(pkg: unknown, triggers: unknown): Promise<{ envelope: Record<string, unknown>; hash: string; issues: ConvertIssue[]; warnings: ConvertIssue[] } | { error: string }> {
  if (!isObject(pkg) || pkg.formatVersion !== 6) return { error: `not a format 6 package (formatVersion ${isObject(pkg) ? String(pkg.formatVersion) : `none`})` }
  const converted = convertPackage6({ package: pkg, triggers })
  if (Object.keys(converted.assets).length > 0) return { error: `the conversion carries assets (${Object.keys(converted.assets).join(`, `)}): synced apps do not store asset bytes yet` }
  const hash = envelopeHash(converted.envelope)
  const envelope = { ...converted.envelope, hash }
  // #VAPP-328: the migration is no one's write, so the package cap (a write
  // rule) does not refuse it: an envelope the conversion grew past it is
  // published whole with the warning `overCap` (its next save is refused
  // with the cap's message until it is trimmed).
  const issue = await expressIssue(envelope, { cap: false })
  if (issue) return { error: `the converted envelope is refused: ${issue}` }
  const bytes = packageBytes(envelope)
  const overCap: ConvertIssue[] = bytes > APP_PACKAGE_MAX_BYTES ? [{ path: `/`, code: `overCap`, detail: String(bytes) }] : []
  return { envelope, hash, issues: converted.issues, warnings: [...converted.warnings, ...overCap] }
}

/** The note of every version this migration writes. */
export const migrationNote = (from: number) => `Format 7 (converted from v${from})`

/** A format 7 row this migration wrote: its note, and no author or session (#VAPP-339). */
export const isMigrationVersion = (v: { note: string | null; createdBy: string | null; sessionId: string | null }) =>
  v.createdBy === null && v.sessionId === null && /^Format 7 \(converted from v\d+\)$/.test(v.note ?? ``)

const matches = (app: { id: string; slug: string }, list: readonly string[] | undefined) => !!list?.some((x) => x === app.id || x === app.slug)

async function migrateApp(client: MigrationDb, appId: string, options: Express7Options): Promise<{ report: AppReport; written: number }> {
  return client.transaction(async (tx) => {
    // A dry run is a read-only transaction: no row lock there.
    const [app] = options.apply ? await tx.select().from(apps).where(eq(apps.id, appId)).for(`update`) : await tx.select().from(apps).where(eq(apps.id, appId))
    const base: AppReport = {
      id: appId,
      slug: app?.slug ?? ``,
      teamId: app?.teamId ?? ``,
      trashed: !!app?.deletedAt,
      status: `skip`,
      publishedFrom: app?.publishedVersion ?? 0,
      headFrom: app?.headVersion ?? 0,
      kinds: {},
      records: {},
      supersededVersions: 0,
    }
    if (!app) return { report: { ...base, status: `failed`, reason: `gone` }, written: 0 }
    const records6 = { ...(isObject(app.draftPackage) && isObject(app.draftPackage.records) ? app.draftPackage.records : {}), ...(isObject(app.package) && isObject(app.package.records) ? app.package.records : {}) }
    base.kinds = Object.fromEntries(Object.keys(records6).sort().map((k) => [k, kindName7(k)]))
    for (const row of await tx.select({ kind: appRecords.kind, n: sql<number>`count(*)::int` }).from(appRecords).where(and(eq(appRecords.appId, appId), isNull(appRecords.deletedAt))).groupBy(appRecords.kind))
      base.records[row.kind] = row.n
    const versions6 = await tx
      .select({ number: appVersions.number, supersededAt: appVersions.supersededAt })
      .from(appVersions)
      .where(and(eq(appVersions.appId, appId), eq(appVersions.format, 6)))
    base.supersededVersions = versions6.length
    const served = isObject(app.express) ? app.express : app.expressDraft
    const leftOut = isObject(served) && isObject(served.body) ? leftOutFields(served.body) : []
    if (leftOut.length) {
      base.leftOutWrites = leftOut.length
      const counted = await tx.execute<{ n: number }>(sql`
        SELECT count(*)::int AS n FROM app_record_events e CROSS JOIN LATERAL jsonb_each(e.patch) p
        WHERE e.app_id = ${appId} AND e.op = 'update' AND e.via <> 'migration' AND jsonb_typeof(e.patch) = 'object'
          AND p.key IN (${sql.join([...new Set(leftOut)].map((f) => sql`${f}`), sql`, `)})
          AND p.value = 'null'::jsonb AND coalesce(e.before -> p.key, 'null'::jsonb) <> 'null'::jsonb
          AND e.created_at >= (SELECT min(v.created_at) FROM app_versions v WHERE v.app_id = ${appId} AND v.format = 7)`)
      base.overwritten = counted.rows[0]?.n ?? 0
    }
    // #VAPP-339: a published (or head) version that is a format 7 write this
    // script did not make (a person's or an agent's, e.g. a held app's
    // rework) is newer than anything `apps.package` holds: converting the
    // frozen format 6 package again would replace it (a held one would even
    // unpublish it). Such an app is left as it is.
    const own7 = await tx
      .select({ number: appVersions.number, note: appVersions.note, converted: sql<boolean>`${appVersions.package6} IS NOT NULL`, createdBy: appVersions.createdBy, sessionId: appVersions.sessionId })
      .from(appVersions)
      .where(and(eq(appVersions.appId, appId), eq(appVersions.format, 7)))
    const editorVersion = own7.find((v) => (v.number === app.publishedVersion || v.number === app.headVersion) && !isMigrationVersion(v))
    if (editorVersion)
      return {
        report: { ...base, edited: true, ...(editorVersion.converted ? { fromFormat6: true } : {}), status: `current`, reason: `v${editorVersion.number} (the ${editorVersion.number === app.publishedVersion ? `published` : `head`} version) is a format 7 write, not this migration's: left as it is` },
        written: 0,
      }
    const headAhead = app.headVersion > app.publishedVersion && app.draftPackage !== null
    const publishedPkg = app.publishedVersion > 0 ? app.package : null
    const headPkg = headAhead ? app.draftPackage : null
    if (!publishedPkg && !headPkg) return { report: { ...base, status: `skip`, reason: app.headVersion === 0 ? `no version` : `no format 6 package` }, written: 0 }
    // #VAPP-328: a trashed app whose packages predate format 6 (no
    // formatVersion) has nothing the converter reads; nobody runs it, so it
    // is skipped with a note instead of failing the run.
    if (app.deletedAt && [publishedPkg, headPkg].every((p) => !p || !isObject(p) || p.formatVersion === undefined))
      return { report: { ...base, status: `skip`, reason: `trashed, and its package predates format 6 (no formatVersion): left as it is` }, written: 0 }
    const triggers = app.agentId ? ((await tx.select({ triggers: agents.triggers }).from(agents).where(eq(agents.id, app.agentId)))[0]?.triggers ?? null) : null

    const fail = (reason: string) => ({ report: { ...base, status: `failed` as const, reason }, written: 0 })
    const pub = publishedPkg ? await convertStored(publishedPkg, triggers) : null
    if (pub && `error` in pub) return fail(`published v${app.publishedVersion}: ${pub.error}`)
    const head = headPkg ? await convertStored(headPkg, triggers) : null
    if (head && `error` in head) return fail(`head v${app.headVersion}: ${head.error}`)

    // The engine guard: the checker over the converted body and its tests (engine-check.ts).
    const findings = options.engineCheck === false ? [] : [...new Set((await Promise.all([pub, head].map((c) => (c ? engineFindings(c.envelope) : [])))).flat())]
    // #VAPP-328: the web renderer's package check ("This app needs an update").
    const painted = [...new Set([pub, head].flatMap((c) => (c ? rendererFindings(c.envelope) : [])))]
    const held = ([pub, head].some((c) => c && actionIssues(c.issues).length > 0) || findings.length > 0 || painted.length > 0) && !matches(app, options.publishHeld)
    const existing = await tx
      .select({ number: appVersions.number, packageHash: appVersions.packageHash })
      .from(appVersions)
      .where(and(eq(appVersions.appId, appId), eq(appVersions.format, 7)))
      .orderBy(asc(appVersions.number))
    const numberOf = (hash: string) => existing.find((v) => v.packageHash === hash)?.number
    let next = app.headVersion
    const plan = (c: NonNullable<typeof pub>, from: number): ConvertedVersion => {
      const found = numberOf(c.hash)
      const over = c.warnings.find((w) => w.code === `overCap`)
      return { from, number: found ?? ++next, hash: c.hash, reused: found !== undefined, issues: c.issues, warnings: countCodes(c.warnings), ...(over ? { overCap: Number(over.detail) } : {}) }
    }
    // Held: nothing publishes; the head (else the published one) becomes the draft.
    const published = pub && !held ? plan(pub, app.publishedVersion) : undefined
    const draftSource = head ?? (held ? pub : null)
    const headVersion = draftSource ? plan(draftSource, head ? app.headVersion : app.publishedVersion) : undefined
    const portsOf = head ?? pub
    const ports = portsOf ? portsLine(portLines((portsOf.envelope.body ?? {}) as Record<string, unknown>)) : null
    const calls = portsOf ? screenCallsLine((portsOf.envelope.body ?? {}) as Record<string, unknown>) : null
    const sealed = portsOf ? sealedWritesLine((portsOf.envelope.body ?? {}) as Record<string, unknown>) : null
    const report: AppReport = { ...base, status: held ? `held` : `migrate`, published, head: headVersion, ...(ports ? { ports } : {}), ...(calls ? { screenCalls: calls } : {}), ...(sealed ? { sealedWrites: sealed } : {}) }
    if (held) {
      const lost = actionIssues([...(pub?.issues ?? []), ...(head?.issues ?? [])]).map((i) => `${i.code} at ${i.path}`)
      if (painted.length) lost.push(`the web renderer refuses it (needs an update): ${painted.slice(0, 8).join(`; `)}${painted.length > 8 ? `; and ${painted.length - 8} more` : ``}`)
      if (findings.length) lost.push(`the engine refuses or fails it: ${findings.slice(0, 8).join(`; `)}${findings.length > 8 ? `; and ${findings.length - 8} more` : ``}`)
      report.reason = `its actions lose something in the conversion (${lost.join(`; `)}): a draft only, for a person`
    }

    // #VAPP-360: converted AGAIN (a later converter or a stricter check) and
    // held now: what the app serves stays, it is never unpublished.
    if (held && isObject(app.express)) return { report: { ...report, published: undefined, head: undefined, reason: `${report.reason}; it keeps serving its earlier conversion` }, written: 0 }

    const wantExpress = published ? (pub as { envelope: Record<string, unknown> }).envelope : null
    const wantDraft = headVersion ? (draftSource as { envelope: Record<string, unknown> }).envelope : null
    const current =
      (app.expressHash ?? null) === (published?.hash ?? null) &&
      ((app.expressDraft as { hash?: string } | null)?.hash ?? null) === (headVersion?.hash ?? null) &&
      [published, headVersion].every((v) => !v || v.reused) &&
      versions6.every((v) => v.supersededAt !== null)
    if (current) return { report: { ...report, status: `current` }, written: 0 }
    if (!options.apply) return { report, written: 0 }

    await tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'on', true)`)
    let written = 0
    for (const [v, env, source] of [
      [published, wantExpress, publishedPkg],
      [headVersion, wantDraft, head ? headPkg : publishedPkg],
    ] as const) {
      if (!v || !env || v.reused || (v === headVersion && published && v.hash === published.hash)) continue
      // `package6` = its source: a later publish of it keeps `apps.package` on it.
      await tx.insert(appVersions).values({ appId, teamId: app.teamId, number: v.number, package: env, format: 7, packageHash: v.hash, package6: source as Record<string, unknown> | null, note: migrationNote(v.from), createdBy: null, sessionId: null })
      written++
    }
    await tx
      .update(apps)
      .set({
        express: wantExpress,
        expressHash: published?.hash ?? null,
        expressDraft: wantDraft,
        headVersion: Math.max(app.headVersion, published?.number ?? 0, headVersion?.number ?? 0),
        ...(published ? { publishedVersion: published.number } : {}),
      })
      .where(eq(apps.id, appId))
    await tx
      .update(appVersions)
      .set({ supersededAt: options.now ?? new Date() })
      .where(and(eq(appVersions.appId, appId), eq(appVersions.format, 6), isNull(appVersions.supersededAt)))
    return { report, written }
  }, options.apply ? undefined : { accessMode: `read only` })
}

/** THE entry (the script's and boot's). Dry run unless `apply`. */
export async function runExpress7Migration(client: MigrationDb, options: Express7Options): Promise<Express7Report> {
  const startedAt = new Date().toISOString()
  const rows = await client
    .select({ id: apps.id, slug: apps.slug })
    .from(apps)
    .where(options.teamId ? eq(apps.teamId, options.teamId) : undefined)
    .orderBy(asc(apps.createdAt), asc(apps.id))
  const ids = rows.filter((r) => !options.only?.length || matches(r, options.only)).map((r) => r.id)
  const reports: AppReport[] = []
  let versionsWritten = 0
  for (const id of ids) {
    try {
      const { report, written } = await migrateApp(client, id, options)
      reports.push(report)
      versionsWritten += written
    } catch (e) {
      const row = rows.find((r) => r.id === id)!
      reports.push({ id, slug: row.slug, teamId: ``, trashed: false, status: `failed`, reason: e instanceof Error ? e.message : String(e), publishedFrom: 0, headFrom: 0, kinds: {}, records: {}, supersededVersions: 0 })
    }
  }
  const count = (s: AppReport[`status`]) => reports.filter((r) => r.status === s).length
  return {
    mode: options.apply ? `apply` : `dry-run`,
    startedAt,
    finishedAt: new Date().toISOString(),
    ok: count(`failed`) === 0,
    totals: {
      apps: reports.length,
      current: count(`current`),
      migrate: count(`migrate`),
      held: count(`held`),
      skip: count(`skip`),
      failed: count(`failed`),
      versionsWritten,
      versionsSuperseded: reports.reduce((n, r) => n + (r.status === `skip` || r.status === `failed` ? 0 : r.supersededVersions), 0),
      records: reports.reduce((n, r) => n + Object.values(r.records).reduce((a, b) => a + b, 0), 0),
    },
    apps: reports,
  }
}

/** The name of this migration's `data_migrations` row (self-hosted boot). */
export const EXPRESS7_MIGRATION = `express7`
/** #VAPP-360: the second run, for the instances the first one converted before
 *  the converter kept left-out values and guarded list indexes. It converts
 *  only what nobody edited since (`editorVersion`), as new versions. */
export const EXPRESS7_AGAIN = `express7-left-out-values`

/** Boot of a self-hosted instance: one run per marker (replicas take turns on an
 *  advisory lock; the marker is written when a run finishes). */
export async function migrateExpress7Once(client: MigrationDb): Promise<Express7Report | null> {
  return client.transaction(async (tx) => {
    await tx.execute(sql`SELECT pg_advisory_xact_lock(hashtext(${`data_migration:${EXPRESS7_MIGRATION}`}))`)
    const [done] = await tx.select({ name: dataMigrations.name }).from(dataMigrations).where(eq(dataMigrations.name, EXPRESS7_AGAIN)).limit(1)
    if (done) return null
    const report = await runExpress7Migration(client, { apply: true })
    console[report.ok ? `log` : `error`](`[express7-migrate]\n${formatExpress7Report(report)}`)
    await tx.insert(dataMigrations).values([{ name: EXPRESS7_MIGRATION, report }, { name: EXPRESS7_AGAIN, report }]).onConflictDoNothing()
    return report
  })
}

/** The report as the operator reads it: one line per app, then the totals. */
export function formatExpress7Report(report: Express7Report): string {
  const lines = [`format 7 flag day (${report.mode}), ${report.startedAt} → ${report.finishedAt}`]
  for (const a of report.apps) {
    const v = (c?: ConvertedVersion) => (c ? `v${c.from}→v${c.number}${c.reused ? ` (have)` : ``} ${c.hash.slice(0, 19)}… issues ${c.issues.length} warnings ${Object.values(c.warnings).reduce((x, y) => x + y, 0)}${c.overCap ? ` overCap: ${c.overCap}` : ``}` : `-`)
    const kinds = Object.entries(a.kinds).map(([k, n]) => `${k}→${n}`).join(` `)
    const recs = Object.entries(a.records).map(([k, n]) => `${k}:${n}`).join(` `)
    lines.push(`${a.status.padEnd(7)} ${a.id} ${a.slug}${a.trashed ? ` (trashed)` : ``} | published ${v(a.published)} | head ${v(a.head)} | kinds ${kinds || `-`}${a.ports ? ` | ports ${a.ports}` : ``}${a.screenCalls ? ` | screen calls ${a.screenCalls}` : ``}${a.sealedWrites ? ` | sealed writes ${a.sealedWrites}` : ``} | records ${recs || `-`} | format 6 kept ${a.supersededVersions}${a.reason ? ` | ${a.reason}` : ``}`)
  }
  const t = report.totals
  // #VAPP-340: the port-kind gate's own line: every app with a port no synced host serves (held).
  const unserved = report.apps.filter((a) => a.ports?.includes(`UNSERVED`))
  const calls = report.apps.filter((a) => a.screenCalls?.includes(`UNSERVED`))
  // #VAPP-342: the writes into a session no host seals (refused in an end-to-end encrypted chat): held.
  const unsealed = report.apps.filter((a) => a.sealedWrites?.includes(`UNSEALED`))
  lines.push(`sealed writes: ${unsealed.length ? `${unsealed.length} app(s) write into a session unsealed (held): ${unsealed.map((a) => `${a.slug} (${a.sealedWrites})`).join(`; `)}` : `every write into a session is sealed`}`)
  lines.push(`screen calls: ${calls.length ? `${calls.length} app(s) call a host function no format 7 view runs (held): ${calls.map((a) => `${a.slug} (${a.screenCalls})`).join(`; `)}` : `every screen call is served`}`)
  // #VAPP-360: the served packages a left-out value can overwrite. This script converts its own again; an edited one is a person's to look at.
  const leftOut = report.apps.filter((a) => a.leftOutWrites)
  lines.push(`left-out values: ${leftOut.length ? `${leftOut.length} app(s) overwrite a stored value with null when a call leaves it out: ${leftOut.map((a) => `${a.slug} (${a.leftOutWrites}, ${a.status})`).join(`; `)}` : `every app keeps them`}`)
  // Per team, numbers only (its id): what a coordinator passes on.
  for (const team of [...new Set(leftOut.map((a) => a.teamId))].sort()) {
    const own = leftOut.filter((a) => a.teamId === team)
    lines.push(`left-out values, team ${team}: apps ${own.length} (a later version ${own.filter((a) => a.edited).length}, of those converted from format 6 on write ${own.filter((a) => a.fromFormat6).length}), stored values set to null since: at most ${own.reduce((n, a) => n + (a.overwritten ?? 0), 0)}`)
  }
  lines.push(`port kinds: ${unserved.length ? `${unserved.length} app(s) declare a port no format 7 host serves (held): ${unserved.map((a) => `${a.slug} (${a.ports})`).join(`; `)}` : `every port is served`}`)
  lines.push(`apps ${t.apps}: migrate ${t.migrate}, current ${t.current}, held ${t.held}, skip ${t.skip}, failed ${t.failed}; format 7 versions written ${t.versionsWritten}; format 6 versions kept as superseded ${t.versionsSuperseded}; records (unchanged) ${t.records}`)
  return lines.join(`\n`)
}


// ── Rollback (docs/spec/apps-flag-day.md §Rollback) ──────────────────────

export interface RollbackApp {
  id: string
  slug: string
  /** The pointers it gets back: the format 6 version whose package IS the
   *  frozen `apps.package` (else the newest format 6 one), the newest format 6 head. */
  published: number
  head: number
  /** The format 7 versions it drops (kept in this report, package included: the backup holds them too). */
  dropped: { number: number; packageHash: string | null; note: string | null; package: unknown }[]
}

export interface RollbackReport {
  mode: `dry-run` | `apply`
  startedAt: string
  finishedAt: string
  apps: RollbackApp[]
}

/** Undo the flag day on the data: every format 7 version row goes (a later
 *  old-code write takes head + 1), the pointers return to the format 6
 *  versions, `express*` empties, the superseded marks clear, the
 *  self-hosted marker goes. `apps.package`, `draft_package` and the records
 *  were never touched. Run it BEFORE redeploying the previous image. */
export async function rollbackExpress7(client: MigrationDb, options: { apply: boolean; teamId?: string; only?: readonly string[] }): Promise<RollbackReport> {
  const startedAt = new Date().toISOString()
  const rows = await client
    .select({ id: apps.id, slug: apps.slug })
    .from(apps)
    .where(options.teamId ? eq(apps.teamId, options.teamId) : undefined)
    .orderBy(asc(apps.createdAt), asc(apps.id))
  const out: RollbackApp[] = []
  for (const row of rows.filter((r) => !options.only?.length || matches(r, options.only))) {
    const report = await client.transaction(
      async (tx) => {
        const [app] = options.apply ? await tx.select().from(apps).where(eq(apps.id, row.id)).for(`update`) : await tx.select().from(apps).where(eq(apps.id, row.id))
        if (!app) return null
        const all = await tx
          .select({ number: appVersions.number, format: appVersions.format, packageHash: appVersions.packageHash, note: appVersions.note, package: appVersions.package })
          .from(appVersions)
          .where(eq(appVersions.appId, row.id))
          .orderBy(asc(appVersions.number))
        const f6 = all.filter((v) => v.format === 6)
        const f7 = all.filter((v) => v.format === 7)
        if (f7.length === 0 && app.express === null && app.expressDraft === null) return null
        const frozen = JSON.stringify(app.package)
        const published = app.package === null ? 0 : ([...f6].reverse().find((v) => JSON.stringify(v.package) === frozen)?.number ?? f6.at(-1)?.number ?? 0)
        const head = f6.at(-1)?.number ?? 0
        const r: RollbackApp = { id: row.id, slug: row.slug, published, head, dropped: f7.map((v) => ({ number: v.number, packageHash: v.packageHash, note: v.note, package: v.package })) }
        if (!options.apply) return r
        await tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'on', true)`)
        await tx.delete(appVersions).where(and(eq(appVersions.appId, row.id), eq(appVersions.format, 7)))
        await tx.update(apps).set({ publishedVersion: published, headVersion: head, express: null, expressDraft: null, expressHash: null }).where(eq(apps.id, row.id))
        await tx.update(appVersions).set({ supersededAt: null }).where(eq(appVersions.appId, row.id))
        return r
      },
      options.apply ? undefined : { accessMode: `read only` }
    )
    if (report) out.push(report)
  }
  if (options.apply && !options.teamId && !options.only?.length) await client.delete(dataMigrations).where(inArray(dataMigrations.name, [EXPRESS7_MIGRATION, EXPRESS7_AGAIN]))
  return { mode: options.apply ? `apply` : `dry-run`, startedAt, finishedAt: new Date().toISOString(), apps: out }
}

export function formatRollbackReport(report: RollbackReport): string {
  const lines = [`format 7 ROLLBACK (${report.mode}), ${report.startedAt} → ${report.finishedAt}`]
  for (const a of report.apps) lines.push(`${a.id} ${a.slug} | published → v${a.published}, head → v${a.head} | drops format 7 ${a.dropped.map((d) => `v${d.number}`).join(` `) || `-`}`)
  lines.push(`apps ${report.apps.length}; format 7 versions dropped ${report.apps.reduce((n, a) => n + a.dropped.length, 0)}`)
  return lines.join(`\n`)
}
