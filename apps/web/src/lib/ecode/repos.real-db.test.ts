// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { teamMembers, teams, users } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2192: a hosted repo created through MCP (`repositories.create`) had
// no sharer, so only owners could manage it; its creator is its sharer, as
// a GitHub connect makes the connector (EXP-557).

const ready = await probeRealDb(`SELECT to_regclass('public.repositories') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[ecode repos.real-db] skipped: ${ready.reason}`)

const { createEcodeRepository } = await import(`@/lib/ecode/repos`)

const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  for (const id of made.teams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of made.users) await db.delete(users).where(eq(users.id, id))
})

describe.skipIf(!ready.ok)(`createEcodeRepository`, () => {
  it(`makes the creator the repo's sharer`, async () => {
    const slug = `er-${crypto.randomUUID().slice(0, 8)}`
    const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
    made.teams.push(team!.id)
    const userId = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: userId, name: slug, email: `${slug}@example.com` })
    made.users.push(userId)
    await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
    const row = await createEcodeRepository(userId, { teamId: team!.id, name: `dogfood` })
    expect(row).toMatchObject({ provider: `ecode`, fullName: `${slug}/dogfood`, sharedByUserId: userId })
  })
})
