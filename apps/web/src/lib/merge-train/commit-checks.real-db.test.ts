// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { commitChecks, repositories, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import type { Forge } from "@/lib/ecode/forge"

// EXP-1709: commit_checks against the real migrated Postgres: one row per
// repository row of the full name, never downgraded, and the forge read-back.

const ready = await probeRealDb(`SELECT to_regclass('public.commit_checks') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[commit-checks.real-db] skipped: ${ready.reason}`)

const { writeCommitCheck, readCommitChecks } = await import(`@/lib/merge-train/commit-checks`)

const made: string[] = []
afterAll(async () => {
  if (!ready.ok || made.length === 0) return
  await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.join(`','`)}')`)}`)
})

async function repo(fullName: string, extra: Partial<typeof repositories.$inferInsert> = {}): Promise<string> {
  const slug = `cc-${crypto.randomUUID().slice(0, 8)}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  made.push(team!.id)
  const [row] = await db.insert(repositories).values({ teamId: team!.id, fullName, ...extra }).returning({ id: repositories.id })
  return row!.id
}

describe.skipIf(!ready.ok)(`commit_checks`, () => {
  it(`writes every repository row of the name and never downgrades a completed check`, async () => {
    const fullName = `org/cc-${crypto.randomUUID().slice(0, 6)}`
    const a = await repo(fullName)
    const b = await repo(fullName)
    expect(await writeCommitCheck({ repoFullName: fullName, sha: `s1`, check: { name: `gate`, status: `in_progress`, conclusion: null } })).toBe(2)
    await writeCommitCheck({ repoFullName: fullName, sha: `s1`, check: { name: `gate`, status: `completed`, conclusion: `success` } })
    await writeCommitCheck({ repoFullName: fullName, sha: `s1`, check: { name: `gate`, status: `queued`, conclusion: null } })
    for (const id of [a, b]) {
      const rows = await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, id))
      expect(rows.map((r) => [r.name, r.status, r.conclusion])).toEqual([[`gate`, `completed`, `success`]])
    }
  })

  it(`reads locally once settled, else from the forge and writes it back`, async () => {
    const fullName = `org/cc-${crypto.randomUUID().slice(0, 6)}`
    const id = await repo(fullName)
    let reads = 0
    const forge = {
      checksAt: async () => {
        reads++
        return [{ name: `gate`, status: `completed` as const, conclusion: `failure` }]
      },
    } as unknown as Forge
    expect(await readCommitChecks(forge, { id, fullName }, `s2`)).toEqual([{ name: `gate`, status: `completed`, conclusion: `failure` }])
    expect(await readCommitChecks(forge, { id, fullName }, `s2`)).toEqual([{ name: `gate`, status: `completed`, conclusion: `failure` }])
    expect(reads).toBe(1)
  })

  it(`a forge re-read keeps our own CI's rows the forge does not know (#EXP-2377)`, async () => {
    const fullName = `org/cc-${crypto.randomUUID().slice(0, 6)}`
    const id = await repo(fullName)
    await writeCommitCheck({ repoFullName: fullName, sha: `s3`, check: { name: `ecode typecheck`, status: `in_progress`, conclusion: null } })
    const forge = {
      checksAt: async () => [{ name: `gate`, status: `completed` as const, conclusion: `success` }],
    } as unknown as Forge
    expect(await readCommitChecks(forge, { id, fullName }, `s3`)).toEqual([
      { name: `gate`, status: `completed`, conclusion: `success` },
      { name: `ecode typecheck`, status: `in_progress`, conclusion: null },
    ])
  })

  // #EXP-2534: a bridged train's GitHub deliveries name the mirror target;
  // they land on every hosted row mirroring to it (not on a lookalike).
  it(`a GitHub full name also writes the hosted rows that mirror to it (#EXP-2534)`, async () => {
    const suffix = crypto.randomUUID().slice(0, 6)
    const target = `Org/Mirror-${suffix}`
    const github = await repo(target)
    const hosted = await repo(`team/app-${suffix}`, { provider: `ecode`, sync: { mode: `mirror`, url: `https://github.com/org/mirror-${suffix}.git` } })
    const off = await repo(`team/off-${suffix}`, { provider: `ecode`, sync: { mode: `none`, url: `https://github.com/${target}.git` } })
    const longer = await repo(`team/long-${suffix}`, { provider: `ecode`, sync: { mode: `mirror`, url: `https://github.com/${target}-2.git` } })
    expect(await writeCommitCheck({ repoFullName: target, sha: `s4`, check: { name: `gate`, status: `completed`, conclusion: `success` } })).toBe(2)
    for (const [id, n] of [[github, 1], [hosted, 1], [off, 0], [longer, 0]] as const) {
      expect((await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, id))).length).toBe(n)
    }
  })

  it(`a wanted name with no row re-reads the forge though the rest settled (#EXP-2534)`, async () => {
    const fullName = `org/cc-${crypto.randomUUID().slice(0, 6)}`
    const id = await repo(fullName)
    await writeCommitCheck({ repoFullName: fullName, sha: `s5`, check: { name: `ecode typecheck`, status: `completed`, conclusion: `success` } })
    let reads = 0
    const forge = {
      checksAt: async () => {
        reads++
        return [{ name: `gate`, status: `completed` as const, conclusion: `success` }]
      },
    } as unknown as Forge
    expect(await readCommitChecks(forge, { id, fullName }, `s5`)).toHaveLength(1)
    expect(reads).toBe(0)
    expect((await readCommitChecks(forge, { id, fullName }, `s5`, { want: [`gate`] }))!.map((c) => c.name).sort()).toEqual([`ecode typecheck`, `gate`])
    expect(reads).toBe(1)
  })
})
