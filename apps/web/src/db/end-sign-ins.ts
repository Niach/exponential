/**
 * Ends sign-ins: of some people, of everyone, or one by one. A dry run shows
 * what it would end and writes a plan; --apply ends what that plan holds.
 *
 * In the web container (it reads the container's DATABASE_URL):
 *   bun apps/web/src/db/end-sign-ins.ts --people <user id>[,<user id>…] --plan <file>
 *   bun apps/web/src/db/end-sign-ins.ts --people-file <path> --plan <file>   one id per line
 *   bun apps/web/src/db/end-sign-ins.ts --everyone --expect <number of people> --plan <file>
 *   bun apps/web/src/db/end-sign-ins.ts --sign-in <sign-in id>[,…] --plan <file>
 *   then the same line with --apply: it ends only what the plan holds and stops
 *   if more matches now than the dry run showed.
 *
 *   --plan <file>           the dry run writes it (ids and counts only); --apply
 *                           reads it and refuses a plan older than 24 hours or
 *                           made for another command line
 *   --list                  every sign-in with its id, age, kind of client and
 *                           the machines first seen right after it
 *   --made-before <time>    only sign-ins made before it (ISO, with a zone);
 *                           links, codes and connected apps end regardless
 *   --connected-apps        also end what connected (MCP) apps hold: access and
 *                           refresh tokens. All of a person's; with --sign-in
 *                           those made from it
 *   --with-names            also print device names. That output contains
 *                           names people chose: keep it in the terminal
 *   --server-output <dir>   the server build to check (default: /app/.output)
 *   --apply                 end them
 *
 * For people, their open install links and device codes end too. API keys,
 * passkeys and grants stay: a CLI or daemon signed in with an API key
 * (EXP_TOKEN) keeps running. Output: ids and counts, never a token. No row
 * ties a sign-in to a machine: --list shows each sign-in with the devices
 * first seen right after it, and --sign-in ends one at a time.
 *
 * Before a run: the server must be the version that checks each sign-in
 * (--apply refuses an older build). The server's caches hold a sign-in for up
 * to 30 seconds after it ended, and live connection tickets until they
 * expire. Run the people whose machines run CI or the Assistant last, or with
 * --made-before, after checking those machines (the dry run lists them). A
 * daemon on a sign-in takes work again after `exponential login` there and
 * a restart of the daemon. --server-output is for tests, not for prod.
 *
 * Known limit of the people list: someone who minted a personal key on the
 * web, used it from a script and revoked it, and never had a desktop app,
 * CLI or device, or whose member-space key was deleted since, leaves no
 * trace and is not on it.
 *
 * Whom to give it: end-sign-ins-people.sql (read-only) lists the people with
 * an API key now or before, by internal id.
 */
import { createHash } from "node:crypto"
import { and, count, eq, gt, gte, inArray, isNotNull, isNull, lt, or, type SQL } from "drizzle-orm"
import type { PgTable } from "drizzle-orm/pg-core"
import type { db as Db } from "@/db/connection"
import { apikeys, authSessions, deviceCodes, legacyOauthAccessTokens, oauthAccessTokens, oauthRefreshTokens, users } from "@/db/auth-schema"
import { agents, ciJobs, cliInstallTokens, devices, installs, sessions } from "@/db/schema"
import { SIGN_IN_ROW_MARKER } from "@/lib/auth/sign-in-row-marker"

type Database = typeof Db

export type Who = { people: string[] } | { signIns: string[] } | { everyone: true; expect: number }

export interface EndOptions {
  who: Who
  madeBefore: Date | null
  connectedApps: boolean
  list: boolean
  withNames: boolean
  plan: string
  serverOutput: string | null
  apply: boolean
}

export interface PersonReport {
  userId: string
  signIns: number
  browsers: number
  desktops: number
  servers: number
  cloudDevices: number
  appRefreshTokens: number
  appAccessTokens: number
  appLegacyTokens: number
  installLinks: number
  deviceCodes: number
  /** API keys used in the last 30 days: what they run keeps running. */
  keysInUse: number
}

/** What a dry run found for one person; --apply ends no more than this. */
export interface PlannedPerson {
  userId: string
  signInIds: string[]
  appRefreshTokens: number
  appAccessTokens: number
  appLegacyTokens: number
  installLinks: number
  deviceCodes: number
}

export interface Plan {
  version: 1
  madeAt: string
  /** The command line it was made for, without --apply/--plan/--list/--with-names. */
  key: string
  people: PlannedPerson[]
}

