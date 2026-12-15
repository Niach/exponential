// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { attachments, repoPacks, repositories, teamMembers, teams, users } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2785: the storage breakdown and the owners' 80 % / 95 % warnings
// against the real migrated Postgres: repos split into packs and backup
// bundles (superseded objects left out), each crossing warns the owners
// once, falling back re-arms it, and the 412 names the biggest parts.

const warnings = vi.hoisted(() => [] as { teamId: string; ownerIds: string[]; title: string; body: string }[])
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifyStorageWarning: async (args: (typeof warnings)[number]) => void warnings.push(args),
}))

const ready = await probeRealDb(`SELECT to_regclass('public.repo_packs') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[storage-warning.real-db] skipped: ${ready.reason}`)

const billing = await import(`@/lib/billing`)

const MB = 1024 * 1024
const made: { teams: string[]; users: string[] } = { teams: [], users: [] }
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length > 0) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length > 0) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

beforeEach(() => {
  warnings.length = 0
  process.env.CLOUD_INSTANCE = `true`
})

/** A team on the free 500 MB with an owner and a member, two ecode repos. */
async function team() {
  const slug = `st-${crypto.randomUUID().slice(0, 8)}`
  const [row] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  const teamId = row!.id
  made.teams.push(teamId)
  const people = [`owner`, `member`].map((role) => ({ id: crypto.randomUUID(), role }))
  await db.insert(users).values(people.map((p) => ({ id: p.id, name: p.role, email: `${p.id}@example.test` })))
  made.users.push(...people.map((p) => p.id))
  await db.insert(teamMembers).values(people.map((p) => ({ teamId, userId: p.id, role: p.role as `owner` | `member` })))
  const repos = await db
    .insert(repositories)
    .values([`big`, `small`].map((name) => ({ teamId, provider: `ecode` as const, fullName: `${slug}/${name}`, remoteUrl: `exp://${slug}/${name}` })))
    .returning({ id: repositories.id, fullName: repositories.fullName })
  return { teamId, slug, ownerId: people[0]!.id, big: repos[0]!, small: repos[1]! }
}

async function object(t: { teamId: string }, repositoryId: string, kind: `pack` | `bundle` | `upload`, mb: number, superseded = false) {
  await db.insert(repoPacks).values({
    teamId: t.teamId,
    repositoryId,
    kind,
    key: `ecode/${t.teamId}/${repositoryId}/${kind}s/${crypto.randomUUID()}.${kind}`,
    bytes: mb * MB,
    supersededAt: superseded ? new Date() : null,
  })
}

async function attachment(teamId: string, mb: number) {
  await db.insert(attachments).values({
    teamId,
    storageKey: `test/${crypto.randomUUID()}`,
    filename: `f.bin`,
    url: `/api/attachments/test`,
    contentType: `application/octet-stream`,
    sizeBytes: mb * MB,
  } as typeof attachments.$inferInsert)
}

async function warnedPct(teamId: string) {
  const [row] = await db.select({ pct: teams.storageWarnedPct }).from(teams).where(eq(teams.id, teamId))
  return row!.pct
}

