// @vitest-environment node
// #EXP-2863: the command that stores GitHub's repository id on GitHub
// entries from their installation's listing, against the REAL Postgres.
import { afterAll, describe, expect, it } from "vitest"
import { sql } from "drizzle-orm"
import { probeRealDb, retryingConflict } from "@/test/real-db"
import { backfillGithubIds, parseBackfillOptions, type BackfillIo } from "./backfill-github-ids"

const ready = await probeRealDb(`SELECT to_regclass('public.repositories') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[backfill-github-ids.real-db] skipped: ${ready.reason}`)
const { db } = await import(`@/db/connection`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`))
})

const one = async (query: ReturnType<typeof sql>) => ((await db.execute(query)).rows as Array<Record<string, unknown>>)[0]!
const githubIdOf = async (id: string) => {
  const value = (await one(sql`SELECT provider_config->>'githubId' AS g FROM repositories WHERE id = ${id}`)).g
  return value == null ? null : Number(value)
}

async function world() {
  const team = String((await one(sql`INSERT INTO teams (name, slug) VALUES ('Backfill', ${`bf-${id8()}`}) RETURNING id::text AS id`)).id)
  made.teams.push(team)
  const installation = 900_000_000 + Math.floor(Math.random() * 99_000_000)
  const entry = async (fullName: string, config: Record<string, unknown>, archived = false) =>
    String(
      (await one(sql`INSERT INTO repositories (team_id, provider, full_name, default_branch, private, provider_config, archived_at)
        VALUES (${team}, 'github', ${fullName}, 'main', true, ${JSON.stringify(config)}::jsonb, ${archived ? new Date().toISOString() : null}) RETURNING id::text AS id`)).id
    )
  const tag = id8()
  const listed = await entry(`Acme/listed-${tag}`, { installationId: installation })
  const renamed = await entry(`Acme/old-${tag}`, { installationId: installation })
  const bound = await entry(`Acme/bound-${tag}`, { installationId: installation, githubId: 5 })
  const archived = await entry(`Acme/archived-${tag}`, { installationId: installation }, true)
  const elsewhere = await entry(`Acme/elsewhere-${tag}`, { installationId: installation + 1 })
  const listing: Record<number, Array<{ fullName: string; githubId?: number }>> = {
    [installation]: [
      { fullName: `acme/listed-${tag}`, githubId: 101 },
      { fullName: `Acme/new-${tag}`, githubId: 102 },
      { fullName: `Acme/bound-${tag}`, githubId: 103 },
      { fullName: `Acme/archived-${tag}`, githubId: 104 },
      // Another installation's repository under the name of `elsewhere`.
    ],
    [installation + 1]: [],
  }
  return { listed, renamed, bound, archived, elsewhere, listing }
}

function io(listing: Record<number, Array<{ fullName: string; githubId?: number }>>) {
  const files = new Map<string, string>()
  const lines: string[] = []
  const value: BackfillIo = {
    print: (line) => lines.push(line),
    read: (path) => {
      const text = files.get(path)
      if (text === undefined) throw new Error(`no file`)
      return text
    },
    writeNew: (path, text) => {
      if (files.has(path)) throw new Error(`exists`)
      files.set(path, text)
    },
    exists: (path) => files.has(path),
    list: async (installationId) => listing[installationId] ?? [],
  }
  return { io: value, files, lines }
}

describe.skipIf(!ready.ok)(`#EXP-2863: backfill-github-ids`, () => {
  it(`refuses what it cannot do`, () => {
    expect(() => parseBackfillOptions([`--apply`])).toThrow(`--old-values`)
    expect(() => parseBackfillOptions([`--revert`, `f`, `--old-values`, `g`])).toThrow()
    expect(() => parseBackfillOptions([`--nope`])).toThrow(`Unknown`)
    expect(parseBackfillOptions([])).toEqual({ mode: `backfill`, apply: false, oldValues: null })
  })

  it(`a dry run changes nothing; --apply binds only an entry its installation lists under its name; --revert takes it back`, async () => {
    const w = await world()
    const t = io(w.listing)
    const dry = await backfillGithubIds(db, parseBackfillOptions([]), t.io)
    expect(dry[w.listed]).toBe(101)
    expect(dry[w.renamed]).toBeUndefined()
    expect(await githubIdOf(w.listed)).toBeNull()

    const set = await backfillGithubIds(db, parseBackfillOptions([`--apply`, `--old-values`, `old`]), t.io)
    expect(set[w.listed]).toBe(101)
    expect(await githubIdOf(w.listed)).toBe(101)
    // A renamed entry, an entry of another installation, an archived one and
    // one already bound stay as they are.
    expect(await githubIdOf(w.renamed)).toBeNull()
    expect(await githubIdOf(w.elsewhere)).toBeNull()
    expect(await githubIdOf(w.archived)).toBeNull()
    expect(await githubIdOf(w.bound)).toBe(5)
    expect(t.lines.some((line) => line.includes(w.renamed))).toBe(true)
    const record = JSON.parse(t.files.get(`old`)!) as { set: Record<string, number> }
    expect(record.set[w.listed]).toBe(101)
    // Never over an existing file.
    await expect(backfillGithubIds(db, parseBackfillOptions([`--apply`, `--old-values`, `old`]), t.io)).rejects.toThrow(`exists`)

    await backfillGithubIds(db, parseBackfillOptions([`--revert`, `old`]), t.io)
    expect(await githubIdOf(w.listed)).toBe(101)
    await backfillGithubIds(db, parseBackfillOptions([`--revert`, `old`, `--apply`]), t.io)
    expect(await githubIdOf(w.listed)).toBeNull()
  })

  it(`--revert leaves an id that changed since`, async () => {
    const w = await world()
    const t = io(w.listing)
    await backfillGithubIds(db, parseBackfillOptions([`--apply`, `--old-values`, `old`]), t.io)
    await db.execute(sql`UPDATE repositories SET provider_config = provider_config || '{"githubId": 999}'::jsonb WHERE id = ${w.listed}`)
    await backfillGithubIds(db, parseBackfillOptions([`--revert`, `old`, `--apply`]), t.io)
    expect(await githubIdOf(w.listed)).toBe(999)
  })

  it(`a failed listing leaves its entries`, async () => {
    const w = await world()
    const t = io(w.listing)
    t.io.list = async () => {
      throw new Error(`GitHub down`)
    }
    const set = await backfillGithubIds(db, parseBackfillOptions([`--apply`, `--old-values`, `old`]), t.io)
    expect(set[w.listed]).toBeUndefined()
    expect(await githubIdOf(w.listed)).toBeNull()
  })
})
