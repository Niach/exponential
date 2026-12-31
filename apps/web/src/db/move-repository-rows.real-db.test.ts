// @vitest-environment node
// The command that moves a team's rows from a GitHub entry to the hosted
// repository mirroring it (and back), against the REAL migrated Postgres.
import { afterAll, describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { probeRealDb, retryingConflict } from "@/test/real-db"
import { moveRepositoryRows, parseMoveOptions, type Io, type OldValues } from "./move-repository-rows"

const ready = await probeRealDb(`SELECT to_regclass('public.agent_memories') IS NOT NULL AND to_regclass('public.design_system_defaults') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[move-repository-rows.real-db] skipped: ${ready.reason}`)
const { db } = await import(`@/db/connection`)

const id8 = () => crypto.randomUUID().slice(0, 8)
let boardCount = 0
const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`))
})

const one = async (query: ReturnType<typeof sql>) => ((await db.execute(query)).rows as Array<Record<string, unknown>>)[0]!
const repoOf = async (table: string, column: string, id: string) =>
  String((await one(sql`SELECT ${sql.identifier(column)}::text AS repo FROM ${sql.identifier(table)} WHERE id = ${id}`)).repo)

async function world(opts: { mirrorOf?: (fullName: string) => string } = {}) {
  const owner = `mv-${id8()}`
  await db.execute(sql`INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at) VALUES (${owner}, 'Mover', ${`${owner}@mv.test`}, true, false, now(), now())`)
  made.users.push(owner)
  const slug = `mv-${id8()}`
  const team = String((await one(sql`INSERT INTO teams (name, slug) VALUES ('Move', ${slug}) RETURNING id::text AS id`)).id)
  made.teams.push(team)
  await db.execute(sql`INSERT INTO team_members (team_id, user_id, role) VALUES (${team}, ${owner}, 'owner')`)
  const fullName = `Acme/app-${id8()}`
  const github = String((await one(sql`INSERT INTO repositories (team_id, provider, full_name, default_branch, private) VALUES (${team}, 'github', ${fullName}, 'main', true) RETURNING id::text AS id`)).id)
  const url = opts.mirrorOf ? opts.mirrorOf(fullName) : `https://github.com/${fullName.toLowerCase()}.git`
  const hosted = String(
    (await one(sql`INSERT INTO repositories (team_id, provider, full_name, default_branch, private, sync) VALUES (${team}, 'ecode', ${`${slug}/app`}, 'main', true, ${JSON.stringify({ mode: `mirror`, url })}::jsonb) RETURNING id::text AS id`)).id
  )
  const board = async (repo: string | null) =>
    String((await one(sql`INSERT INTO boards (team_id, name, slug, prefix, repository_id) VALUES (${team}, 'B', ${`b-${id8()}`}, ${`B${++boardCount}`}, ${repo}) RETURNING id::text AS id`)).id)
  const session = async (repo: string | null, ended = false) => {
    const id = crypto.randomUUID()
    await db.execute(sql`INSERT INTO sessions (id, root_id, user_id, device_id, team_id, repository_id, ended_at) VALUES (${id}, ${id}, ${owner}, 'dev', ${team}, ${repo}, ${ended ? new Date().toISOString() : null})`)
    return id
  }
  const agent = async (repo: string | null) =>
    String((await one(sql`INSERT INTO agents (owner_id, team_id, name, defaults, repository_id) VALUES (${owner}, ${team}, ${`a-${id8()}`}, ${JSON.stringify({ deviceId: `dev` })}::jsonb, ${repo}) RETURNING id::text AS id`)).id)
  const memory = async (repo: string | null, name: string) =>
    String((await one(sql`INSERT INTO agent_memories (team_id, repository_id, name, description, type, body) VALUES (${team}, ${repo}, ${name}, 'd', 'project', 'b') RETURNING id::text AS id`)).id)
  const cloudDevice = async (repo: string) =>
    String((await one(sql`INSERT INTO cloud_devices (user_id, tier, starter_team_id, starter_repository_id) VALUES (${owner}, 'small', ${team}, ${repo}) RETURNING id::text AS id`)).id)
  const designDefault = async (repo: string) =>
    String((await one(sql`INSERT INTO design_system_defaults (team_id, repository_id, state) VALUES (${team}, ${repo}, 'none') RETURNING id::text AS id`)).id)
  return { owner, team, github, hosted, fullName, board, session, agent, memory, cloudDevice, designDefault }
}