describe.skipIf(!ready.ok)(`team storage breakdown and warnings (#EXP-2785)`, () => {
  it(`breaks the use down per repo, bundles apart, superseded objects left out`, async () => {
    const t = await team()
    await object(t, t.big.id, `pack`, 10)
    await object(t, t.big.id, `bundle`, 40)
    await object(t, t.big.id, `bundle`, 30)
    await object(t, t.big.id, `pack`, 99, true)
    await object(t, t.small.id, `upload`, 5)
    await attachment(t.teamId, 20)
    const usage = await billing.getTeamUsage(t.teamId)
    expect(usage.storageMb).toBe(105)
    expect(usage.storage).toEqual({
      attachmentsBytes: 20 * MB,
      ciLogsBytes: 0,
      repos: [
        { repositoryId: t.big.id, fullName: t.big.fullName, packBytes: 10 * MB, bundleBytes: 70 * MB, bundles: 2 },
        { repositoryId: t.small.id, fullName: t.small.fullName, packBytes: 5 * MB, bundleBytes: 0, bundles: 0 },
      ],
    })
  })

  it(`warns the owners once at 80 %, once at 95 %, and once at the first refusal; falling back re-arms it`, async () => {
    const t = await team()
    await object(t, t.big.id, `bundle`, 300)
    await attachment(t.teamId, 50)

    // 350 + 50 = 400 MB of 500: 80 %.
    await billing.assertWithinStorageLimit(t.teamId, 50 * MB)
    expect(warnings).toHaveLength(1)
    expect(warnings[0]!.ownerIds).toEqual([t.ownerId])
    expect(warnings[0]!.title).toBe(`${t.slug} uses 80% of its storage (400 MB of 500 MB)`)
    expect(warnings[0]!.body).toContain(`Biggest parts: repositories 300 MB (backup bundles 300 MB; biggest ${t.big.fullName} 300 MB), attachments 50 MB.`)
    expect(await warnedPct(t.teamId)).toBe(80)

    // Still 80 %: no news.
    await billing.assertWithinStorageLimit(t.teamId, 60 * MB)
    expect(warnings).toHaveLength(1)

    // 95 %.
    await attachment(t.teamId, 100)
    await billing.assertWithinStorageLimit(t.teamId, 30 * MB)
    expect(warnings).toHaveLength(2)
    expect(warnings[1]!.title).toContain(`uses 96% of its storage`)
    expect(await warnedPct(t.teamId)).toBe(95)

    // The refusal: the 412 names the parts, the owners hear it once.
    const refused = await billing.assertWithinStorageLimit(t.teamId, 100 * MB).catch((e: unknown) => e as Error)
    expect(refused).toBeInstanceOf(Error)
    expect((refused as Error).message).toContain(
      `The team uses 450 MB and this upload adds 100 MB. Biggest parts: repositories 300 MB (backup bundles 300 MB; biggest ${t.big.fullName} 300 MB), attachments 150 MB.`
    )
    expect(warnings).toHaveLength(3)
    expect(warnings[2]!.title).toContain(`reached its storage limit`)
    await billing.assertWithinStorageLimit(t.teamId, 100 * MB).catch(() => null)
    expect(warnings).toHaveLength(3)

    // Files deleted: the level falls quietly, the next crossing warns again.
    await db.delete(attachments).where(eq(attachments.teamId, t.teamId))
    await billing.assertWithinStorageLimit(t.teamId, MB)
    expect(await warnedPct(t.teamId)).toBe(0)
    expect(warnings).toHaveLength(3)
    await billing.assertWithinStorageLimit(t.teamId, 100 * MB)
    expect(warnings).toHaveLength(4)
    expect(await warnedPct(t.teamId)).toBe(80)
  })

  it(`two uploads at the same crossing warn once (the row lock)`, async () => {
    const t = await team()
    await object(t, t.big.id, `pack`, 420)
    await Promise.all([billing.assertWithinStorageLimit(t.teamId, MB), billing.assertWithinStorageLimit(t.teamId, MB)])
    expect(warnings).toHaveLength(1)
  })

  it(`a session's tool note past 80 %, nothing below or self-hosted`, async () => {
    const t = await team()
    await object(t, t.big.id, `pack`, 100)
    expect(await billing.storageWarningNote(t.teamId)).toBeNull()
    await object(t, t.big.id, `bundle`, 380)
    expect(await billing.storageWarningNote(t.teamId)).toBe(
      `${t.slug} uses 96% of its storage (480 MB of 500 MB). Biggest parts: repositories 480 MB (backup bundles 380 MB, packs 100 MB; biggest ${t.big.fullName} 480 MB). At the limit, uploads, git pushes and CI logs are refused. An owner frees space in Settings → Storage.`
    )
    process.env.CLOUD_INSTANCE = ``
    expect(await billing.storageWarningNote(t.teamId)).toBeNull()
  })
})