export interface SignInRow {
  id: string
  userId: string
  madeAt: Date
  renewedAt: Date
  client: `browser` | `app` | `none`
  /** Devices first seen within MACHINE_WINDOW_MS after it was made. */
  machines: string[]
}

interface DeviceRow {
  id: string
  deviceId: string
  label: string
  kind: string
  lastSeenAt: Date
}

export interface Io {
  print: (line: string) => void
  readPlan: (path: string) => string
  writePlan: (path: string, text: string) => void
  /** True when the server build holds the check of each sign-in. */
  serverChecks: (outputDir: string | null) => boolean
}

const DAY_MS = 24 * 60 * 60 * 1000
const MACHINE_WINDOW_MS = 10 * 60 * 1000
const PLAN_MAX_AGE_MS = DAY_MS
export const SUGGESTED_MADE_BEFORE = `2026-12-17T03:11:30Z`
export const SERVER_MARKER = SIGN_IN_ROW_MARKER
/** What the builds before the marker carry in the same check. */
export const EARLIER_SERVER_MARKER = `The sign-in row could not be read`
const VALUE_FLAGS = [`--people`, `--people-file`, `--sign-in`, `--made-before`, `--expect`, `--plan`, `--server-output`]
const FLAGS = [`--everyone`, `--list`, `--connected-apps`, `--with-names`, `--apply`]

const ids = (value: string) => [...new Set(value.split(/[\s,]+/).filter(Boolean))]

/** Pure: the command line, or an error naming what is wrong with it. */
export function parseEndOptions(argv: readonly string[], readFile: (path: string) => string): EndOptions {
  const values = new Map<string, string>()
  const flags = new Set<string>()
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]!
    if (VALUE_FLAGS.includes(arg)) {
      const value = argv[++i]
      if (!value || value.startsWith(`--`)) throw new Error(`${arg} needs a value`)
      if (values.has(arg)) throw new Error(`${arg} is given twice`)
      values.set(arg, value)
    } else if (FLAGS.includes(arg)) flags.add(arg)
    else throw new Error(`Unknown argument: ${arg}`)
  }
  const chosen = [...[`--people`, `--people-file`, `--sign-in`].filter((flag) => values.has(flag)), ...(flags.has(`--everyone`) ? [`--everyone`] : [])]
  if (chosen.length !== 1) throw new Error(`Choose one of --people, --people-file, --everyone, --sign-in`)
  const list = values.get(`--people`) ?? values.get(`--sign-in`) ?? (values.has(`--people-file`) ? readFile(values.get(`--people-file`)!) : ``)
  if (!flags.has(`--everyone`) && ids(list).length === 0) throw new Error(`${chosen[0]} names nobody`)
  const expect = values.get(`--expect`)
  if (flags.has(`--everyone`) && (expect === undefined || !/^\d+$/.test(expect))) throw new Error(`--everyone needs --expect <number of people>`)
  if (!flags.has(`--everyone`) && expect !== undefined) throw new Error(`--expect goes with --everyone`)
  const plan = values.get(`--plan`)
  if (!plan) throw new Error(`--plan <file> is needed: the dry run writes it, --apply reads it`)
  const before = values.get(`--made-before`)
  const madeBefore = before === undefined ? null : new Date(before)
  if (before !== undefined && (!/T.*(Z|[+-]\d\d:?\d\d)$/.test(before) || Number.isNaN(madeBefore!.getTime()))) {
    throw new Error(`--made-before needs an ISO time with a zone, like 2026-01-31T12:00:00Z`)
  }
  return {
    who: flags.has(`--everyone`) ? { everyone: true, expect: Number(expect) } : values.has(`--sign-in`) ? { signIns: ids(list).sort() } : { people: ids(list).sort() },
    madeBefore,
    connectedApps: flags.has(`--connected-apps`),
    list: flags.has(`--list`),
    withNames: flags.has(`--with-names`),
    plan,
    serverOutput: values.get(`--server-output`) ?? null,
    apply: flags.has(`--apply`),
  }
}

/** What a plan must have been made for: whom, from when, and what. */
export function planKey(options: EndOptions): string {
  const text = JSON.stringify({ who: options.who, madeBefore: options.madeBefore?.toISOString() ?? null, connectedApps: options.connectedApps })
  return createHash(`sha256`).update(text).digest(`hex`)
}

function clientOf(userAgent: string | null): SignInRow[`client`] {
  if (!userAgent) return `none`
  return userAgent.startsWith(`Mozilla/`) ? `browser` : `app`
}

