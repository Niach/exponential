// @vitest-environment node
import { afterEach, describe, expect, it } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { goneUploads, teamMembers, teams, users } from "@/db/schema"
import { inRollback, probeRealDb, type RealDbTx } from "@/test/real-db"
import { guardAndCleanupTeamsForUserDeletion } from "./account-deletion"
import { claimPlaceholder } from "./placeholder-members"

// A team shared only with placeholders is its owner's own and goes with the
// account; a real member, also one who arrives in that very moment, keeps it.

const ready = await probeRealDb(`SELECT to_regclass('team_members') IS NOT NULL AND to_regclass('auth_sessions') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[account-deletion.real-db] skipped: ${ready.reason}`)

type Db = Pick<typeof db, `insert`>
const made = { users: [] as string[], teams: [] as string[] }

async function person(on: Db, kind: `real` | `placeholder`) {
  const id = `del-${crypto.randomUUID()}`
  const now = new Date()
  await on.insert(users).values({ id, name: kind, email: `${id}@deletion.test`, emailVerified: true, placeholderAt: kind === `placeholder` ? now : null, createdAt: now, updatedAt: now })
  made.users.push(id)
  return id
}

async function teamOf(on: Db, owner: string, others: Array<[string, `owner` | `member`]>) {
  const [team] = await on.insert(teams).values({ name: `Deletion`, slug: `del-${crypto.randomUUID().slice(0, 12)}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await on.insert(teamMembers).values([{ teamId: team!.id, userId: owner, role: `owner` as const }, ...others.map(([userId, role]) => ({ teamId: team!.id, userId, role }))])
  return team!.id
}

const exists = async (on: Pick<typeof db, `select`>, team: string) => (await on.select({ id: teams.id }).from(teams).where(eq(teams.id, team))).length === 1
const left = async (on: Pick<typeof db, `select`>, ids: string[]) => (await on.select({ id: users.id }).from(users).where(inArray(users.id, ids))).map((row) => row.id).sort()
const remove = (tx: RealDbTx, id: string, who: `self` | `admin` = `self`) => guardAndCleanupTeamsForUserDeletion(tx as never, id, who)

describe.skipIf(!ready.ok)(`deleting an account that owns a team (real db)`, () => {
  for (const who of [`self`, `admin`] as const) {
    it(`${who}: placeholders only: the team goes, and they do`, async () => {
      await inRollback(async (tx) => {
        const me = await person(tx, `real`)
        const [a, b, elsewhere] = [await person(tx, `placeholder`), await person(tx, `placeholder`), await person(tx, `placeholder`)]
        const team = await teamOf(tx, me, [[a, `member`], [b, `member`], [elsewhere, `member`]])
        const other = await teamOf(tx, await person(tx, `real`), [[elsewhere, `member`]])
        expect((await remove(tx, me, who)).deletedTeamIds).toEqual([team])
        expect(await exists(tx, team)).toBe(false)
        expect(await exists(tx, other)).toBe(true)
        // The one another team seats stays.
        expect(await left(tx, [a, b, elsewhere])).toEqual([elsewhere])
      })
    })

    it(`${who}: one real member among placeholders, or alone: refused`, async () => {
      await inRollback(async (tx) => {
        const me = await person(tx, `real`)
        const [ghost, member] = [await person(tx, `placeholder`), await person(tx, `real`)]
        await teamOf(tx, me, [[ghost, `member`], [member, `member`]])
        await expect(remove(tx, me, who)).rejects.toThrow(/only owner/)
        const you = await person(tx, `real`)
        await teamOf(tx, you, [[member, `member`]])
        await expect(remove(tx, you, who)).rejects.toThrow(/only owner/)
      })
    })
  }

  it(`the notes about the person's deleted uploads go with the account`, async () => {
    await inRollback(async (tx) => {
      const [me, other] = [await person(tx, `real`), await person(tx, `real`)]
      const [mine, theirs] = [crypto.randomUUID(), crypto.randomUUID()]
      await tx.insert(goneUploads).values([{ attachmentId: mine, uploaderId: me }, { attachmentId: theirs, uploaderId: other }])
      await remove(tx, me)
      await tx.delete(users).where(eq(users.id, me))
      const notes = await tx.select({ id: goneUploads.attachmentId }).from(goneUploads).where(inArray(goneUploads.attachmentId, [mine, theirs]))
      expect(notes).toEqual([{ id: theirs }])
    })
  })

  it(`a placeholder invited as an owner keeps the team`, async () => {
    await inRollback(async (tx) => {
      const me = await person(tx, `real`)
      const team = await teamOf(tx, me, [[await person(tx, `placeholder`), `owner`]])
      expect((await remove(tx, me)).deletedTeamIds).toEqual([])
      expect(await exists(tx, team)).toBe(true)
    })
  })

  it(`a placeholder who can sign in already is a real member`, async () => {
    await inRollback(async (tx) => {
      for (const row of [
        (id: string) => sql`INSERT INTO accounts (id, account_id, provider_id, user_id, created_at, updated_at) VALUES (${id}, ${id}, 'google', ${id}, now(), now())`,
        (id: string) => sql`INSERT INTO auth_sessions (id, token, user_id, expires_at, created_at, updated_at) VALUES (${id}, ${id}, ${id}, now() + interval '1 day', now(), now())`,
      ]) {
        const [me, early] = [await person(tx, `real`), await person(tx, `placeholder`)]
        await teamOf(tx, me, [[early, `member`]])
        await tx.execute(row(early))
        await expect(remove(tx, me)).rejects.toThrow(/only owner/)
      }
    })
  })

  // Committed rows: two connections have to see them.
  describe(`at the same moment`, () => {
    afterEach(async () => {
      if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams.splice(0)))
      if (made.users.length) await db.delete(users).where(inArray(users.id, made.users.splice(0)))
    })

    /** `first` holds its change back until the deletion waits for it. */
    async function race(first: (tx: RealDbTx, w: { me: string; ghost: string; guest: string; team: string }) => Promise<unknown>) {
      made.teams.length = made.users.length = 0
      const [me, ghost, guest] = [await person(db, `real`), await person(db, `placeholder`), await person(db, `real`)]
      const w = { me, ghost, guest, team: await teamOf(db, me, [[ghost, `member`]]) }
      let go!: () => void
      const held = new Promise<void>((resolve) => (go = resolve))
      let done!: () => void
      const changed = new Promise<void>((resolve) => (done = resolve))
      const arriving = db.transaction(async (tx) => {
        await first(tx, w)
        done()
        await held
      })
      await changed
      let pid = 0
      const deleting = db
        .transaction(async (tx) => {
          pid = Number((await tx.execute(sql`SELECT pg_backend_pid() AS pid`)).rows[0]!.pid)
          return remove(tx, me)
        })
        .then(
          () => `deleted`,
          (e: Error) => e.message
        )
      for (;;) {
        const { rows } = await db.execute(sql`SELECT cardinality(pg_blocking_pids(${pid}::int)) AS n`)
        if (pid && Number(rows[0]!.n) > 0) break
        await new Promise((resolve) => setTimeout(resolve, 10))
      }
      go()
      await arriving
      expect(await deleting).toMatch(/only owner/)
      expect(await exists(db, w.team)).toBe(true)
    }

    it(`the deletion is first: who joins then gets an error, nothing half-done`, async () => {
      made.teams.length = made.users.length = 0
      const [me, ghost, guest] = [await person(db, `real`), await person(db, `placeholder`), await person(db, `real`)]
      const team = await teamOf(db, me, [[ghost, `member`]])
      let joining!: Promise<string>
      await db.transaction(async (tx) => {
        expect((await remove(tx, me)).deletedTeamIds).toEqual([team])
        const { rows } = await tx.execute(sql`SELECT pg_backend_pid() AS pid`)
        joining = db
          .insert(teamMembers)
          .values({ teamId: team, userId: guest, role: `member` })
          .then(
            () => `joined`,
            (e: { code?: string; cause?: { code?: string } }) => e.code ?? e.cause?.code ?? `?`
          )
        for (;;) {
          const waiting = await db.execute(sql`SELECT count(*)::int AS n FROM pg_stat_activity WHERE ${Number(rows[0]!.pid)}::int = ANY(pg_blocking_pids(pid))`)
          if (Number(waiting.rows[0]!.n) > 0) break
          await new Promise((resolve) => setTimeout(resolve, 10))
        }
      })
      expect(await joining).toBe(`23503`)
      expect(await exists(db, team)).toBe(false)
      expect(await left(db, [guest])).toEqual([guest])
    })
    it(`the placeholder signs in: the team stays`, () => race((tx, w) => claimPlaceholder(tx as never, w.ghost)))
    it(`another account takes over its seat: the team stays`, () => race((tx, w) => tx.update(teamMembers).set({ userId: w.guest }).where(eq(teamMembers.userId, w.ghost))))
    it(`somebody joins: the team stays`, () => race((tx, w) => tx.insert(teamMembers).values({ teamId: w.team, userId: w.guest, role: `member` })))
  })
})
