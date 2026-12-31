// @vitest-environment node
// #EXP-1989 (agent-settings.json `assistant.move`, #EXP-1984 phase 5): THE
// TRAP. An install that never set the old `ASSISTANT_MOVE` switch still
// holds one Assistant per (team, member) when it updates, and drizzle runs
// the migrations before anything of the server boots: the migration `exp1989_one_assistant_per_owner` must
// move them itself before it builds the index on owner. So this suite runs
// the journal THE WAY AN INSTALL DOES, through drizzle's migrator, on
// databases of its own (created beside DATABASE_URL's, dropped after):
//   * a database at 0292 with its custom triggers, holding a member with
//     per-team Assistants in two teams (different picks, a keyed shared
//     conversation), a member who already moved and one without an Assistant:
//     the update moves the first, leaves the others, swaps the index;
//   * the migrator again: nothing pending, nothing changes;
//   * an empty database at 0292: only the index changes;
//   * the index refuses a second Assistant row for one owner.
// The move's own cases (`keepCases`, the references, the launch picks):
// assistant-move.real-db.test.ts, on the same file.
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"
import { afterAll, describe, expect, it } from "vitest"
import { Pool } from "pg"
import { and, eq, getTableColumns, sql } from "drizzle-orm"
import { drizzle } from "drizzle-orm/node-postgres"
import { migrate } from "drizzle-orm/node-postgres/migrator"
import {
  b64urlEncode,
  generateTreeKey,
  openBody,
  pushPublicKey,
  sealBody,
  unwrapTreeKey,
  wrapTreeKey,
} from "@exp/domain-contract/sealed-content"
import {
  agents,
  mcpServers,
  messages,
  sessionKeys,
  sessions,
  skills,
  teamMembers,
  teams,
} from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { agentRunner } from "@/lib/agents/runner"

const OUT = join(dirname(fileURLToPath(import.meta.url)), `../../db/out`)
// Found by name: its number moves when another migration lands first.
const TAG = (JSON.parse(readFileSync(join(OUT, `meta`, `_journal.json`), `utf8`)) as { entries: Array<{ tag: string }> }).entries
  .map((entry) => entry.tag)
  .find((tag) => tag.endsWith(`_exp1989_one_assistant_per_owner`))!