const all = (...conditions: (SQL | undefined)[]) => and(...conditions)

/** The people a run covers, in a stable order; an unknown id stops it. */
async function peopleOf(database: Database, options: EndOptions): Promise<string[]> {
  const { who } = options
  if (`everyone` in who) {
    const everyone = (await database.select({ id: users.id }).from(users).orderBy(users.id)).map((row) => row.id)
    if (everyone.length !== who.expect) throw new Error(`--everyone covers ${everyone.length} people, not ${who.expect}`)
    return everyone
  }
  if (`people` in who) {
    const found = new Set((await database.select({ id: users.id }).from(users).where(inArray(users.id, who.people))).map((row) => row.id))
    const unknown = who.people.filter((id) => !found.has(id))
    if (unknown.length) throw new Error(`Unknown user id: ${unknown.join(`, `)}`)
    return who.people
  }
  const rows = await database.select({ id: authSessions.id, userId: authSessions.userId }).from(authSessions).where(inArray(authSessions.id, who.signIns))
  const found = new Set(rows.map((row) => row.id))
  const unknown = who.signIns.filter((id) => !found.has(id))
  if (unknown.length) throw new Error(`Unknown sign-in id: ${unknown.join(`, `)}`)
  return [...new Set(rows.map((row) => row.userId))].sort()
}

class MoreThanPlanned extends Error {}

