// @vitest-environment node
// The import's own writes, unstubbed, against the REAL migrated Postgres: the
// server acts for the importer, who has no sign-in in this process.
import { afterAll, describe, expect, it } from "vitest"
import { eq } from "drizzle-orm"
import { probeRealDb } from "@/test/real-db"

process.env.BETTER_AUTH_SECRET ||= `apply-db-test-secret-0123456789abcdef`
const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'team_invites') AS ok`)
if (!ready.ok) console.info(`[apply-db.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { users } = await import(`@/db/auth-schema`)
const { teamInvites, teamMembers, teams } = await import(`@/db/schema`)
const { createDbApplyPorts } = await import(`./apply-db`)

const made: { userId?: string; teamId?: string } = {}
afterAll(async () => {
  if (made.teamId) await db.delete(teams).where(eq(teams.id, made.teamId))
  if (made.userId) await db.delete(users).where(eq(users.id, made.userId))
})

describe.skipIf(!ready.ok)(`the import's ports`, () => {
  it(`createInvite invites as the importer`, async () => {
    const id = crypto.randomUUID().slice(0, 8)
    const now = new Date()
    const importer = { id: `importer-${id}`, email: `importer-${id}@imports.test`, name: `Importer`, image: null, emailVerified: true, createdAt: now, updatedAt: now }
    await db.insert(users).values(importer as never)
    made.userId = importer.id
    const [team] = await db.insert(teams).values({ name: `Import ${id}`, slug: `import-${id}` }).returning({ id: teams.id })
    made.teamId = team!.id
    await db.insert(teamMembers).values({ teamId: team!.id, userId: importer.id, role: `owner` })

    const ports = createDbApplyPorts({ job: { id: crypto.randomUUID(), teamId: team!.id, credential: null, claimToken: `claim` }, namespace: `test`, importer, source: {} as never })
    await ports.createInvite({ email: `invited-${id}@imports.test`, name: `Invited` })
    const invites = await db.select({ email: teamInvites.email }).from(teamInvites).where(eq(teamInvites.teamId, team!.id))
    expect(invites.map((row) => row.email)).toEqual([`invited-${id}@imports.test`])
  })
})
