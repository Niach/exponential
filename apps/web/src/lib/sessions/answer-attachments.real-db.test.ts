// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { attachments, boards, devices, installs, messages, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { generateTreeKey, sealBody, sealCard, wrapTreeKey } from "@exp/domain-contract/sealed-content"

// #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): an answer's pictures and
// files, against the REAL migrated Postgres: claimed onto the card's
// message, named in the card (`answerAttachments`, clear on a sealed card
// too), read by the agent as the answer text's attachment block; refused
// when foreign, over the caps or on a dismiss.

process.env.BETTER_AUTH_SECRET ||= `sealed-plan-test-secret-0123456789abcdef`

vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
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

const ready = await probeRealDb(`
  SELECT (
    EXISTS (SELECT 1 FROM information_schema.columns
      WHERE table_name = 'messages' AND column_name = 'attachment_ids')
    AND EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'session_keys')
    AND EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors')
  ) AS ok
`)
if (!ready.ok) console.info(`[answer-attachments.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { postShowCard, buildQuestionCard, buildSealedShowCard } = await import(`@/lib/sessions/plan`)
const { answerText } = await import(`@exp/domain-contract/plan-card`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `answer-files-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@answer-files.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

const caller = (userId: string) =>
  sessionsRouter.createCaller({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) } as never)

async function world() {
  const owner = await user()
  const [team] = await db.insert(teams).values({ name: `Sealed`, slug: `sealed-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  await db.insert(boards).values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `SP` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  const installKey = generateTreeKey()
  const [install] = await db
    .insert(installs)
    .values({ userId: owner, kind: `desktop`, endpointId: `ep-${crypto.randomUUID()}`, x25519Public: installKey.publicKey })
    .returning({ id: installs.id })
  const tree = generateTreeKey()
  const seal = {
    installId: install!.id,
    publicKey: tree.publicKey,
    epoch: 1 as const,
    wraps: [{ installId: install!.id, wrapped: wrapTreeKey(installKey.publicKey, tree.secret) }],
  }
  const rootId = (
    await sendSession({ userId: owner, input: { teamId, deviceId, text: sealBody(tree.publicKey, 1, `root`), seal } })
  ).sessionId
  const childId = (await sendSession({ userId: owner, input: { parentId: rootId, text: sealBody(tree.publicKey, 1, `child`) } }))
    .sessionId
  const plainRoot = (await sendSession({ userId: owner, input: { teamId, deviceId, text: `plain root` } })).sessionId
  const plainChild = (await sendSession({ userId: owner, input: { parentId: plainRoot, text: `plain child` } })).sessionId
  const upload = async (uploaderId = owner, filename = `a.png`, contentType = `image/png`) =>
    (
      await db
        .insert(attachments)
        .values({ teamId, uploaderId, filename, contentType, sizeBytes: 3, url: `/x`, storageKey: `k-${id8()}` } as never)
        .returning({ id: attachments.id })
    )[0]!.id
  return { owner, teamId, tree, rootId, childId, plainRoot, plainChild, upload }
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

const message = async (id: string) => (await db.select().from(messages).where(eq(messages.id, id)).limit(1))[0]!
const ownerOf = async (id: string) => (await db.select().from(attachments).where(eq(attachments.id, id)))[0]!.messageId

async function plainQuestion(w: Awaited<ReturnType<typeof world>>) {
  const card = buildQuestionCard({ question: `Which crop?`, options: [{ label: `Tight` }] })
  return (await postShowCard({ userId: w.owner, sessionId: w.plainChild, card, replace: false })).messageId
}

describe.skipIf(!ready.ok)(`answer attachments`, () => {
  it(`a question's answer claims its picture and file onto the card and names them in order`, async () => {
    const w = await world()
    const messageId = await plainQuestion(w)
    const shot = await w.upload(w.owner, `crop.png`, `image/png`)
    const spec = await w.upload(w.owner, `spec [v2].pdf`, `application/pdf`)
    await caller(w.owner).answer({ messageId, answer: `Like [Image #1]`, attachmentIds: [spec, shot] })
    const row = await message(messageId)
    expect(row.answeredAt).not.toBeNull()
    expect(row.card).toMatchObject({
      answer: `Like [Image #1]`,
      answerAttachments: [
        { id: spec, name: `spec [v2].pdf`, image: false },
        { id: shot, name: `crop.png`, image: true },
      ],
    })
    expect(await ownerOf(shot)).toBe(messageId)
    expect(await ownerOf(spec)).toBe(messageId)
    // The agent reads them as the steered message's block (images first).
    expect(answerText(row.card as never)).toBe(
      `Answer to "Which crop?": Like [Image #1]\n\n![image](/api/attachments/${shot})\n[spec [v2\\].pdf](/api/attachments/${spec})`
    )
  })

  it(`a foreign upload, a dismiss with files and five pictures are refused; nothing is claimed`, async () => {
    const w = await world()
    const messageId = await plainQuestion(w)
    const stranger = await user()
    const foreign = await w.upload(stranger)
    await expect(caller(w.owner).answer({ messageId, answer: `A`, attachmentIds: [foreign] })).rejects.toThrow(/uploaded to this team/)
    const mine = await w.upload()
    await expect(caller(w.owner).answer({ messageId, dismissed: true, attachmentIds: [mine] })).rejects.toThrow(/dismiss/)
    const five = await Promise.all([0, 1, 2, 3, 4].map(() => w.upload()))
    await expect(caller(w.owner).answer({ messageId, answer: `A`, attachmentIds: five })).rejects.toThrow(/at most four pictures/)
    expect((await message(messageId)).answeredAt).toBeNull()
    for (const id of [mine, ...five]) expect(await ownerOf(id)).toBeNull()
  })

  it(`a lost race leaves the files unclaimed`, async () => {
    const w = await world()
    const messageId = await plainQuestion(w)
    await caller(w.owner).answer({ messageId, answer: `A` })
    const late = await w.upload()
    await expect(caller(w.owner).answer({ messageId, answer: `B`, attachmentIds: [late] })).rejects.toThrow(/Already answered/)
    expect(await ownerOf(late)).toBeNull()
  })

  it(`a sealed plan's answer names its files in clear beside the envelope`, async () => {
    const w = await world()
    const card = buildSealedShowCard(sealCard(w.tree.publicKey, 1, { kind: `plan`, plan: `Do it` }))
    const { messageId } = await postShowCard({ userId: w.owner, sessionId: w.childId, card, replace: false, sealed: {} })
    const shot = await w.upload()
    const sealedCard = sealCard(w.tree.publicKey, 1, { kind: `plan`, plan: `Do it`, decision: `rejected`, feedback: `see [Image #1]` }) as {
      kind: string
      sealed: string
    }
    await caller(w.owner).answer({ messageId, sealedCard, attachmentIds: [shot] })
    expect((await message(messageId)).card).toMatchObject({
      decision: `rejected`,
      sealed: sealedCard.sealed,
      answerAttachments: [{ id: shot, name: `a.png`, image: true }],
    })
    expect(await ownerOf(shot)).toBe(messageId)
  })

  it(`the bus answer (sessions.send {answer: {attachmentIds}}) carries files too`, async () => {
    const w = await world()
    const messageId = await plainQuestion(w)
    const shot = await w.upload()
    await sendSession({ userId: w.owner, input: { sessionId: w.plainChild, answer: { messageId, answer: `Tight`, attachmentIds: [shot] } } })
    expect((await message(messageId)).card).toMatchObject({ answerAttachments: [{ id: shot, image: true }] })
  })
})
