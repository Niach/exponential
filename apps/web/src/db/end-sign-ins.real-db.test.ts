// @vitest-environment node
// The command that ends sign-ins, against the REAL migrated Postgres.
import { afterAll, describe, expect, it } from "vitest"
import { eq, inArray } from "drizzle-orm"
import { probeRealDb } from "@/test/real-db"
import { apikeys, authSessions, oauthAccessTokens, oauthClients, oauthRefreshTokens, passkeys, users } from "@/db/auth-schema"
import { agents, ciJobs, ciRuns, cliInstallTokens, devices, repositories, sessions, teams } from "@/db/schema"
import { buildChecksSignIns, EARLIER_SERVER_MARKER, endSignIns, parseEndOptions, SERVER_MARKER } from "./end-sign-ins"

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'cli_install_tokens') AS ok`)
if (!ready.ok) console.info(`[end-sign-ins.real-db] skipped: ${ready.reason}`)
const { db } = await import(`@/db/connection`)

const HOUR = 60 * 60 * 1000
const people: string[] = []
const teamIds: string[] = []
const clientId = `client-${crypto.randomUUID()}`

async function person() {
  const userId = `end-${crypto.randomUUID()}`
  people.push(userId)
  const now = new Date()
  const later = new Date(now.getTime() + 24 * HOUR)
  await db.insert(users).values({ id: userId, name: `Ending Tester`, email: `${userId}@end.test` } as never)
  const session = (userAgent: string | null, hoursAgo: number) => {
    const at = new Date(now.getTime() - hoursAgo * HOUR)
    return { id: crypto.randomUUID(), token: `tok-${crypto.randomUUID()}`, userId, userAgent, createdAt: at, updatedAt: at, expiresAt: later }
  }
  const [browser, machine] = [session(`Mozilla/5.0 Test`, 48), session(null, 1)]
  await db.insert(authSessions).values([browser, machine])
  await db.insert(devices).values({ id: crypto.randomUUID(), userId, deviceId: `box-${crypto.randomUUID()}`, label: `box`, kind: `server`, lastSeenAt: now } as never)
  await db.insert(oauthClients).values({ id: clientId, clientId, redirectUris: [], createdAt: now, updatedAt: now } as never).onConflictDoNothing()
  for (const made of [browser, machine]) {
    const refreshId = crypto.randomUUID()
    const row = { clientId, sessionId: made.id, userId, expiresAt: later, createdAt: now, scopes: [`mcp`] }
    await db.insert(oauthRefreshTokens).values({ ...row, id: refreshId, token: `r-${refreshId}` } as never)
    await db.insert(oauthAccessTokens).values({ ...row, id: crypto.randomUUID(), token: `a-${refreshId}`, refreshId } as never)
  }
  await db.insert(cliInstallTokens).values({ userId, tokenHash: `h-${crypto.randomUUID()}`, expiresAt: later })
  await db.insert(apikeys).values({ id: crypto.randomUUID(), configId: `default`, key: `k-${crypto.randomUUID()}`, referenceId: userId, createdAt: now, updatedAt: now } as never)
  await db.insert(passkeys).values({ id: crypto.randomUUID(), userId, publicKey: `p`, credentialID: crypto.randomUUID(), counter: 0, deviceType: `x`, backedUp: false } as never)
  return { userId, browser, machine }
}

const plans = new Map<string, string>()
let serverChecks = true
async function run(...argv: string[]) {
  return runOn(db, ...argv)
}
async function runOn(database: typeof db, ...argv: string[]) {
  const lines: string[] = []
  const withPlan = argv.includes(`--plan`) ? argv : [...argv, `--plan`, `plan-${argv.join(` `)}`.replace(` --apply`, ``)]
  const io = { print: (line: string) => lines.push(line), readPlan: (path: string) => plans.get(path) ?? ``, writePlan: (path: string, text: string) => void plans.set(path, text), serverChecks: () => serverChecks }
  const reports = await endSignIns(database, parseEndOptions(withPlan, () => ``), io)
  return { reports, text: lines.join(`\n`) }
}
/** A dry run, then the same line with --apply. */
async function planAndApply(...argv: string[]) {
  await run(...argv)
  return run(...argv, `--apply`)
}
const signInsOf = async (userId: string) => (await db.select({ id: authSessions.id }).from(authSessions).where(eq(authSessions.userId, userId))).map((row) => row.id)
const openAppTokens = async (userId: string) =>
  (await Promise.all([oauthRefreshTokens, oauthAccessTokens].map((table) => db.select({ revoked: table.revoked }).from(table).where(eq(table.userId, userId))))).flat().filter((row) => row.revoked === null).length
const keptOf = async (userId: string) => [
  (await db.select({ id: apikeys.id }).from(apikeys).where(eq(apikeys.referenceId, userId))).length,
  (await db.select({ id: passkeys.id }).from(passkeys).where(eq(passkeys.userId, userId))).length,
]

afterAll(async () => {
  if (!ready.ok || people.length === 0) return
  if (teamIds.length) await db.delete(teams).where(inArray(teams.id, teamIds))
  await db.delete(users).where(inArray(users.id, people))
  await db.delete(oauthClients).where(eq(oauthClients.clientId, clientId))
})

describe(`the command line`, () => {
  const parse = (...argv: string[]) => parseEndOptions([...argv, `--plan`, `p`], () => `b\na\n\na\n`)
  it(`reads whom, and applies only when told`, () => {
    expect(parse(`--people`, `b,a`)).toEqual({ who: { people: [`a`, `b`] }, madeBefore: null, connectedApps: false, list: false, withNames: false, plan: `p`, serverOutput: null, apply: false })
    expect(parse(`--people-file`, `x`).who).toEqual({ people: [`a`, `b`] })
    expect(parse(`--everyone`, `--expect`, `12`, `--apply`)).toMatchObject({ who: { everyone: true, expect: 12 }, apply: true })
  })
  it.each(
    [
      [],
      [`--apply`],
      [`--people`],
      [`--people`, `,`],
      [`--people`, `--apply`],
      [`--everyone`, `--people`, `a`],
      [`--everyone`],
      [`--everyone`, `--expect`, `x`],
      [`--people`, `a`, `--expect`, `1`],
      [`--everyone`, `--expect`, `1`, `--aply`],
      [`--everyone`, `--expect`, `1`, `--made-before`, `2026-01-31`],
      [`--everyone`, `--expect`, `1`, `--made-before`, `2026-01-31T12:00:00`],
    ].map((argv) => [argv])
  )(`refuses %j`, (argv) => expect(() => parse(...argv)).toThrow())
  it(`needs a plan file`, () => expect(() => parseEndOptions([`--people`, `a`], () => ``)).toThrow(`--plan`))
})

describe(`the server build check`, () => {
  const fs = (files: Record<string, string>) => ({
    readdirSync: ((dir: string) => {
      const inside = Object.keys(files).filter((path) => path.startsWith(`${dir}/`)).map((path) => path.slice(dir.length + 1).split(`/`))
      if (inside.length === 0) throw new Error(`ENOENT`)
      return [...new Map(inside.map((parts) => [parts[0]!, { name: parts[0]!, isDirectory: () => parts.length > 1 }])).values()]
    }) as never,
    readFileSync: ((path: string) => files[path]!) as never,
  })
  it(`finds the check in a chunk, and nothing in an older build or none`, () => {
    expect(buildChecksSignIns(`/o`, fs({ "/o/server/index.mjs": `x`, "/o/server/chunks/a.mjs": `const v = "${SERVER_MARKER}"; throw Error("${EARLIER_SERVER_MARKER}")` }))).toBe(true)
    expect(buildChecksSignIns(`/o`, fs({ "/o/server/chunks/a.mjs": `throw Error("${EARLIER_SERVER_MARKER}")` }))).toBe(true)
    expect(buildChecksSignIns(`/o`, fs({ "/o/server/chunks/b.mjs": `const v = "${SERVER_MARKER}"` }))).toBe(false)
    expect(buildChecksSignIns(`/o`, fs({ "/o/server/index.mjs": `x`, "/o/server/chunks/a.mjs": `y` }))).toBe(false)
    expect(buildChecksSignIns(`/none`, fs({}))).toBe(false)
  })
})

describe.skipIf(!ready.ok)(`ending sign-ins`, () => {
  it(`a dry run only counts, shows ids not names, and writes the plan`, async () => {
    const { userId, browser } = await person()
    const { reports, text } = await run(`--people`, userId, `--connected-apps`, `--list`, `--plan`, `dry`)
    expect(reports).toEqual([
      { userId, signIns: 2, browsers: 1, desktops: 0, servers: 1, cloudDevices: 0, appRefreshTokens: 2, appAccessTokens: 2, appLegacyTokens: 0, installLinks: 1, deviceCodes: 0, keysInUse: 0 },
    ])
    expect(text).toContain(`Nothing was changed`)
    expect(text).toContain(`1 people on the list, 1 with something to end.`)
    expect(text).toMatch(/device \S+ server last seen \S+: check its token/)
    expect(text).not.toContain(`"box"`)
    expect(text).toContain(`a CLI or daemon signed in with one keeps running`)
    expect(text).toContain(`Suggested: --made-before `)
    expect(text).toContain(browser.id)
    expect(text).not.toContain(`tok-`)
    expect(JSON.parse(plans.get(`dry`)!).people).toMatchObject([{ userId, signInIds: expect.arrayContaining([browser.id]), appRefreshTokens: 2, installLinks: 1 }])
    expect(plans.get(`dry`)).not.toMatch(/tok-|box/)
    expect(await signInsOf(userId)).toHaveLength(2)
    expect(await openAppTokens(userId)).toBe(4)
  })

  it(`--with-names marks its output`, async () => {
    const { userId } = await person()
    const { text } = await run(`--people`, userId, `--with-names`)
    expect(text.split(`\n`)[0]).toBe(`[contains device names, not for an issue]`)
    expect(text).toContain(`server "box"`)
  })

  it(`ends a person's, leaves everyone else's, their keys and passkeys; a second run finds nothing`, async () => {
    const [a, b] = [await person(), await person()]
    const first = await planAndApply(`--people`, a.userId)
    expect(first.reports).toMatchObject([{ userId: a.userId, signIns: 2, installLinks: 1, appRefreshTokens: 0 }])
    expect(first.text).toContain(`[sign-ins-ended] `)
    expect(first.text).toContain(a.machine.id)
    expect(first.text).not.toMatch(/tok-|@end\.test|box/)
    expect(await signInsOf(a.userId)).toEqual([])
    expect(await openAppTokens(a.userId)).toBe(4)
    expect(await keptOf(a.userId)).toEqual([1, 1])
    expect(await signInsOf(b.userId)).toHaveLength(2)
    expect((await planAndApply(`--people`, a.userId)).reports).toEqual([])
  })

  it(`--apply needs a plan for the same line, younger than a day, and the server's check`, async () => {
    const { userId } = await person()
    await expect(run(`--people`, userId, `--apply`, `--plan`, `missing`)).rejects.toThrow(`No readable plan`)
    await run(`--people`, userId, `--plan`, `mine`)
    await expect(run(`--people`, userId, `--connected-apps`, `--apply`, `--plan`, `mine`)).rejects.toThrow(`another command line`)
    const old = JSON.parse(plans.get(`mine`)!)
    plans.set(`old`, JSON.stringify({ ...old, madeAt: new Date(Date.now() - 25 * HOUR).toISOString() }))
    await expect(run(`--people`, userId, `--apply`, `--plan`, `old`)).rejects.toThrow(`older than 24 hours`)
    serverChecks = false
    await expect(run(`--people`, userId, `--apply`, `--plan`, `mine`)).rejects.toThrow(`does not check each sign-in`)
    serverChecks = true
    expect(await signInsOf(userId)).toHaveLength(2)
  })

  it(`--apply stops when more matches than the dry run showed, and spares what came after it`, async () => {
    const { userId, browser } = await person()
    await run(`--people`, userId, `--plan`, `more`)
    const plan = JSON.parse(plans.get(`more`)!)
    plans.set(`more`, JSON.stringify({ ...plan, people: [{ ...plan.people[0], signInIds: [browser.id] }] }))
    await expect(run(`--people`, userId, `--apply`, `--plan`, `more`)).rejects.toThrow(`1 sign-ins match that the dry run did not show`)
    expect(await signInsOf(userId)).toHaveLength(2)

    plans.set(`links`, JSON.stringify({ ...plan, people: [{ ...plan.people[0], installLinks: 0 }] }))
    await expect(run(`--people`, userId, `--apply`, `--plan`, `links`)).rejects.toThrow(`1 installLinks match, the dry run showed 0`)
    expect(await signInsOf(userId)).toHaveLength(2)

    const later = { id: crypto.randomUUID(), token: `tok-${crypto.randomUUID()}`, userId, userAgent: null, createdAt: new Date(), updatedAt: new Date(), expiresAt: new Date(Date.now() + HOUR) }
    await db.insert(authSessions).values(later)
    plans.set(`as-made`, JSON.stringify(plan))
    const ended = await run(`--people`, userId, `--apply`, `--plan`, `as-made`)
    expect(ended.reports).toMatchObject([{ signIns: 2 }])
    expect(await signInsOf(userId)).toEqual([later.id])
  })

  it(`--apply refuses a plan that names someone outside the command line`, async () => {
    const [a, b] = [await person(), await person()]
    await run(`--people`, a.userId, `--plan`, `edited`)
    const plan = JSON.parse(plans.get(`edited`)!)
    plans.set(`edited`, JSON.stringify({ ...plan, people: [...plan.people, { ...plan.people[0], userId: b.userId, signInIds: [b.browser.id, b.machine.id] }] }))
    await expect(run(`--people`, a.userId, `--apply`, `--plan`, `edited`)).rejects.toThrow(`names people outside this command line: ${b.userId}`)
    expect(await signInsOf(a.userId)).toHaveLength(2)
    expect(await signInsOf(b.userId)).toHaveLength(2)
  })

  it(`any error during --apply says who is already done`, async () => {
    const [a, b] = [await person(), await person()]
    const both = [a.userId, b.userId].sort().join(`,`)
    await run(`--people`, both, `--plan`, `failing`)
    let calls = 0
    const failing = new Proxy(db, {
      get: (target, key, receiver) =>
        key === `transaction` ? (...args: Parameters<typeof db.transaction>) => (++calls === 2 ? Promise.reject(new Error(`connection lost`)) : target.transaction(...args)) : Reflect.get(target, key, receiver),
    })
    const [first, second] = [a.userId, b.userId].sort()
    await expect(runOn(failing, `--people`, both, `--apply`, `--plan`, `failing`)).rejects.toThrow(`Stopped before this person (the ones above are ended): person ${second}: connection lost. Make a new plan.`)
    expect(await signInsOf(first!)).toEqual([])
    expect(await signInsOf(second!)).toHaveLength(2)
  })

  it(`--connected-apps ends the apps' tokens too, also after the sign-ins are gone`, async () => {
    const { userId } = await person()
    await planAndApply(`--people`, userId)
    expect((await planAndApply(`--people`, userId, `--connected-apps`)).reports).toMatchObject([{ signIns: 0, appRefreshTokens: 2, appAccessTokens: 2 }])
    expect(await openAppTokens(userId)).toBe(0)
  })

  it(`--sign-in ends one, with the app tokens made from it, and no link`, async () => {
    const { userId, browser, machine } = await person()
    const { reports } = await planAndApply(`--sign-in`, machine.id, `--connected-apps`)
    expect(reports).toMatchObject([{ userId, signIns: 1, browsers: 0, appRefreshTokens: 1, appAccessTokens: 1, installLinks: 0 }])
    expect(await signInsOf(userId)).toEqual([browser.id])
    expect(await openAppTokens(userId)).toBe(2)
  })

  it(`--made-before spares newer sign-ins`, async () => {
    const { userId, machine } = await person()
    await planAndApply(`--people`, userId, `--made-before`, new Date(Date.now() - 24 * HOUR).toISOString())
    expect(await signInsOf(userId)).toEqual([machine.id])
  })

  it(`an unknown person or sign-in id stops the run before anything ends`, async () => {
    const { userId, machine } = await person()
    await expect(run(`--people`, `${userId},nobody`)).rejects.toThrow(`Unknown user id: nobody`)
    await expect(run(`--sign-in`, `${machine.id},nothing`)).rejects.toThrow(`Unknown sign-in id: nothing`)
    expect(await signInsOf(userId)).toHaveLength(2)
  })

  it(`--everyone needs the number of people the server has`, async () => {
    await expect(run(`--everyone`, `--expect`, `999999`)).rejects.toThrow(/^--everyone covers \d+ people, not 999999$/)
  })

  it(`lists the machines that ran CI or the Assistant before anything is applied`, async () => {
    const { userId } = await person()
    const slug = `end-${crypto.randomUUID().slice(0, 8)}`
    const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
    teamIds.push(team!.id)
    const [repo] = await db.insert(repositories).values({ teamId: team!.id, fullName: `org/${slug}` }).returning({ id: repositories.id })
    const [runner, host] = await db
      .insert(devices)
      .values([
        { id: crypto.randomUUID(), userId, deviceId: `ci-${crypto.randomUUID()}`, label: `runner`, kind: `server`, lastSeenAt: new Date() },
        { id: crypto.randomUUID(), userId, deviceId: `as-${crypto.randomUUID()}`, label: `host`, kind: `desktop`, lastSeenAt: new Date() },
      ] as never)
      .returning({ id: devices.id, deviceId: devices.deviceId })
    const [ciRun] = await db
      .insert(ciRuns)
      .values({ teamId: team!.id, repositoryId: repo!.id, number: 1, name: `ci`, sha: `a`.repeat(40), ref: `x`, trigger: `push`, state: `success` } as never)
      .returning({ id: ciRuns.id })
    await db.insert(ciJobs).values({ teamId: team!.id, runId: ciRun!.id, key: `j`, check: `j`, position: 0, spec: {} as never, runnerDeviceId: runner!.id } as never)
    const [assistant] = await db
      .insert(agents)
      .values({ teamId: team!.id, name: `Assistant`, icon: null, color: null, instructions: ``, defaults: { deviceId: host!.deviceId, cli: null, account: null, model: null }, ownerId: userId, role: `assistant` } as never)
      .returning({ id: agents.id })
    const sid = crypto.randomUUID()
    await db.insert(sessions).values({ id: sid, rootId: sid, teamId: team!.id, userId, deviceId: host!.deviceId, agentId: assistant!.id, status: `idle` } as never)
    const { text } = await run(`--people`, userId)
    expect(text).toContain(`Before you apply, check these machines`)
    expect(text).toContain(`device ${runner!.id} server person ${userId} ci`)
    expect(text).toContain(`device ${host!.id} desktop person ${userId} assistant`)
  })
})
