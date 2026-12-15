// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { digestMessages, type ConversationDigest } from "@exp/domain-contract/chats"
import { needsYou, type NeedsYouMessageInput } from "@exp/domain-contract/needs-you"
import { db } from "@/db/connection"
import { agents, devices, messages, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2776 (needs-you.json): the two reports, end to end against the REAL
// migrated Postgres. A team agent's conversation (not shared, its starter's)
// posts a paged plan: the SQL digest lists it for the starter alone, and the
// moment the plan is decided (or dismissed) the digest no longer does, in the
// same write. Both reports (an answered plan lingering on web until a hard
// reload; an agent conversation's open plan missing on the desktop) were
// Electric's log compaction freezing synced rows (#208), not this path.

process.env.BETTER_AUTH_SECRET ||= `needs-you-plan-secret-0123456789abcdef`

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
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(
  `SELECT (EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'sessions' AND column_name = 'digest')
    AND EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'conversation_digest')) AS ok`
)
if (!ready.ok) console.info(`[needs-you-plan.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
const { buildPlanCard, postAskCard } = await import(`@/lib/sessions/plan`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function user(): Promise<string> {
  const id = `ny-plan-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@needs.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

const trpc = (userId: string) =>
  sessionsRouter.createCaller({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) } as never)

/** A member's Needs you rows, as every client folds them from the synced
 *  session row's digest. */
async function rows(me: string, sessionId: string) {
  const [session] = await db.select().from(sessions).where(eq(sessions.id, sessionId))
  return needsYou({
    now: Date.now(),
    me,
    sessions: [
      { id: session!.id, rootId: session!.rootId, name: `Intake`, status: session!.status, agentId: session!.agentId, userId: session!.userId },
    ],
    messages: digestMessages(session!.id, session!.digest as ConversationDigest) as unknown as NeedsYouMessageInput[],
  })
}

/** A team agent's conversation (Intake-like) with a paged plan waiting. */
async function agentPlan() {
  const me = await user()
  const mate = await user()
  const [team] = await db.insert(teams).values({ name: `Team`, slug: `ny-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values([
    { teamId: team!.id, userId: me, role: `owner` },
    { teamId: team!.id, userId: mate, role: `member` },
  ])
  invalidateMembershipCaches()
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: me, deviceId, label: `mac`, kind: `desktop` })
  const [agent] = await db
    .insert(agents)
    .values({ teamId: team!.id, name: `Intake`, instructions: ``, triggers: [], defaults: { deviceId, cli: null, account: null, model: null }, ownerId: me })
    .returning()
  const { sessionId } = await sendSession({ userId: me, input: { agentId: agent!.id, text: `Triage the board.` } })
  await trpc(me).claim({ sessionId, deviceId })
  const plan = await postAskCard({
    userId: me,
    sessionId,
    card: buildPlanCard({
      title: `Issue debt`,
      pages: [
        { title: `Where we are`, text: `12 stale issues.` },
        { title: `Close them?`, text: `The oldest first.`, question: { id: `q1`, prompt: `Close all?`, options: [{ label: `Yes` }, { label: `No` }] } },
      ],
    }),
  })
  return { me, mate, sessionId, messageId: plan.messageId }
}

describe.skipIf(!ready.ok)(`#EXP-2776 an agent conversation's plan in Needs you`, () => {
  it(`is a row for its starter (never another member) until it is decided`, async () => {
    const w = await agentPlan()
    expect(await rows(w.me, w.sessionId)).toMatchObject([{ messageId: w.messageId, sessionId: w.sessionId, kind: `plan`, opens: `plan` }])
    expect(await rows(w.mate, w.sessionId)).toEqual([])
    await trpc(w.me).answer({ messageId: w.messageId, decision: `approved`, answers: { q1: [`Yes`] } })
    const [card] = await db.select().from(messages).where(eq(messages.id, w.messageId))
    expect(card!.answeredAt).not.toBeNull()
    // The digest the clients sync dropped it in the decision's own write.
    expect(await rows(w.me, w.sessionId)).toEqual([])
  })

  it(`leaves the digest on a dismiss too`, async () => {
    const w = await agentPlan()
    expect(await rows(w.me, w.sessionId)).toHaveLength(1)
    await trpc(w.me).answer({ messageId: w.messageId, dismissed: true })
    expect(await rows(w.me, w.sessionId)).toEqual([])
  })
})