/** Ends (or, without `apply`, only counts) one person's, in one transaction. */
async function endForPerson(
  database: Database,
  options: EndOptions,
  userId: string,
  now: Date,
  planned: { madeAt: Date; person: PlannedPerson | undefined } | null
): Promise<{ report: PersonReport; rows: SignInRow[]; machines: DeviceRow[]; signInIds: string[] }> {
  return database.transaction(async (tx) => {
    // Applying a plan: nothing made after the dry run, and no more than it showed.
    const madeBy = planned?.madeAt
    const signIns = await tx
      .select({ id: authSessions.id, createdAt: authSessions.createdAt, updatedAt: authSessions.updatedAt, userAgent: authSessions.userAgent })
      .from(authSessions)
      .where(
        all(
          eq(authSessions.userId, userId),
          `signIns` in options.who ? inArray(authSessions.id, options.who.signIns) : undefined,
          options.madeBefore ? lt(authSessions.createdAt, options.madeBefore) : undefined,
          madeBy ? lt(authSessions.createdAt, madeBy) : undefined
        )
      )
      .orderBy(authSessions.createdAt, authSessions.id)
    const signInIds = signIns.map((row) => row.id)
    if (planned) {
      const allowed = new Set(planned.person?.signInIds ?? [])
      const extra = signInIds.filter((id) => !allowed.has(id))
      if (extra.length) throw new MoreThanPlanned(`person ${userId}: ${extra.length} sign-ins match that the dry run did not show`)
    }
    const since = new Date(now.getTime() - 30 * DAY_MS)
    const machines: DeviceRow[] = await tx
      .select({ id: devices.id, deviceId: devices.deviceId, label: devices.label, kind: devices.kind, lastSeenAt: devices.lastSeenAt })
      .from(devices)
      .where(and(eq(devices.userId, userId), gt(devices.lastSeenAt, since)))
      .orderBy(devices.kind, devices.id)
    const recent = (kind: string) => machines.filter((row) => row.kind === kind).length
    const report: PersonReport = {
      userId,
      signIns: signIns.length,
      browsers: signIns.filter((row) => clientOf(row.userAgent) === `browser`).length,
      desktops: recent(`desktop`),
      servers: recent(`server`),
      cloudDevices: recent(`cloud`),
      appRefreshTokens: 0,
      appAccessTokens: 0,
      appLegacyTokens: 0,
      installLinks: 0,
      deviceCodes: 0,
      keysInUse: (await tx.select({ n: count() }).from(apikeys).where(all(eq(apikeys.referenceId, userId), gt(apikeys.lastRequest, since))))[0]!.n,
    }
    const notMore = (what: keyof Omit<PlannedPerson, `userId` | `signInIds`>, n: number) => {
      if (planned && n > (planned.person?.[what] ?? 0)) throw new MoreThanPlanned(`person ${userId}: ${n} ${what} match, the dry run showed ${planned.person?.[what] ?? 0}`)
    }
    const counted = async (table: PgTable, where: SQL | undefined) => (await tx.select({ n: count() }).from(table).where(where))[0]!.n

    if (options.connectedApps && (!(`signIns` in options.who) || signInIds.length > 0)) {
      const from = <T extends typeof oauthRefreshTokens | typeof oauthAccessTokens>(table: T) =>
        all(
          eq(table.userId, userId),
          isNull(table.revoked),
          gt(table.expiresAt, now),
          `signIns` in options.who ? inArray(table.sessionId, signInIds) : undefined,
          madeBy ? lt(table.createdAt, madeBy) : undefined
        )
      const legacy = all(
        eq(legacyOauthAccessTokens.userId, userId),
        gt(legacyOauthAccessTokens.refreshTokenExpiresAt, now),
        madeBy ? or(isNull(legacyOauthAccessTokens.createdAt), lt(legacyOauthAccessTokens.createdAt, madeBy)) : undefined
      )
      report.appRefreshTokens = await counted(oauthRefreshTokens, from(oauthRefreshTokens))
      report.appAccessTokens = await counted(oauthAccessTokens, from(oauthAccessTokens))
      if (!(`signIns` in options.who)) report.appLegacyTokens = await counted(legacyOauthAccessTokens, legacy)
      notMore(`appRefreshTokens`, report.appRefreshTokens)
      notMore(`appAccessTokens`, report.appAccessTokens)
      notMore(`appLegacyTokens`, report.appLegacyTokens)
      if (options.apply) {
        await tx.update(oauthRefreshTokens).set({ revoked: now }).where(from(oauthRefreshTokens))
        await tx.update(oauthAccessTokens).set({ revoked: now }).where(from(oauthAccessTokens))
        if (!(`signIns` in options.who)) await tx.update(legacyOauthAccessTokens).set({ accessTokenExpiresAt: now, refreshTokenExpiresAt: now }).where(legacy)
      }
    }

    if (!(`signIns` in options.who)) {
      // A cloud device's own token is its host's, not an open link.
      const links = all(
        eq(cliInstallTokens.userId, userId),
        isNull(cliInstallTokens.usedAt),
        isNull(cliInstallTokens.cloudDeviceId),
        gt(cliInstallTokens.expiresAt, now),
        madeBy ? lt(cliInstallTokens.createdAt, madeBy) : undefined
      )
      const codes = all(eq(deviceCodes.userId, userId), gt(deviceCodes.expiresAt, now))
      report.installLinks = await counted(cliInstallTokens, links)
      report.deviceCodes = await counted(deviceCodes, codes)
      notMore(`installLinks`, report.installLinks)
      notMore(`deviceCodes`, report.deviceCodes)
      if (options.apply) {
        await tx.update(cliInstallTokens).set({ expiresAt: now }).where(links)
        await tx.update(deviceCodes).set({ expiresAt: now }).where(codes)
      }
    }

    const rows: SignInRow[] = []
    for (const row of signIns) {
      const seen = options.list
        ? await tx
            .selectDistinct({ deviceId: installs.deviceId })
            .from(installs)
            .where(all(eq(installs.userId, userId), isNotNull(installs.deviceId), gte(installs.createdAt, row.createdAt), lt(installs.createdAt, new Date(row.createdAt.getTime() + MACHINE_WINDOW_MS))))
        : []
      rows.push({ id: row.id, userId, madeAt: row.createdAt, renewedAt: row.updatedAt, client: clientOf(row.userAgent), machines: seen.map((s) => s.deviceId!) })
    }
    if (options.apply && signInIds.length > 0) {
      report.signIns = (await tx.delete(authSessions).where(inArray(authSessions.id, signInIds)).returning({ id: authSessions.id })).length
    }
    return { report, rows, machines, signInIds }
  })
}

/** Machines of these people that ran CI jobs or the Assistant in the last 30 days. */
async function workingMachines(database: Database, people: string[], now: Date): Promise<{ id: string; userId: string; kind: string; label: string; ci: boolean; assistant: boolean }[]> {
  if (people.length === 0) return []
  const since = new Date(now.getTime() - 30 * DAY_MS)
  const theirs = await database.select({ id: devices.id, deviceId: devices.deviceId, userId: devices.userId, kind: devices.kind, label: devices.label }).from(devices).where(inArray(devices.userId, people))
  if (theirs.length === 0) return []
  const ci = new Set(
    (await database.selectDistinct({ id: ciJobs.runnerDeviceId }).from(ciJobs).where(and(inArray(ciJobs.runnerDeviceId, theirs.map((d) => d.id)), gt(ciJobs.queuedAt, since)))).map((row) => row.id)
  )
  const assistant = new Set(
    (
      await database
        .selectDistinct({ deviceId: sessions.deviceId, userId: sessions.userId })
        .from(sessions)
        .innerJoin(agents, eq(agents.id, sessions.agentId))
        .where(and(eq(agents.role, `assistant`), inArray(sessions.userId, people), gt(sessions.updatedAt, since)))
    ).map((row) => `${row.userId} ${row.deviceId}`)
  )
  return theirs
    .map((d) => ({ id: d.id, userId: d.userId, kind: d.kind, label: d.label, ci: ci.has(d.id), assistant: assistant.has(`${d.userId} ${d.deviceId}`) }))
    .filter((d) => d.ci || d.assistant)
    .sort((a, b) => a.userId.localeCompare(b.userId) || a.id.localeCompare(b.id))
}