// Its own databases: the role must be allowed to create them.
const ready = await probeRealDb(`
  SELECT (rolcreatedb OR rolsuper) AS ok FROM pg_roles WHERE rolname = current_user
`)
if (!ready.ok) console.info(`[assistant-move-migration.real-db] skipped: ${ready.reason}`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const run = id8()
const names = { moved: `exp1989_${run}_moved`, empty: `exp1989_${run}_empty` }
const urlOf = (database: string) => {
  const url = new URL(process.env.DATABASE_URL!)
  url.pathname = `/${database}`
  return url.toString()
}
const admin = async (statement: string) => {
  const pool = new Pool({ connectionString: process.env.DATABASE_URL, max: 1 })
  try {
    await pool.query(statement)
  } finally {
    await pool.end()
  }
}
const scratch: string[] = []

/** `fn` on a connection of its own to `database`, closed after (a template
 *  database must have no session left). */
async function on<T>(database: string, fn: (db: ReturnType<typeof drizzle>, pool: Pool) => Promise<T>): Promise<T> {
  const pool = new Pool({ connectionString: urlOf(database), max: 2 })
  try {
    return await fn(drizzle({ client: pool, casing: `snake_case` }), pool)
  } finally {
    await pool.end()
  }
}

/** The journal up to (not including) 0293: the release before this one. */
function folderBefore(): string {
  const folder = mkdtempSync(join(tmpdir(), `exp1989-`))
  scratch.push(folder)
  cpSync(OUT, folder, { recursive: true })
  const journalPath = join(folder, `meta`, `_journal.json`)
  const journal = JSON.parse(readFileSync(journalPath, `utf8`)) as { entries: Array<{ tag: string }> }
  const at = journal.entries.findIndex((entry) => entry.tag === TAG)
  expect(at).toBeGreaterThan(0)
  journal.entries = journal.entries.slice(0, at)
  writeFileSync(journalPath, JSON.stringify(journal))
  return folder
}

/** Today's triggers as that schema can take them: without #EXP-2161's, on
 *  columns a later migration adds, `clear_issue_brief`, on another one's,
 *  and #EXP-2967's, on its table. */
function triggersBefore(): string {
  const without = (text: string, start: string, end: string) => {
    const from = text.indexOf(start)
    const to = text.indexOf(end)
    expect(from).toBeGreaterThan(0)
    expect(to).toBeGreaterThan(from)
    return text.slice(0, from) + text.slice(to)
  }
  const text = readFileSync(join(OUT, `custom`, `0001_triggers.sql`), `utf8`).replace(/^.* ON mcp_sign_ins .*\n/m, ``)
  return without(
    without(text, `-- 16b. (#EXP-2161)`, `-- Heal pass (idempotent, every boot): shares left`),
    `-- session-brief.json FORWARDED ISSUES:`,
    `-- NEW-3: every session owns ONE conversation of kind`
  )
}

const indexDef = async (pool: Pool) =>
  (await pool.query<{ indexdef: string }>(`SELECT indexdef FROM pg_indexes WHERE indexname = 'uniq_agents_assistant'`)).rows[0]
    ?.indexdef ?? ``
const TEAM_OWNER_INDEX = /USING btree \(team_id, owner_id\) WHERE \(role = 'assistant'/
const OWNER_INDEX = /USING btree \(owner_id\) WHERE \(role = 'assistant'/
const leftovers = async (pool: Pool) =>
  (
    await pool.query<{ n: number }>(
      `SELECT count(*)::int AS n FROM pg_tables WHERE tablename LIKE 'exp1986_%' OR tablename LIKE 'exp1988_%'`
    )
  ).rows[0]!.n
const applied = async (pool: Pool) =>
  (await pool.query<{ n: number }>(`SELECT count(*)::int AS n FROM drizzle.__drizzle_migrations`)).rows[0]!.n

afterAll(async () => {
  for (const folder of scratch) rmSync(folder, { recursive: true, force: true })
  if (!ready.ok) return
  for (const database of Object.values(names)) await admin(`DROP DATABASE IF EXISTS "${database}" WITH (FORCE)`)
  // Dropping two whole databases outlasts the default 10 s hook on a busy host.
}, 120_000)

// Named: a later migration's teams columns are not there before it.
const TEAM_COLUMNS = { id: teams.id, name: teams.name, slug: teams.slug, kind: teams.kind, ownerId: teams.ownerId }
// #EXP-2583: nor its agents run counters.
// #FEED-365: `repository_id` (0339) came after this migration too.
const { lastRunAt: _lastRunAt, runCount: _runCount, repositoryId: _repositoryId, ...AGENT_COLUMNS } = getTableColumns(agents)

describe.skipIf(!ready.ok)(`the one-Assistant-per-owner migration through drizzle's migrator (#EXP-1989)`, () => {
  it(`moves an install that never set the switch, leaves who already moved, then holds one Assistant per owner`, async () => {
    const journal = (JSON.parse(readFileSync(join(OUT, `meta`, `_journal.json`), `utf8`)) as { entries: Array<{ tag: string }> }).entries
    const total = journal.length
    // The release before holds every migration ahead of this one (later ones may follow it).
    const before = journal.findIndex((entry) => entry.tag === TAG)
    await admin(`CREATE DATABASE "${names.moved}"`)
    // The release before: every migration up to 0292, then its boot's triggers.
    await on(names.moved, async (db, pool) => {
      await migrate(db, { migrationsFolder: folderBefore() })
      await pool.query(triggersBefore())
      expect(await applied(pool)).toBe(before)
      expect(await indexDef(pool)).toMatch(TEAM_OWNER_INDEX)
    })
    // An empty install of that release, for the second case.
    await admin(`CREATE DATABASE "${names.empty}" TEMPLATE "${names.moved}"`)

    await on(names.moved, async (db, pool) => {
      const user = async (name: string) => {
        const id = `mig-${name}-${id8()}`
        await pool.query(
          `INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at) VALUES ($1, 'Tester', $2, true, false, now(), now())`,
          [id, `${id}@move.test`]
        )
        return id
      }
      const team = async (members: string[]) => {
        // Raw SQL: the release before has none of the teams columns added
        // since (a drizzle insert names every column of today's schema).
        const { rows: [row] } = await pool.query<{ id: string }>(
          `INSERT INTO teams (id, name, slug, created_at, updated_at) VALUES (gen_random_uuid(), 'Move', $1, now(), now()) RETURNING id`,
          [`move-${id8()}`]
        )
        await db.insert(teamMembers).values(members.map((userId, i) => ({ teamId: row!.id, userId, role: i ? `member` : `owner` })) as never)
        return row!.id
      }
      const install = async (userId: string) => {
        const secret = crypto.getRandomValues(new Uint8Array(32))
        const x25519Public = b64urlEncode(pushPublicKey(secret))
        // Raw: that schema has no installs column a later migration adds (#EXP-2934).
        const { rows: [row] } = await pool.query<{ id: string }>(
          `INSERT INTO installs (user_id, kind, endpoint_id, x25519_public) VALUES ($1, 'phone', $2, $3) RETURNING id`,
          [userId, `ep-${id8()}${id8()}`, x25519Public]
        )
        return { id: row!.id, secret, x25519Public }
      }
      // Raw, like the teams row: that schema has no agents column a later one adds.
      const agentRow = async (values: { teamId: string; ownerId: string; deviceId: string; name: string; role: string; createdAt?: string; skillIds?: string[]; mcpServerIds?: string[] }) => {
        const { rows: [row] } = await pool.query<{ id: string }>(
          `INSERT INTO agents (team_id, owner_id, device_id, name, role, created_at, updated_at, instructions_updated_at, skill_ids, mcp_server_ids)
           VALUES ($1, $2, $3, $4, $5, coalesce($6::timestamptz, now()), now(), coalesce($6::timestamptz, now()), $7::jsonb, $8::jsonb) RETURNING id`,
          [values.teamId, values.ownerId, values.deviceId, values.name, values.role, values.createdAt ?? null, JSON.stringify(values.skillIds ?? []), JSON.stringify(values.mcpServerIds ?? [])]
        )
        return (await db.select(AGENT_COLUMNS).from(agents).where(eq(agents.id, row!.id)))[0]!
      }
      const assistant = (teamId: string, ownerId: string, deviceId: string, createdAt: string, picks: { skillIds: string[]; mcpServerIds: string[] }) =>
        agentRow({ teamId, ownerId, deviceId, name: `Assistant`, role: `assistant`, createdAt, ...picks })
      const root = async (input: { teamId: string; agentId: string; userId: string; deviceId: string; shared?: boolean; lastActivityAt: string; publicKey?: string; skillIds?: string[]; mcpServerIds?: string[] }) => {
        const id = crypto.randomUUID()
        // Raw, like the devices row: that schema has no column a later one adds.
        await db.execute(sql`
          INSERT INTO sessions (id, root_id, team_id, agent_id, user_id, device_id, shared, status, last_activity_at, created_at, skill_ids, mcp_server_ids, seal_public_key, seal_epoch)
          VALUES (${id}, ${id}, ${input.teamId}, ${input.agentId}, ${input.userId}, ${input.deviceId}, ${input.shared ?? false}, 'running', ${input.lastActivityAt}::timestamptz, '2026-11-01T09:00:00Z',
            ${JSON.stringify(input.skillIds ?? [])}::jsonb, ${JSON.stringify(input.mcpServerIds ?? [])}::jsonb, ${input.publicKey ?? null}, ${input.publicKey ? 1 : null})`)
        return id
      }
      // Raw: that schema has no messages column a later migration adds (#ARC-66 `via`).
      const say = (sessionId: string, teamId: string, authorId: string, body: string, shared: boolean) =>
        db.execute(sql`
          INSERT INTO messages (conversation_id, session_id, root_id, team_id, author_kind, author_id, body, shared)
          VALUES ((SELECT id FROM conversations WHERE session_id = ${sessionId}), ${sessionId}, ${sessionId}, ${teamId}, 'user', ${authorId}, ${body}, ${shared})`)
      const skill = async (teamId: string, name: string) =>
        (await db.insert(skills).values({ teamId, name, description: name, body: `# ${name}` }).returning({ id: skills.id }))[0]!.id
      const server = async (teamId: string, name: string) =>
        (await db.insert(mcpServers).values({ teamId, name, url: `https://${name.toLowerCase()}.example/mcp` }).returning({ id: mcpServers.id }))[0]!.id

      // (1) Never switched on: one Assistant per team, different picks, the
      // more recent conversation keyed and shared with team A (its device is).
      const me = await user(`me`)
      const mate = await user(`mate`)
      const teamA = await team([me, mate])
      const teamB = await team([me])
      const deviceId = `dev-${id8()}`
      // Raw: that schema has no columns a later migration adds (#EXP-2161).
      await db.execute(sql`INSERT INTO devices (user_id, device_id, label, kind, shared_team_ids) VALUES (${me}, ${deviceId}, 'desk', 'desktop', ARRAY[${teamA}]::uuid[])`)
      const myPhone = await install(me)
      const matePhone = await install(mate)
      const [skA, skB, skB2] = [await skill(teamA, `alpha`), await skill(teamB, `beta`), await skill(teamB, `gamma`)]
      const [mcpA, mcpB] = [await server(teamA, `Linear`), await server(teamB, `Linear`)]
      const asA = await assistant(teamA, me, deviceId, `2026-10-01T09:00:00Z`, { skillIds: [skA], mcpServerIds: [mcpA] })
      const asB = await assistant(teamB, me, deviceId, `2026-10-02T09:00:00Z`, { skillIds: [skB, skB2], mcpServerIds: [mcpB] })
      const tree = generateTreeKey()
      const rA = await root({ teamId: teamA, agentId: asA.id, userId: me, deviceId, shared: true, lastActivityAt: `2026-11-18T09:00:00Z`, publicKey: tree.publicKey, skillIds: [skA], mcpServerIds: [mcpA] })
      const rB = await root({ teamId: teamB, agentId: asB.id, userId: me, deviceId, lastActivityAt: `2026-11-10T09:00:00Z`, skillIds: [skB, skB2], mcpServerIds: [mcpB] })
      for (const reader of [myPhone, matePhone]) {
        // Raw: the schema has a column this release did not (0299).
        await pool.query(`INSERT INTO session_keys (root_id, epoch, install_id, wrapped) VALUES ($1, 1, $2, $3)`, [
          rA,
          reader.id,
          wrapTreeKey(reader.x25519Public, tree.secret),
        ])
      }
      const sealed = sealBody(tree.publicKey, 1, `the plan for Friday`)
      await say(rA, teamA, me, sealed, true)
      await say(rB, teamB, me, `the other team's chat`, false)

      // (2) Already moved (the switch was on): the ONE, in their personal team.
      const solo = await user(`solo`)
      const soloTeam = await team([solo])
      const { rows: [soloHome] } = await pool.query<{ id: string }>(
        `INSERT INTO teams (id, name, slug, kind, owner_id, created_at, updated_at) VALUES (gen_random_uuid(), 'Personal', $1, 'personal', $2, now(), now()) RETURNING id`,
        [`personal-${id8()}${id8()}`, solo]
      )
      const soloSkill = await skill(soloTeam, `delta`)
      const asSolo = await assistant(soloHome!.id, solo, `dev-${id8()}`, `2026-10-03T09:00:00Z`, { skillIds: [soloSkill], mcpServerIds: [] })
      const rSolo = await root({ teamId: soloHome!.id, agentId: asSolo.id, userId: solo, deviceId: agentRunner(asSolo).deviceId, lastActivityAt: `2026-11-19T09:00:00Z`, skillIds: [soloSkill] })
      await say(rSolo, soloHome!.id, solo, `mine alone`, false)
      // (3) A member without an Assistant, and a team agent of theirs.
      const plain = await user(`plain`)
      const plainTeam = await team([plain])
      await agentRow({ teamId: plainTeam, ownerId: plain, deviceId: `dev-${id8()}`, name: `Triage`, role: `agent` })

      const untouched = async () => ({
        agents: await db.select(AGENT_COLUMNS).from(agents).where(eq(agents.ownerId, solo)),
        teams: await db.select(TEAM_COLUMNS).from(teams).where(eq(teams.ownerId, solo)),
        // Named: a later migration's columns are not there before it.
        sessions: await db
          .select({ id: sessions.id, rootId: sessions.rootId, teamId: sessions.teamId, agentId: sessions.agentId, deviceId: sessions.deviceId, shared: sessions.shared, status: sessions.status, skillIds: sessions.skillIds, mcpServerIds: sessions.mcpServerIds, updatedAt: sessions.updatedAt })
          .from(sessions)
          .where(eq(sessions.userId, solo)),
        messages: await db
          .select({ id: messages.id, sessionId: messages.sessionId, rootId: messages.rootId, teamId: messages.teamId, authorId: messages.authorId, body: messages.body, shared: messages.shared, updatedAt: messages.updatedAt })
          .from(messages)
          .where(eq(messages.sessionId, rSolo)),
        plain: await db.select(AGENT_COLUMNS).from(agents).where(eq(agents.ownerId, plain)),
        plainHome: await db.select(TEAM_COLUMNS).from(teams).where(and(eq(teams.ownerId, plain), eq(teams.kind, `personal`))),
      })
      const before = await untouched()
      expect(before.plainHome).toEqual([])

      // THE UPDATE: drizzle applies 0293 (the move, then the index).
      await migrate(db, { migrationsFolder: OUT })
      expect(await applied(pool)).toBe(total)
      expect(await indexDef(pool)).toMatch(OWNER_INDEX)
      expect(await leftovers(pool)).toBe(0)

      // (1) One Assistant, in the personal team, with both teams' picks.
      const [home] = await db.select(TEAM_COLUMNS).from(teams).where(and(eq(teams.ownerId, me), eq(teams.kind, `personal`)))
      expect(home).toBeDefined()
      const mine = await db.select().from(agents).where(and(eq(agents.ownerId, me), eq(agents.role, `assistant`)))
      expect(mine).toHaveLength(1)
      expect(mine[0]).toMatchObject({ id: asA.id, teamId: home!.id, skillIds: [skA, skB, skB2], mcpServerIds: [mcpA, mcpB] })
      // The prompt stamp stays: the move puts no Instructions changed card on the moved chat.
      expect(mine[0]!.instructionsUpdatedAt).toEqual(asA.instructionsUpdatedAt)
      // The keyed conversation moved with its ids, private, still readable by
      // its member's own wrap; the teammate's wrap is gone.
      const [kept] = await db.select().from(sessions).where(eq(sessions.id, rA))
      expect(kept).toMatchObject({ teamId: home!.id, shared: false, agentId: asA.id, status: `running`, sealPublicKey: tree.publicKey, sealEpoch: 1, sealRotateEpoch: 1, skillIds: [skA, skB, skB2], mcpServerIds: [mcpA, mcpB] })
      const wraps = await db.select().from(sessionKeys).where(eq(sessionKeys.rootId, rA))
      expect(wraps.map((w) => w.installId)).toEqual([myPhone.id])
      const [line] = await db.select().from(messages).where(eq(messages.sessionId, rA))
      expect(line).toMatchObject({ teamId: home!.id, shared: false, body: sealed })
      expect(openBody(line!.body, new Map([[1, unwrapTreeKey(myPhone.secret, wraps[0]!.wrapped)]]))).toMatchObject({ status: `opened`, text: `the plan for Friday` })
      // The other conversation ended, detached, readable in its team.
      const [other] = await db.select().from(sessions).where(eq(sessions.id, rB))
      expect(other).toMatchObject({ teamId: teamB, status: `ended`, agentId: null })
      expect((await db.select().from(messages).where(eq(messages.sessionId, rB))).map((m) => [m.body, m.teamId])).toEqual([[`the other team's chat`, teamB]])
      // (2) + (3): nothing of theirs changed.
      expect(await untouched()).toEqual(before)

      // The index: no second Assistant for one owner, in any team (today's
      // schema now: drizzle writes it).
      const current = async (teamId: string, ownerId: string, deviceId: string) =>
        (await db.insert(agents).values({ teamId, ownerId, defaults: { deviceId: deviceId, cli: null, account: null, model: null }, name: `Assistant`, role: `assistant` } as never).returning())[0]!
      for (const teamId of [teamA, home!.id, soloTeam]) {
        const owner = teamId === soloTeam ? solo : me
        await expect(current(teamId, owner, deviceId)).rejects.toMatchObject({
          cause: { code: `23505`, constraint: `uniq_agents_assistant` },
        })
      }
      // Someone's first Assistant still fits.
      const first = await current(plainTeam, plain, `dev-${id8()}`)
      expect(first.role).toBe(`assistant`)

      // The migrator again (the next boot): nothing pending, nothing changes.
      const after = { mine: await db.select().from(agents).where(eq(agents.ownerId, me)), kept: await db.select().from(sessions).where(eq(sessions.userId, me)) }
      await migrate(db, { migrationsFolder: OUT })
      expect(await applied(pool)).toBe(total)
      expect({ mine: await db.select().from(agents).where(eq(agents.ownerId, me)), kept: await db.select().from(sessions).where(eq(sessions.userId, me)) }).toEqual(after)
    })
  }, 300_000)

  it(`an empty install at 0292: only the index changes`, async () => {
    await on(names.empty, async (db, pool) => {
      expect(await indexDef(pool)).toMatch(TEAM_OWNER_INDEX)
      await migrate(db, { migrationsFolder: OUT })
      expect(await indexDef(pool)).toMatch(OWNER_INDEX)
      expect(await leftovers(pool)).toBe(0)
      const counts = await pool.query<{ agents: number; teams: number }>(
        `SELECT (SELECT count(*)::int FROM agents) AS agents, (SELECT count(*)::int FROM teams) AS teams`
      )
      expect(counts.rows[0]).toEqual({ agents: 0, teams: 0 })
    })
  }, 120_000)
})
