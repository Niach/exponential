// @vitest-environment node
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2516 against the REAL migrated Postgres: a rename keeps the old slug
// (the `teams_previous_slugs` trigger), `/t/<previous>/…` finds the current
// slug, `uniqueSlug` never hands a previous slug out, and 0332's backfill
// gives prod's renamed team back `feedback`.

const ready = await probeRealDb(`
  SELECT EXISTS (
    SELECT 1 FROM information_schema.columns WHERE table_name = 'teams' AND column_name = 'previous_slugs'
  ) AND EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'teams_previous_slugs') AS ok
`)
if (!ready.ok) console.info(`[team-slug-redirect.real-db] skipped: ${ready.reason}`)

const { currentSlugFor, forgetSlugMisses, teamSlugRedirect } = await import(`@/lib/team-slug-redirect`)
const { uniqueSlug } = await import(`@/lib/trpc/teams`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made: string[] = []

async function team(slug: string, id?: string): Promise<string> {
  const [row] = await db
    .insert(teams)
    .values({ ...(id ? { id } : {}), name: `Slugs`, slug })
    .returning({ id: teams.id })
  made.push(row!.id)
  return row!.id
}

async function rename(id: string, slug: string) {
  await db.update(teams).set({ slug }).where(eq(teams.id, id))
}

async function previous(id: string): Promise<string[]> {
  const [row] = await db.select({ previousSlugs: teams.previousSlugs }).from(teams).where(eq(teams.id, id))
  return row!.previousSlugs
}

afterAll(async () => {
  if (!ready.ok || made.length === 0) return
  await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`team previous slugs (real db, #EXP-2516)`, () => {
  it(`a rename appends the old slug; renaming back drops it again`, async () => {
    const tag = id8()
    const id = await team(`old-${tag}`)
    expect(await previous(id)).toEqual([])
    await rename(id, `mid-${tag}`)
    await rename(id, `new-${tag}`)
    expect(await previous(id)).toEqual([`old-${tag}`, `mid-${tag}`])
    await db.update(teams).set({ name: `Renamed name only` }).where(eq(teams.id, id))
    expect(await previous(id)).toEqual([`old-${tag}`, `mid-${tag}`])
    await rename(id, `old-${tag}`)
    expect(await previous(id)).toEqual([`mid-${tag}`, `new-${tag}`])
  })

  it(`a previous slug finds the current one; a current or unknown slug finds none`, async () => {
    const tag = id8()
    const id = await team(`was-${tag}`)
    await rename(id, `is-${tag}`)
    expect(await currentSlugFor(db, `was-${tag}`)).toBe(`is-${tag}`)
    expect(await currentSlugFor(db, `is-${tag}`)).toBeNull()
    expect(await currentSlugFor(db, `never-${tag}`)).toBeNull()
  })

  it(`a slug another team holds NOW never redirects`, async () => {
    const tag = id8()
    const first = await team(`taken-${tag}`)
    await rename(first, `moved-${tag}`)
    // Written by hand (uniqueSlug refuses it): the current holder wins.
    await team(`taken-${tag}`)
    expect(await currentSlugFor(db, `taken-${tag}`)).toBeNull()
  })

  it(`/t/<previous>/<rest>?q answers 301 to the current slug with the same rest and query`, async () => {
    forgetSlugMisses()
    const tag = id8()
    const id = await team(`from-${tag}`)
    await rename(id, `to-${tag}`)
    const response = await teamSlugRedirect(
      new Request(`https://app.test/t/from-${tag}/boards/core/issues/EXP-1?tab=activity&x=1`),
      db
    )
    expect(response?.status).toBe(301)
    expect(response?.headers.get(`location`)).toBe(`/t/to-${tag}/boards/core/issues/EXP-1?tab=activity&x=1`)
    const bare = await teamSlugRedirect(new Request(`https://app.test/t/from-${tag}`), db)
    expect(bare?.headers.get(`location`)).toBe(`/t/to-${tag}`)
    expect(await teamSlugRedirect(new Request(`https://app.test/t/to-${tag}/inbox`), db)).toBeNull()
    expect(
      await teamSlugRedirect(new Request(`https://app.test/t/from-${tag}/inbox`, { method: `POST` }), db)
    ).toBeNull()
    expect(await teamSlugRedirect(new Request(`https://app.test/api/t/from-${tag}`), db)).toBeNull()
  })

  it(`uniqueSlug never hands out a slug a team still holds as a previous slug`, async () => {
    const tag = id8()
    const id = await team(`keep-${tag}`)
    await rename(id, `kept-${tag}`)
    expect(await uniqueSlug(db, `keep-${tag}`)).toBe(`keep-${tag}-1`)
    expect(await uniqueSlug(db, `free-${tag}`)).toBe(`free-${tag}`)
  })

  it(`0332 backfills prod's renamed team with \`feedback\`, once`, async () => {
    const prodTeamId = `e891ab20-6354-485f-a4ec-f0369a6de726`
    const [existing] = await db.select({ id: teams.id }).from(teams).where(eq(teams.id, prodTeamId))
    if (existing) return // a dev DB that already holds it: nothing to prove here
    const [held] = await db.select({ id: teams.id }).from(teams).where(eq(teams.slug, `feedback`))
    if (held) return // the backfill is a no-op while `feedback` is a live slug
    await team(`exponential-${id8()}`, prodTeamId)
    const migration = readFileSync(join(__dirname, `../db/out/0332_exp2516_team_previous_slugs.sql`), `utf8`)
    const backfill = migration
      .split(`--> statement-breakpoint`)
      .map((statement) => statement.trim())
      .find((statement) => statement.includes(`UPDATE "teams"`))
    expect(backfill).toBeTruthy()
    await db.execute(sql.raw(backfill!))
    await db.execute(sql.raw(backfill!))
    expect(await previous(prodTeamId)).toEqual([`feedback`])
    expect(await currentSlugFor(db, `feedback`)).toMatch(/^exponential-/)
  })
})