const touched = (report: PersonReport) => report.signIns + report.appRefreshTokens + report.appAccessTokens + report.appLegacyTokens + report.installLinks + report.deviceCodes > 0

function readPlanFile(io: Io, options: EndOptions, now: Date): Plan {
  let plan: Plan
  try {
    plan = JSON.parse(io.readPlan(options.plan)) as Plan
  } catch {
    throw new Error(`No readable plan at ${options.plan}: run the same line without --apply first`)
  }
  if (plan.version !== 1 || !Array.isArray(plan.people)) throw new Error(`${options.plan} is not a plan of this command`)
  if (plan.key !== planKey(options)) throw new Error(`${options.plan} was made for another command line`)
  const madeAt = new Date(plan.madeAt)
  if (Number.isNaN(madeAt.getTime()) || now.getTime() - madeAt.getTime() > PLAN_MAX_AGE_MS || madeAt > now) throw new Error(`${options.plan} is older than 24 hours: make a new one`)
  return plan
}

const CHECK_LINE = `check its token: a key keeps running, a sign-in stops taking work until someone runs \`exponential login\` there and restarts the daemon`

export async function endSignIns(database: Database, options: EndOptions, io: Io, now = new Date()): Promise<PersonReport[]> {
  const { print } = io
  if (options.apply && !io.serverChecks(options.serverOutput)) {
    throw new Error(`This server build does not check each sign-in yet: deploy it first (or name the build with --server-output)`)
  }
  const plan = options.apply ? readPlanFile(io, options, now) : null
  const whom = plan && `signIns` in options.who ? null : await peopleOf(database, options)
  if (plan && whom) {
    const allowed = new Set(whom)
    const outside = plan.people.filter((person) => !allowed.has(person.userId)).map((person) => person.userId)
    if (outside.length) throw new Error(`${options.plan} names people outside this command line: ${outside.join(`, `)}`)
  }
  const people = plan ? plan.people.map((person) => person.userId) : whom!
  const reports: PersonReport[] = []
  const planned: PlannedPerson[] = []
  if (options.withNames) print(`[contains device names, not for an issue]`)
  for (const userId of people) {
    const result = await endForPerson(database, options, userId, now, plan ? { madeAt: new Date(plan.madeAt), person: plan.people.find((p) => p.userId === userId) } : null).catch((err: unknown) => {
      if (!options.apply) throw err
      const reason = err instanceof Error ? err.message : String(err)
      throw new Error(`Stopped before this person (the ones above are ended): ${err instanceof MoreThanPlanned ? reason : `person ${userId}: ${reason}`}. Make a new plan.`)
    })
    const { report, rows, machines, signInIds } = result
    if (!touched(report)) continue
    reports.push(report)
    planned.push({ userId, signInIds, appRefreshTokens: report.appRefreshTokens, appAccessTokens: report.appAccessTokens, appLegacyTokens: report.appLegacyTokens, installLinks: report.installLinks, deviceCodes: report.deviceCodes })
    if (options.list) {
      for (const row of rows) {
        print(`  sign-in ${row.id} person ${userId} client ${row.client} made ${row.madeAt.toISOString()} renewed ${row.renewedAt.toISOString()} devices ${row.machines.join(`,`) || `-`}`)
      }
    }
    const { userId: person, ...counts } = report
    if (options.apply) print(`[sign-ins-ended] ${JSON.stringify({ at: now.toISOString(), userId: person, ...counts, signInIds })}`)
    else {
      print(`would end ${JSON.stringify({ userId: person, ...counts })}`)
      for (const machine of machines) {
        const name = options.withNames ? ` "${machine.label}"` : ``
        const check = machine.kind === `desktop` || machine.kind === `server` ? `: ${CHECK_LINE}` : ``
        print(`  device ${machine.id} ${machine.kind}${name} last seen ${machine.lastSeenAt.toISOString()}${check}`)
      }
    }
  }
  const sum = (key: Exclude<keyof PersonReport, `userId`>) => reports.reduce((total, report) => total + report[key], 0)
  print(`${people.length} people on the list, ${reports.length} with something to end.`)
  print(
    `${options.apply ? `Ended` : `Would end`}: ${sum(`signIns`)} sign-ins of ${reports.length} people (${sum(`browsers`)} in browsers); their machines of the last 30 days: ${sum(`desktops`)} desktops, ${sum(`servers`)} servers, ${sum(`cloudDevices`)} cloud devices; connected apps: ${options.connectedApps ? `${sum(`appRefreshTokens`)} refresh and ${sum(`appAccessTokens`)} access tokens, ${sum(`appLegacyTokens`)} of the old kind` : `not included (--connected-apps)`}; ${sum(`installLinks`)} install links, ${sum(`deviceCodes`)} device codes.`
  )
  print(`API keys and passkeys stay: ${sum(`keysInUse`)} API keys were used in the last 30 days, and a CLI or daemon signed in with one keeps running.`)
  if (options.apply) return reports

  const working = await workingMachines(database, reports.map((r) => r.userId), now)
  if (working.length) {
    print(`Before you apply, check these machines (CI jobs or the Assistant in the last 30 days); run their owners last or with --made-before:`)
    for (const machine of working) {
      const name = options.withNames ? ` "${machine.label}"` : ``
      print(`  device ${machine.id} ${machine.kind}${name} person ${machine.userId}${machine.ci ? ` ci` : ``}${machine.assistant ? ` assistant` : ``}`)
    }
  }
  print(`To check a desktop or server: head -c5 <data dir>/accounts/*/token (Linux ~/.local/share/exponential, macOS ~/Library/Application Support/at.exponential, or EXP_DATA_DIR). expu_ = an API key: it keeps running. Anything else = a sign-in: it stops taking work until someone runs \`exponential login\` there (an install link or a device code) and then restarts the daemon or the desktop app: a running daemon answers again after the login but takes no work until it restarts. Browsers show the login screen.`)
  if (!options.madeBefore) print(`Suggested: --made-before ${SUGGESTED_MADE_BEFORE}`)
  const text = JSON.stringify({ version: 1, madeAt: now.toISOString(), key: planKey(options), people: planned } satisfies Plan)
  io.writePlan(options.plan, `${text}\n`)
  print(`Nothing was changed. Plan written to ${options.plan}; add --apply to the same line to end what it holds.`)
  return reports
}

