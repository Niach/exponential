// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2772 (design-systems.json `composerPick` + `pickup.picked`): a start's
// `designSystemPick` pins the session's design system at creation, so the
// AGENT RECEIVES it: its brief's `## Design system` names the picked system
// (source `picked`), a child inherits it, `none` leaves the block out, and a
// message to an existing session cannot pick. Against the REAL migrated
// Postgres.

process.env.BETTER_AUTH_SECRET ||= `design-system-pick-test-secret-0123456789abcdef`

vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
  notifySessionAsk: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))

const ready = await probeRealDb(
  `SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'sessions' AND column_name = 'design_system_picked') AS ok`
)
if (!ready.ok) console.info(`[design-system-pick.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { composeSessionBrief } = await import(`@/lib/sessions/brief`)
const { sessionDesignSystemLabel } = await import(`@/lib/design-systems`)
const { designSystemsRouter } = await import(`@/lib/trpc/design-systems`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function world() {
  const me = `dsp-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${me}, 'Tester', ${`${me}@dsp.test`}, true, false, now(), now())
  `)
  made.users.push(me)
  const [team] = await db.insert(teams).values({ name: `DSP`, slug: `dsp-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: me, role: `owner` })
  invalidateMembershipCaches()
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: me, deviceId, label: `mac`, kind: `desktop` })
  const trpc = designSystemsRouter.createCaller({
    session: { user: { id: me } },
    db,
    request: new Request(`http://x.test`),
  } as never)
  const { designSystem: house } = await trpc.create({ teamId: team!.id, name: `House`, document: { format: 1, theme: { extends: `neutral` } } })
  await trpc.publish({ id: house.id, expectedRevision: 1 })
  const { designSystem: arc } = await trpc.create({ teamId: team!.id, name: `ARC`, document: { format: 1, theme: { extends: `playful` } } })
  await trpc.publish({ id: arc.id, expectedRevision: 1 })
  await trpc.setDefault({ teamId: team!.id, scope: `team`, designSystemId: house.id })
  return { me, teamId: team!.id, deviceId, house, arc }
}

const row = async (id: string) => (await db.select().from(sessions).where(eq(sessions.id, id)))[0]!

describe.skipIf(!ready.ok)(`#EXP-2772 the composer's design system pick reaches the agent`, () => {
  it(`a picked system is pinned at creation and the agent's brief carries it, a child inherits it`, async () => {
    const w = await world()
    const sent = await sendSession({
      userId: w.me,
      input: { teamId: w.teamId, deviceId: w.deviceId, text: `Build the settings page.`, designSystemPick: w.arc.id },
    })
    expect(await row(sent.sessionId)).toMatchObject({ designSystemPicked: true })
    expect((await row(sent.sessionId)).designSystemPinnedAt).not.toBeNull()

    const brief = await composeSessionBrief(sent.sessionId)
    expect(brief.designSystem).toMatchObject({ id: w.arc.id, version: 1, source: `picked` })
    expect(brief.teamPrompt).toContain(`## Design system`)
    expect(brief.teamPrompt).toContain(`**ARC** v1 (id ${w.arc.id}, picked for this session)`)
    expect(brief.teamPrompt).not.toContain(`**House**`)
    expect(await sessionDesignSystemLabel(sent.sessionId)).toEqual({ id: w.arc.id, name: `ARC`, version: 1 })

    const child = await sendSession({ userId: w.me, input: { parentId: sent.sessionId, text: `Do the icons.` } })
    const childBrief = await composeSessionBrief(child.sessionId)
    expect(childBrief.designSystem).toMatchObject({ id: w.arc.id, source: `picked` })
  })

  it(`untouched = the team default at the first brief; none = no block`, async () => {
    const w = await world()
    const plain = await sendSession({ userId: w.me, input: { teamId: w.teamId, deviceId: w.deviceId, text: `Hi.` } })
    expect(await sessionDesignSystemLabel(plain.sessionId)).toEqual({ id: w.house.id, name: `House`, version: 1 })
    expect((await composeSessionBrief(plain.sessionId)).designSystem).toMatchObject({ id: w.house.id, source: `team` })

    const none = await sendSession({ userId: w.me, input: { teamId: w.teamId, deviceId: w.deviceId, text: `Hi.`, designSystemPick: `none` } })
    const brief = await composeSessionBrief(none.sessionId)
    expect(brief.designSystem).toBeNull()
    expect(brief.teamPrompt ?? ``).not.toContain(`## Design system`)
    expect(await sessionDesignSystemLabel(none.sessionId)).toBeNull()
  })

  it(`refuses another team's system and a pick on an existing session`, async () => {
    const w = await world()
    const other = await world()
    await expect(
      sendSession({ userId: w.me, input: { teamId: w.teamId, deviceId: w.deviceId, text: `Hi.`, designSystemPick: other.arc.id } })
    ).rejects.toThrow(/not a design system of this team/)
    const sent = await sendSession({ userId: w.me, input: { teamId: w.teamId, deviceId: w.deviceId, text: `Hi.` } })
    await expect(
      sendSession({ userId: w.me, input: { sessionId: sent.sessionId, text: `Again.`, designSystemPick: w.arc.id } })
    ).rejects.toThrow(/only starts a new session/)
  })
})