function io() {
  const files = new Map<string, string>()
  const lines: string[] = []
  const value: Io = {
    print: (line) => lines.push(line),
    read: (path) => {
      const text = files.get(path)
      if (text === undefined) throw new Error(`no file`)
      return text
    },
    writePlan: (path, text) => void files.set(path, text),
    writeNew: (path, text) => {
      if (files.has(path)) throw new Error(`exists`)
      files.set(path, text)
    },
    exists: (path) => files.has(path),
  }
  return { io: value, files, lines }
}

const moveArgs = (w: { team: string; github: string; hosted: string }) => [`--team`, w.team, `--from`, w.github, `--to`, w.hosted, `--plan`, `plan`]
const run = (argv: string[], files: Io, now?: Date) => moveRepositoryRows(db, parseMoveOptions(argv), files, now)

describe.skipIf(!ready.ok)(`move-repository-rows`, () => {
  it(`moves the team's rows in one go, keeps the old values, and the revert puts back exactly those`, async () => {
    const w = await world()
    const other = await world()
    const ids = {
      board: await w.board(w.github),
      plainBoard: await w.board(null),
      live: await w.session(w.github),
      ended: await w.session(w.github, true),
      agent: await w.agent(w.github),
      memory: await w.memory(w.github, `moves`),
      clash: await w.memory(w.github, `taken`),
      design: await w.designDefault(w.github),
      cloud: await w.cloudDevice(w.github),
      othersSession: await other.session(other.github),
    }
    await w.memory(w.hosted, `taken`)
    const { io: files, files: store, lines } = io()

    const planned = await run(moveArgs(w), files)
    expect(planned).toMatchObject({ boards: [ids.board], agents: [ids.agent], cloud_devices: [ids.cloud], design_system_defaults: [ids.design], agent_memories: [ids.memory] })
    expect(planned.sessions!.sort()).toEqual([ids.live, ids.ended].sort())
    expect(lines.join(`\n`)).toContain(`agent_memories 1`)
    expect(lines.join(`\n`)).toContain(`that are live: 1 ${JSON.stringify([ids.live])}`)
    expect(lines.join(`\n`)).toContain(`open pull request there: 0 []`)
    expect(await repoOf(`boards`, `repository_id`, ids.board)).toBe(w.github)

    lines.length = 0
    await run([...moveArgs(w), `--apply`, `--old-values`, `old`], files)
    for (const [table, id] of [[`boards`, ids.board], [`sessions`, ids.live], [`sessions`, ids.ended], [`agents`, ids.agent], [`agent_memories`, ids.memory], [`design_system_defaults`, ids.design]] as const) {
      expect(await repoOf(table, `repository_id`, id)).toBe(w.hosted)
    }
    expect(await repoOf(`cloud_devices`, `starter_repository_id`, ids.cloud)).toBe(w.hosted)
    expect(await repoOf(`agent_memories`, `repository_id`, ids.clash)).toBe(w.github)
    expect(await repoOf(`boards`, `repository_id`, ids.plainBoard)).toBe(`null`)
    expect(await repoOf(`sessions`, `repository_id`, ids.othersSession)).toBe(other.github)
    const old = JSON.parse(store.get(`old`)!) as OldValues
    expect(old).toMatchObject({ kind: `move-repository-rows`, team: w.team, from: w.github, to: w.hosted })
    expect(old.rows.agent_memories).toEqual([ids.memory])
    expect(lines.join(`\n`)).toMatch(/After: boards 0\/1/)

    // A session started on the hosted repository after the move is not the file's: it stays.
    const newer = await w.session(w.hosted)
    await run([`--revert`, `old`, `--plan`, `rplan`], files)
    await run([`--revert`, `old`, `--plan`, `rplan`, `--apply`], files)
    for (const [table, id] of [[`boards`, ids.board], [`sessions`, ids.live], [`sessions`, ids.ended], [`agents`, ids.agent], [`agent_memories`, ids.memory], [`design_system_defaults`, ids.design]] as const) {
      expect(await repoOf(table, `repository_id`, id)).toBe(w.github)
    }
    expect(await repoOf(`cloud_devices`, `starter_repository_id`, ids.cloud)).toBe(w.github)
    expect(await repoOf(`sessions`, `repository_id`, newer)).toBe(w.hosted)
  })

  it(`the rows keep their updated_at, moved and moved back`, async () => {
    const w = await world()
    const rows = [[`boards`, await w.board(w.github)], [`sessions`, await w.session(w.github, true)], [`agents`, await w.agent(w.github)], [`agent_memories`, await w.memory(w.github, `m`)]] as const
    const stamp = async (table: string, id: string) => String((await one(sql`SELECT updated_at::text AS at FROM ${sql.identifier(table)} WHERE id = ${id}`)).at)
    const stamps = () => Promise.all(rows.map(([table, id]) => stamp(table, id)))
    const before = await stamps()
    const { io: files } = io()
    await run(moveArgs(w), files)
    await run([...moveArgs(w), `--apply`, `--old-values`, `old`], files)
    expect(await repoOf(`sessions`, `repository_id`, rows[1][1])).toBe(w.hosted)
    expect(await stamps()).toEqual(before)
    await run([`--revert`, `old`, `--plan`, `rplan`], files)
    await run([`--revert`, `old`, `--plan`, `rplan`, `--apply`], files)
    expect(await repoOf(`sessions`, `repository_id`, rows[1][1])).toBe(w.github)
    expect(await stamps()).toEqual(before)
    // Only the command's own transactions: a later edit is stamped again.
    await db.execute(sql`UPDATE boards SET name = 'Edited' WHERE id = ${rows[0][1]}`)
    expect(await stamp(`boards`, rows[0][1])).not.toBe(before[0])
  })

  it(`applies only what the dry run showed`, async () => {
    const w = await world()
    await w.board(w.github)
    const { io: files, files: store } = io()
    await run(moveArgs(w), files)
    const late = await w.session(w.github)
    await expect(run([...moveArgs(w), `--apply`, `--old-values`, `old`], files)).rejects.toThrow(/differ from the dry run/)
    expect(await repoOf(`sessions`, `repository_id`, late)).toBe(w.github)
    expect(store.has(`old`)).toBe(false)

    // A plan of another line, an old plan, an existing old-values file.
    await run(moveArgs(w), files)
    const other = await world()
    await expect(run([...moveArgs({ ...w, hosted: other.hosted }), `--apply`, `--old-values`, `old`], files)).rejects.toThrow(/another command line/)
    await expect(run([...moveArgs(w), `--apply`, `--old-values`, `old`], files, new Date(Date.now() + 25 * 60 * 60 * 1000))).rejects.toThrow(/older than 24 hours/)
    store.set(`taken`, `{}`)
    await expect(run([...moveArgs(w), `--apply`, `--old-values`, `taken`], files)).rejects.toThrow(/exists/)
    expect(await repoOf(`sessions`, `repository_id`, late)).toBe(w.github)
  })

  it(`refuses a pair that is not a team's GitHub entry and the hosted repository mirroring it`, async () => {
    const w = await world()
    const other = await world()
    const { io: files } = io()
    await expect(run(moveArgs({ ...w, github: w.hosted, hosted: w.github }), files)).rejects.toThrow(/must be a GitHub entry/)
    await expect(run(moveArgs({ ...w, github: other.github }), files)).rejects.toThrow(/is not the team's/)
    await expect(run(moveArgs({ ...w, hosted: other.hosted }), files)).rejects.toThrow(/is not the team's/)
    const elsewhere = await world({ mirrorOf: () => `https://github.com/acme/another` })
    await expect(run(moveArgs(elsewhere), files)).rejects.toThrow(/does not mirror/)
    await expect(run(moveArgs({ ...w, github: crypto.randomUUID() }), files)).rejects.toThrow(/No repository/)
  })

  it(`the dry run names sessions with an open pull request or an unmerged pushed branch on the entry`, async () => {
    const w = await world()
    const opener = await w.session(w.github, true)
    const pusher = await w.session(w.github, true)
    const landed = await w.session(w.github, true)
    await db.execute(sql`INSERT INTO pull_requests (team_id, repository_id, number, url, title, head, base, state, session_id, root_session_id) VALUES (${w.team}, ${w.github}, 1, 'https://github.com/x/1', 't', 'exp/open', 'main', 'open', ${opener}, ${opener})`)
    await db.execute(sql`INSERT INTO pull_requests (team_id, repository_id, number, url, title, head, base, state, session_id, root_session_id) VALUES (${w.team}, ${w.github}, 2, 'https://github.com/x/2', 't', 'exp/landed', 'main', 'merged', ${landed}, ${landed})`)
    await db.execute(sql`INSERT INTO branch_pushes (repository_id, branch, pushed_at, session_id) VALUES (${w.github}, 'exp/pushed', now(), ${pusher}), (${w.github}, 'exp/landed', now(), ${landed})`)
    const { io: files, lines } = io()
    await run(moveArgs(w), files)
    const text = lines.join(`\n`)
    expect(text).toContain(`open pull request there: 1 ${JSON.stringify([opener])}`)
    expect(text).toContain(`pushed branch not merged there: 1 ${JSON.stringify([pusher])}`)
  })

  it(`the revert re-checks the pair the file names`, async () => {
    const w = await world()
    await w.board(w.github)
    const { io: files } = io()
    await run(moveArgs(w), files)
    await run([...moveArgs(w), `--apply`, `--old-values`, `old`], files)
    await db.execute(sql`UPDATE repositories SET sync = '{"mode":"none"}'::jsonb WHERE id = ${w.hosted}`)
    await expect(run([`--revert`, `old`, `--plan`, `rplan`], files)).rejects.toThrow(/does not mirror/)
  })

  it(`the revert moves nothing when a row of the file is on another repository now`, async () => {
    const w = await world()
    const board = await w.board(w.github)
    const { io: files, files: store } = io()
    await run(moveArgs(w), files)
    await run([...moveArgs(w), `--apply`, `--old-values`, `old`], files)
    const third = String((await one(sql`INSERT INTO repositories (team_id, provider, full_name, default_branch, private) VALUES (${w.team}, 'github', ${`acme/third-${id8()}`}, 'main', true) RETURNING id::text AS id`)).id)
    await db.execute(sql`UPDATE boards SET repository_id = ${third} WHERE id = ${board}`)
    await expect(run([`--revert`, `old`, `--plan`, `rplan`], files)).rejects.toThrow(/on another repository now/)
    expect(await repoOf(`boards`, `repository_id`, board)).toBe(third)
    // A file naming rows that are not ids is refused before anything runs.
    store.set(`bad`, JSON.stringify({ ...JSON.parse(store.get(`old`)!), rows: { boards: [`not-an-id`] } }))
    await expect(run([`--revert`, `bad`, `--plan`, `bplan`], files)).rejects.toThrow(/other than row ids/)
    store.set(`bad2`, JSON.stringify({ ...JSON.parse(store.get(`old`)!), rows: { pull_requests: [crypto.randomUUID()] } }))
    await expect(run([`--revert`, `bad2`, `--plan`, `bplan`], files)).rejects.toThrow(/unknown kind/)
  })
})

describe(`move-repository-rows: the command line`, () => {
  const a = `11111111-1111-4111-8111-111111111111`
  const b = `22222222-2222-4222-8222-222222222222`
  const c = `33333333-3333-4333-8333-333333333333`
  it(`refuses what it cannot run`, () => {
    expect(() => parseMoveOptions([`--team`, a, `--from`, b, `--to`, c])).toThrow(/--plan/)
    expect(() => parseMoveOptions([`--team`, a, `--from`, b, `--to`, b, `--plan`, `p`])).toThrow(/same repository/)
    expect(() => parseMoveOptions([`--team`, a, `--from`, `acme/app`, `--to`, c, `--plan`, `p`])).toThrow(/needs an id/)
    expect(() => parseMoveOptions([`--team`, a, `--from`, b, `--to`, c, `--plan`, `p`, `--apply`])).toThrow(/--old-values/)
    expect(() => parseMoveOptions([`--team`, a, `--from`, b, `--to`, c, `--plan`, `p`, `--old-values`, `o`])).toThrow(/goes with --apply/)
    expect(() => parseMoveOptions([`--revert`, `o`, `--team`, a, `--plan`, `p`])).toThrow(/does not go with --revert/)
    expect(() => parseMoveOptions([`--team`, a, `--team`, a])).toThrow(/twice/)
    expect(() => parseMoveOptions([`--force`])).toThrow(/Unknown argument/)
    expect(parseMoveOptions([`--team`, a, `--from`, b, `--to`, c, `--plan`, `p`])).toEqual({ mode: `move`, team: a, from: b, to: c, plan: `p`, oldValues: null, apply: false })
  })
})