/** A file of the row check itself: its own text, with the marker beside it
 *  from the builds that carry one; the marker alone is not the check. */
function holdsRowCheck(text: string): boolean {
  return text.includes(EARLIER_SERVER_MARKER)
}

/** Looks for the check of each sign-in in a server build's files. */
export function buildChecksSignIns(outputDir: string, fs: { readdirSync: typeof import("node:fs").readdirSync; readFileSync: typeof import("node:fs").readFileSync }): boolean {
  const walk = (dir: string): boolean => {
    let entries
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true })
    } catch {
      return false
    }
    for (const entry of entries) {
      const path = `${dir}/${entry.name}`
      if (entry.isDirectory() ? walk(path) : /\.m?js$/.test(entry.name) && holdsRowCheck(fs.readFileSync(path, `utf8`))) return true
    }
    return false
  }
  return walk(`${outputDir}/server`)
}

if ((import.meta as { main?: boolean }).main) {
  try {
    const fs = await import(`node:fs`)
    const { fileURLToPath } = await import(`node:url`)
    const options = parseEndOptions(process.argv.slice(2), (path) => fs.readFileSync(path, `utf8`))
    const { db } = await import(`@/db/connection`)
    const here = fileURLToPath(new URL(`.`, import.meta.url))
    await endSignIns(db, options, {
      print: (line) => console.log(line),
      readPlan: (path) => fs.readFileSync(path, `utf8`),
      writePlan: (path, text) => fs.writeFileSync(path, text, { mode: 0o600 }),
      serverChecks: (dir) => [dir ?? `${here}../../../../.output`, ...(dir ? [] : [`${here}../../.output`])].some((candidate) => buildChecksSignIns(candidate, fs)),
    })
    process.exit(0)
  } catch (err) {
    console.error(err instanceof Error ? err.message : err)
    process.exit(1)
  }
}
