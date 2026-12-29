// @vitest-environment node
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { afterAll, describe, expect, it } from "vitest"
import { eq } from "drizzle-orm"
import { accounts, users } from "@/db/auth-schema"
import { teamMembers, teams } from "@/db/schema"
import { auth } from "@/lib/auth"
import { inRollback, probeRealDb } from "@/test/real-db"
import { ensureReviewer, refuseTeams } from "./seed-review-demo"

const ready = await probeRealDb(`SELECT to_regclass('accounts') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[seed-review-demo.real-db] skipped: ${ready.reason}`)

const dir = mkdtempSync(join(tmpdir(), `seed-review-`))
afterAll(() => rmSync(dir, { recursive: true, force: true }))
const PASSWORD = `314159265358979323846264`
const file = join(dir, `password`)
writeFileSync(file, `${PASSWORD}\n`)
const address = () => `review-${crypto.randomUUID().slice(0, 8)}@seed.test`

describe.skipIf(!ready.ok)(`the reviewers' account (real db)`, () => {
  it(`has the password of the file, and a second run finds it`, async () => {
    await inRollback(async (tx) => {
      const email = address()
      const made = await ensureReviewer(email, file, tx)
      const [login] = await tx.select().from(accounts).where(eq(accounts.userId, made.id))
      const { password } = await auth.$context
      expect(await password.verify({ hash: login!.password!, password: PASSWORD })).toBe(true)
      expect((await ensureReviewer(email, undefined, tx)).id).toBe(made.id)
    })
  })

  it(`an account without a password is said and refused`, async () => {
    await inRollback(async (tx) => {
      const email = address()
      await tx.insert(users).values({ id: `half-${crypto.randomUUID()}`, name: `Half`, email, emailVerified: true, createdAt: new Date(), updatedAt: new Date() })
      await expect(ensureReviewer(email, file, tx)).rejects.toThrow(/has no password/)
    })
  })

  it(`alone it may be in no team`, async () => {
    await inRollback(async (tx) => {
      const { id } = await ensureReviewer(address(), file, tx)
      await refuseTeams(id, tx)
      const [team] = await tx.insert(teams).values({ name: `Real`, slug: `seed-${crypto.randomUUID().slice(0, 8)}` }).returning({ id: teams.id })
      await tx.insert(teamMembers).values({ teamId: team!.id, userId: id, role: `member` })
      await expect(refuseTeams(id, tx)).rejects.toThrow(/is in a team/)
    })
  })

  it(`a failing password leaves no account behind`, async () => {
    await inRollback(async (tx) => {
      const email = address()
      const empty = join(dir, `empty`)
      writeFileSync(empty, `\n`)
      await expect(ensureReviewer(email, empty, tx)).rejects.toThrow(/is empty/)
      expect(await tx.select().from(users).where(eq(users.email, email))).toEqual([])
    })
  })
})
