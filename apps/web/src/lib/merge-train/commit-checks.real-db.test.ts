// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { commitChecks, repositories, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import type { TrainCheck } from "@exp/domain-contract/merge-train"
import type { Forge } from "@/lib/ecode/forge"

// EXP-1709: commit_checks against the real migrated Postgres: one row per
// repository row, never downgraded, and the forge read-back.

const ready = await probeRealDb(`SELECT to_regclass('public.commit_checks') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[commit-checks.real-db] skipped: ${ready.reason}`)

const { writeCommitCheck, readBridgedChecks, readCommitChecks } = await import(`@/lib/merge-train/commit-checks`)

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
  it(`writes every repository row it is given and never downgrades a completed check`, async () => {
    const fullName = `org/cc-${crypto.randomUUID().slice(0, 6)}`
    const a = await repo(fullName)
    const b = await repo(fullName)
    expect(await writeCommitCheck({ repositoryIds: [a, b], sha: `s1`, check: { name: `gate`, status: `in_progress`, conclusion: null } })).toBe(2)
    await writeCommitCheck({ repositoryIds: [a, b], sha: `s1`, check: { name: `gate`, status: `completed`, conclusion: `success` } })
    await writeCommitCheck({ repositoryIds: [a, b], sha: `s1`, check: { name: `gate`, status: `queued`, conclusion: null } })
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

  it(`a read-back keeps the stored link and start`, async () => {
    const id = await repo(`org/cc-${crypto.randomUUID().slice(0, 6)}`)
    const startedAt = new Date(`2026-12-01T10:00:00Z`)
    await writeCommitCheck({ repositoryIds: [id], sha: `s6`, check: { name: `gate`, status: `in_progress`, conclusion: null, detailsUrl: `https://ci.test/1`, startedAt, completedAt: null } })
    const forge = { checksAt: async () => [{ name: `gate`, status: `completed` as const, conclusion: `success` }] } as unknown as Forge
    await readCommitChecks(forge, { id, fullName: `x/y` }, `s6`)
    const [row] = await db.select().from(commitChecks).where(eq(commitChecks.repositoryId, id))
    expect(row).toMatchObject({ status: `completed`, conclusion: `success`, detailsUrl: `https://ci.test/1`, startedAt })
  })

  it(`a forge re-read keeps our own CI's rows the forge does not know (#EXP-2377)`, async () => {
    const fullName = `org/cc-${crypto.randomUUID().slice(0, 6)}`
    const id = await repo(fullName)
    await writeCommitCheck({ repositoryIds: [id], sha: `s3`, check: { name: `ecode typecheck`, status: `in_progress`, conclusion: null } })
    const forge = {
      checksAt: async () => [{ name: `gate`, status: `completed` as const, conclusion: `success` }],
    } as unknown as Forge
    expect(await readCommitChecks(forge, { id, fullName }, `s3`)).toEqual([
      { name: `gate`, status: `completed`, conclusion: `success` },
      { name: `ecode typecheck`, status: `in_progress`, conclusion: null },
    ])
  })

  it(`a bridged run reads the mirror every time; our rows add our own CI's names only (#EXP-2866)`, async () => {
    const id = await repo(`org/cc-${crypto.randomUUID().slice(0, 6)}`)
    const check = (name: string, status: `completed` | `in_progress`, conclusion: string | null) => ({ name, status, conclusion })
    const ours = check(`ecode typecheck`, `completed`, `success`)
    for (const row of [ours, check(`gate`, `completed`, `failure`)]) await writeCommitCheck({ repositoryIds: [id], sha: `s5`, check: row })
    const only = { branch: `exp-train/t`, runIds: [`7`] }
    const asked: unknown[] = []
    let there: TrainCheck[] | null = []
    const forge = {
      checksAt: async (_repo: unknown, sha: string, runs: unknown) => {
        asked.push([sha, runs])
        return there
      },
    } as unknown as Forge
    const read = () => readBridgedChecks(forge, { id, fullName: `x/y` }, `s5`, { want: [`gate`], only })
    expect(await read()).toEqual([ours])
    there = [check(`gate`, `in_progress`, null), check(`ecode typecheck`, `completed`, `failure`)]
    expect(await read()).toEqual([there[0], ours])
    there = [check(`gate`, `completed`, `success`)]
    expect(await read()).toEqual([there[0], ours])
    there = null
    expect(await read()).toBeNull()
    expect(asked).toEqual(Array(4).fill([`s5`, only]))
  })
})
