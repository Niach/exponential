// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, apps, attachments, boards, designSystems, devices, installs, issues, messages, sessionKeys, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { generateTreeKey, sealBody, sealCard, wrapTreeKey } from "@exp/domain-contract/sealed-content"
import {
  openFileCard,
  openMessage,
  sealFile,
  sealFileCard,
  sealMessage,
  shownFiles,
  type SealedFile,
} from "@exp/domain-contract/sealed-file"

// #EXP-2969 (sealed-file.json) against the REAL migrated Postgres: files the
// sender encrypted go only with a message or an answer that is an envelope
// with files, never to an issue, another message or an app that did not ask
// for them; everything about readable files stays as it was.

process.env.BETTER_AUTH_SECRET ||= `sealed-files-test-secret-0123456789abcdef`

const signedIn = vi.hoisted(() => ({ id: `` }))
vi.mock(`@/lib/auth`, () => ({ auth: {} }))
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/auth/resolve-bearer`, async (original) => ({
  ...(await original<object>()),
  resolveSession: async () => ({ user: { id: signedIn.id } }),
  resolveSessionOrSpace: async () => ({ session: { user: { id: signedIn.id } }, space: null }),
}))
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))
vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionAsk: async () => {},
  notifySessionBlocked: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))
const storage = vi.hoisted(() => ({ objects: new Map<string, { body: Uint8Array; contentType: string }>(), copies: 0 }))
vi.mock(`@/lib/storage`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/storage")>()),
  uploadObject: async (o: { key: string; body: Uint8Array; contentType: string }) => void storage.objects.set(o.key, o),
  getObject: async (key: string) => ({ Body: storage.objects.get(key)!.body }),
  toResponseBody: async (body: Uint8Array) => body,
  copyObject: async () => void storage.copies++,
  deleteObject: async (key: string) => void storage.objects.delete(key),
}))

const ready = await probeRealDb(`
  SELECT (
    EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'attachments' AND column_name = 'sealed')
    AND EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors')
  ) AS ok
`)
if (!ready.ok) console.info(`[sealed-files.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
const { attachmentsRouter } = await import(`@/lib/trpc/attachments`)
const { issuesRouter } = await import(`@/lib/trpc/issues`)
const { stampAnsweredCard } = await import(`@/lib/sessions/answer`)
const { postShowCard, buildSealedShowCard } = await import(`@/lib/sessions/plan`)
const { composeSessionBrief } = await import(`@/lib/sessions/brief`)
const { forwardMessageFiles } = await import(`@/lib/sessions/forward-attachments`)
const { reclaimOrphanSessionAttachmentsInTx } = await import(`@/lib/session-attachment-sweep`)
const { handleTeamSessionAttachmentUpload } = await import(`@/lib/storage/session-attachment-upload`)
const { loadLooseAttachment } = await import(`@/lib/emcp/handlers/attachments-loose`)
const { Route } = await import(`@/routes/api/attachments/$attachmentId`)
type Get = (args: { params: { attachmentId: string }; request: Request }) => Promise<Response>
const get = (Route as unknown as { options: { server: { handlers: { GET: Get } } } }).options.server.handlers.GET

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `sealed-files-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@sealed-files.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

const ctx = (userId: string) =>
  ({ session: { user: { id: userId } }, db, request: new Request(`http://x.test/api/trpc`) }) as never

async function world() {
  const [owner, mate] = [await user(), await user()]
  const [team] = await db.insert(teams).values({ name: `Sealed`, slug: `sealed-files-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values([
    { teamId, userId: owner, role: `owner` },
    { teamId, userId: mate, role: `member` },
  ])
  const [board] = await db.insert(boards).values({ teamId, name: `Core`, slug: `core-${id8()}`, prefix: `SF` }).returning({ id: boards.id })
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
  const rootId = (await sendSession({ userId: owner, input: { teamId, deviceId, text: sealBody(tree.publicKey, 1, `root`), seal } })).sessionId
  const plainRoot = (await sendSession({ userId: owner, input: { teamId, deviceId, text: `plain` } })).sessionId

  /** An upload as an app makes it: `fields` = what it sends beside the file. */
  const upload = async (file: File, fields: Record<string, string> = {}, uploaderId = owner) => {
    signedIn.id = uploaderId
    const form = new FormData()
    form.set(`file`, file)
    for (const [key, value] of Object.entries(fields)) form.set(key, value)
    const response = await handleTeamSessionAttachmentUpload({
      params: { teamId },
      request: new Request(`http://x.test`, { method: `POST`, body: form }),
    })
    return (await response.json()) as Record<string, unknown> & { id: string }
  }
  const readable = async () => (await upload(new File([`%PDF-1`], `plan.pdf`, { type: `application/pdf` }))).id
  const sealed = async (text = `secret plan`, uploaderId = owner): Promise<SealedFile> => {
    const { sealed: bytes, ...rest } = sealFile(new TextEncoder().encode(text))
    const { id } = await upload(new File([bytes as BlobPart], `my name.pdf`, { type: `application/pdf` }), { sealed: `1` }, uploaderId)
    return { ...rest, attachmentId: id, name: `my name.pdf`, type: `application/pdf` }
  }
  const text = (files: SealedFile[], epoch = 1) => sealMessage(tree.publicKey, epoch, { rootId, sender: owner, text: `look`, files })
  const send = (input: Record<string, unknown>) => sendSession({ userId: owner, input: { sessionId: rootId, ...input } as never })
  const keys = new Map([[1, tree.secret]])
  return { owner, mate, teamId, deviceId, boardId: board!.id, tree, keys, seal, rootId, plainRoot, upload, readable, sealed, text, send }
}

const message = async (id: string) => (await db.select().from(messages).where(eq(messages.id, id)).limit(1))[0]!
const file = async (id: string) => (await db.select().from(attachments).where(eq(attachments.id, id)).limit(1))[0]!
const read = (id: string, query: string, userId: string) => {
  signedIn.id = userId
  return get({ params: { attachmentId: id }, request: new Request(`http://x.test/api/attachments/${id}${query}`) })
}

beforeEach(() => {
  storage.objects.clear()
  storage.copies = 0
})

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`uploading`, () => {
  it(`an encrypted file is stored under fixed names; neither its name, its type nor its content is kept`, async () => {
    const w = await world()
    const { sealed: bytes } = sealFile(new TextEncoder().encode(`secret plan`))
    const answer = await w.upload(new File([bytes as BlobPart], `my name.pdf`, { type: `application/pdf` }), { sealed: `1` })
    expect(answer).toEqual({
      id: answer.id,
      url: `/api/attachments/${answer.id}`,
      filename: `file`,
      contentType: `application/octet-stream`,
      sizeBytes: bytes.length,
      width: null,
      height: null,
      sealed: true,
    })
    const row = await file(answer.id)
    expect(row).toMatchObject({ sealed: true, filename: `file`, contentType: `application/octet-stream`, width: null, uploaderId: w.owner })
    expect(JSON.stringify([row, [...storage.objects.keys()]])).not.toMatch(/my name|pdf/)
    expect(storage.objects.get(row.storageKey)!.contentType).toBe(`application/octet-stream`)
    expect(Buffer.from(storage.objects.get(row.storageKey)!.body).includes(`secret plan`)).toBe(false)
  })

  it(`what is not an encrypted file is refused and stored nowhere`, async () => {
    const w = await world()
    const { sealed: bytes } = sealFile(new Uint8Array(100))
    for (const bad of [new TextEncoder().encode(`secret plan, long enough to be one of those`), bytes.slice(0, 40), new Uint8Array(0)]) {
      await expect(w.upload(new File([bad as BlobPart], `x`), { sealed: `1` })).rejects.toThrow(/^Not an encrypted file$/)
    }
    expect(storage.objects.size).toBe(0)
    expect(await db.select().from(attachments).where(eq(attachments.teamId, w.teamId))).toEqual([])
  })

  it(`an upload without the field, or with another value, is what it was: same answer, same row`, async () => {
    const w = await world()
    for (const fields of [{}, { sealed: `0` }, { sealed: `true` }] as Record<string, string>[]) {
      const answer = await w.upload(new File([`%PDF-1`], `my plan.pdf`, { type: `application/pdf` }), fields)
      expect(answer).toEqual({
        id: answer.id,
        url: `/api/attachments/${answer.id}`,
        filename: `my plan.pdf`,
        contentType: `application/pdf`,
        sizeBytes: 6,
        width: null,
        height: null,
      })
      expect(await file(answer.id)).toMatchObject({ sealed: false, filename: `my plan.pdf`, contentType: `application/pdf`, sizeBytes: 6 })
    }
    // Bytes that happen to be one, from an app that does not say so: any file.
    const { sealed: bytes } = sealFile(new Uint8Array(3))
    const answer = await w.upload(new File([bytes as BlobPart], `odd.bin`, { type: `application/x-odd` }))
    expect(await file(answer.id)).toMatchObject({ sealed: false, filename: `odd.bin`, contentType: `application/x-odd` })
  })
})

describe.skipIf(!ready.ok)(`sending`, () => {
  it(`a message with files takes them as they are and opens with them`, async () => {
    const w = await world()
    const files = [await w.sealed(`one`), await w.sealed(`two`)]
    const text = w.text(files)
    const m = await message((await w.send({ text, attachmentIds: files.map((f) => f.attachmentId) })).messageId!)
    expect(m.body).toBe(text)
    expect(m.attachmentIds).toEqual(files.map((f) => f.attachmentId))
    for (const f of files) expect(await file(f.attachmentId)).toMatchObject({ messageId: m.id, sealed: true })
    const opened = openMessage(m.body, { rootId: m.rootId!, authorKind: m.authorKind, authorId: m.authorId, authorSessionId: m.authorSessionId }, w.keys)
    expect(opened).toMatchObject({ status: `opened`, text: `look` })
    expect(shownFiles(opened.files!, m.attachmentIds).map((f) => [f.file.name, f.gone])).toEqual([[`my name.pdf`, false], [`my name.pdf`, false]])
    expect(storage.copies).toBe(0)
  })

  it(`the brief of a chat that starts with one names no line for an encrypted file`, async () => {
    const w = await world()
    const f = await w.sealed()
    const text = w.text([f])
    const child = await sendSession({ userId: w.owner, input: { parentId: w.rootId, text, attachmentIds: [f.attachmentId] } })
    const brief = JSON.stringify(await composeSessionBrief(child.sessionId))
    expect(brief).toContain(text)
    expect(brief).not.toContain(f.attachmentId)
    // A readable file of an encrypted text still is a line.
    const shown = await w.readable()
    const other = await sendSession({
      userId: w.owner,
      input: { parentId: w.rootId, text: sealBody(w.tree.publicKey, 1, `look`), attachmentIds: [shown] },
    })
    expect(JSON.stringify(await composeSessionBrief(other.sessionId))).toContain(`[plan.pdf](/api/attachments/${shown})`)
  })

  it(`refuses every mix of envelope and files, and stores nothing`, async () => {
    const w = await world()
    const [mine, sent, theirs] = [await w.sealed(), await w.sealed(), await w.sealed(`x`, w.mate)]
    await w.send({ text: w.text([sent]), attachmentIds: [sent.attachmentId] })
    const plain = await w.readable()
    const before = await db.$count(messages, eq(messages.teamId, w.teamId))
    const v1 = sealBody(w.tree.publicKey, 1, `look`)
    const cases: Array<[string, Record<string, unknown>, RegExp]> = [
      [`files named nowhere`, { text: w.text([mine]) }, /names them in attachmentIds/],
      [`a readable file`, { text: w.text([mine]), attachmentIds: [plain] }, /encrypted files you uploaded/],
      [`one of each`, { text: w.text([mine]), attachmentIds: [mine.attachmentId, plain] }, /encrypted files you uploaded/],
      [`a file of another message`, { text: w.text([sent]), attachmentIds: [sent.attachmentId] }, /encrypted files you uploaded/],
      [`a mate's file`, { text: w.text([theirs]), attachmentIds: [theirs.attachmentId] }, /encrypted files you uploaded/],
      [`no such file`, { text: w.text([mine]), attachmentIds: [crypto.randomUUID()] }, /encrypted files you uploaded/],
      [`an epoch to come`, { text: w.text([mine], 2), attachmentIds: [mine.attachmentId] }, /at epoch 1/],
      [`a broken envelope`, { text: `exp-sealed:v2:1:AAAA`, attachmentIds: [mine.attachmentId] }, /Invalid encrypted text/],
      [`an envelope without files`, { text: v1, attachmentIds: [mine.attachmentId] }, /uploaded to this team/],
      [`plain text`, { sessionId: w.plainRoot, text: `look`, attachmentIds: [mine.attachmentId] }, /uploaded to this team/],
      [`a sent one, without files`, { text: v1, attachmentIds: [sent.attachmentId] }, /This file is encrypted/],
      [`a chat with no key`, { sessionId: w.plainRoot, text: w.text([mine]), attachmentIds: [mine.attachmentId] }, /no key/],
    ]
    for (const [name, input, refusal] of cases) await expect(w.send(input), name).rejects.toThrow(refusal)
    expect(await db.$count(messages, eq(messages.teamId, w.teamId))).toBe(before)
    for (const id of [mine.attachmentId, theirs.attachmentId, plain]) expect((await file(id)).messageId).toBeNull()
    expect(storage.copies).toBe(0)
    // None of it spoiled the file.
    await w.send({ text: w.text([mine]), attachmentIds: [mine.attachmentId] })
  })

  it(`never opens a chat: not a new one, an agent's, an app's or a design system's; a sub-session may`, async () => {
    const w = await world()
    const f = await w.sealed()
    const [agent] = await db
      .insert(agents)
      .values({ teamId: w.teamId, ownerId: w.owner, name: `Bot`, defaults: { deviceId: w.deviceId } } as never)
      .returning({ id: agents.id })
    const [app] = await db
      .insert(apps)
      .values({ teamId: w.teamId, creatorId: w.owner, name: `App`, slug: `app-${id8()}` } as never)
      .returning({ id: apps.id })
    const [system] = await db
      .insert(designSystems)
      .values({ teamId: w.teamId, name: `Look`, slug: `look-${id8()}` } as never)
      .returning({ id: designSystems.id })
    const count = async () => [
      await db.$count(sessions, eq(sessions.teamId, w.teamId)),
      await db.$count(messages, eq(messages.teamId, w.teamId)),
      await db.$count(sessionKeys, eq(sessionKeys.installId, w.seal.installId)),
    ]
    const before = await count()
    const targets = [{ teamId: w.teamId }, { agentId: agent!.id }, { appId: app!.id }, { designSystemId: system!.id }]
    const start = (target: object, text: string, attachmentIds?: string[]) =>
      sendSession({ userId: w.owner, input: { ...target, deviceId: w.deviceId, text, seal: w.seal, attachmentIds } as never })
    for (const target of targets) {
      await expect(start(target, w.text([f]), [f.attachmentId]), JSON.stringify(target)).rejects.toThrow(/^A new chat can't start/)
    }
    expect(await count()).toEqual(before)
    expect((await file(f.attachmentId)).messageId).toBeNull()
    // Each opens with an encrypted text as before, and takes files from then on.
    for (const target of targets) {
      const { sessionId } = await start(target, sealBody(w.tree.publicKey, 1, `hello`))
      const next = await w.sealed()
      const text = sealMessage(w.tree.publicKey, 1, { rootId: sessionId, sender: w.owner, text: `look`, files: [next] })
      const sent = await sendSession({ userId: w.owner, input: { sessionId, text, attachmentIds: [next.attachmentId] } })
      expect((await file(next.attachmentId)).messageId).toBe(sent.messageId)
    }
    await sendSession({ userId: w.owner, input: { parentId: w.rootId, text: w.text([f]), attachmentIds: [f.attachmentId] } })
  })

  it(`an unsent encrypted file is swept like any other, and its sender is told`, async () => {
    const w = await world()
    const f = await w.sealed()
    await db.update(attachments).set({ createdAt: new Date(0) }).where(eq(attachments.id, f.attachmentId))
    await db.transaction((tx) => reclaimOrphanSessionAttachmentsInTx(tx, new Date(1)))
    expect(await file(f.attachmentId)).toBeUndefined()
    await expect(w.send({ text: w.text([f]), attachmentIds: [f.attachmentId] })).rejects.toThrow(/^An attached file is no longer available/)
  })
})

describe.skipIf(!ready.ok)(`never on an issue`, () => {
  it(`not by creating one, not by forwarding, not by a write past the code`, async () => {
    const w = await world()
    const [unsent, sent] = [await w.sealed(), await w.sealed()]
    await w.send({ text: w.text([sent]), attachmentIds: [sent.attachmentId] })
    const issuesOf = issuesRouter.createCaller(ctx(w.owner))
    for (const f of [unsent, sent]) {
      await expect(issuesOf.create({ boardId: w.boardId, title: `x`, attachmentIds: [f.attachmentId] })).rejects.toThrow(/not sent yet/)
    }
    const [issue] = await db
      .insert(issues)
      .values({ boardId: w.boardId, teamId: w.teamId, title: `Bug`, creatorId: w.owner })
      .returning({ id: issues.id })
    await expect(
      db.transaction((tx) =>
        forwardMessageFiles(tx, {
          ids: [sent.attachmentId],
          teamId: w.teamId,
          readerIds: [w.owner],
          uploaderId: w.owner,
          owner: { kind: `issue`, issueId: issue!.id },
        })
      )
    ).rejects.toThrow(/This file is encrypted/)
    await expect(db.update(attachments).set({ issueId: issue!.id }).where(eq(attachments.id, unsent.attachmentId))).rejects.toMatchObject({
      cause: { constraint: `attachments_sealed_check` },
    })
    expect(storage.copies).toBe(0)
  })
})

describe.skipIf(!ready.ok)(`answering a card`, () => {
  const ask = async (w: Awaited<ReturnType<typeof world>>) => {
    const card = buildSealedShowCard(sealCard(w.tree.publicKey, 1, { kind: `question`, question: `Which?` }))
    return (await postShowCard({ userId: w.owner, sessionId: w.rootId, card, replace: false, sealed: {} })).messageId
  }
  const answered = (w: Awaited<ReturnType<typeof world>>, files: SealedFile[], epoch = 1) =>
    sealFileCard(w.tree.publicKey, epoch, w.rootId, { kind: `question`, question: `Which?`, answer: `This` }, files) as { kind: string; sealed: string }

  it(`an answer with files takes them, lists them on the message and opens with them`, async () => {
    const w = await world()
    const messageId = await ask(w)
    // More than a readable answer may carry: the server can't tell a picture from a file.
    const files = await Promise.all(Array.from({ length: 9 }, (_, i) => w.sealed(`${i}`)))
    const ids = files.map((f) => f.attachmentId)
    await sessionsRouter.createCaller(ctx(w.owner)).answer({ messageId, sealedCard: answered(w, files), attachmentIds: ids })
    const m = await message(messageId)
    expect(m.attachmentIds).toEqual(ids)
    expect(m.card).not.toHaveProperty(`answerAttachments`)
    const opened = openFileCard(m.card as never, { rootId: w.rootId }, w.keys)
    expect(opened).toMatchObject({ status: `opened`, card: { answer: `This` } })
    expect(shownFiles(opened.files!, m.attachmentIds).every((f) => !f.gone)).toBe(true)
  })

  it(`an answer that comes second is refused and its files stay unsent`, async () => {
    const w = await world()
    const messageId = await ask(w)
    const f = await w.sealed()
    await sessionsRouter.createCaller(ctx(w.owner)).answer({ messageId, dismissed: true })
    const before = await message(messageId)
    // Past the first look at the card: both answers saw it open.
    await expect(
      stampAnsweredCard(db, messageId, w.rootId, answered(w, [f]) as never, w.owner, {
        ids: [f.attachmentId],
        teamId: w.teamId,
        uploaderIds: [w.owner],
      })
    ).rejects.toThrow(/^Already answered$/)
    expect(await message(messageId)).toEqual(before)
    expect((await file(f.attachmentId)).messageId).toBeNull()
    await w.send({ text: w.text([f]), attachmentIds: [f.attachmentId] })
  })

  it(`refuses an answer that names none, a readable file or an epoch to come; nothing is taken`, async () => {
    const w = await world()
    const messageId = await ask(w)
    const f = await w.sealed()
    const plain = await w.readable()
    const answer = (input: Record<string, unknown>) => sessionsRouter.createCaller(ctx(w.owner)).answer({ messageId, ...input } as never)
    await expect(answer({ sealedCard: answered(w, [f]) })).rejects.toThrow(/names them in attachmentIds/)
    await expect(answer({ sealedCard: answered(w, [f]), attachmentIds: [plain] })).rejects.toThrow(/encrypted files you uploaded/)
    await expect(answer({ sealedCard: answered(w, [f], 2), attachmentIds: [f.attachmentId] })).rejects.toThrow(/at epoch 1/)
    const v1 = sealCard(w.tree.publicKey, 1, { kind: `question`, answer: `This` })
    await expect(answer({ sealedCard: v1, attachmentIds: [f.attachmentId] })).rejects.toThrow(/uploaded to this team/)
    expect(await message(messageId)).toMatchObject({ answeredAt: null, attachmentIds: null })
    expect((await file(f.attachmentId)).messageId).toBeNull()
    // The one an older app sends still works, with a readable file.
    await answer({ sealedCard: v1, attachmentIds: [plain] })
    expect(await message(messageId)).toMatchObject({ attachmentIds: null, card: { answerAttachments: [{ id: plain, name: `plan.pdf`, image: false }] } })
  })

  it(`a card that has files is never written again without them; a dismiss keeps it`, async () => {
    const w = await world()
    const messageId = await ask(w)
    const f = await w.sealed()
    await db.update(messages).set({ card: answered(w, [f]) as never }).where(eq(messages.id, messageId))
    const as = sessionsRouter.createCaller(ctx(w.owner))
    await expect(as.answer({ messageId, sealedCard: sealCard(w.tree.publicKey, 1, { kind: `question`, answer: `x` }) as never })).rejects.toThrow(
      /has encrypted files/
    )
    const { sealed } = (await message(messageId)).card as unknown as { sealed: string }
    await as.answer({ messageId, dismissed: true })
    expect((await message(messageId)).card).toMatchObject({ sealed })
  })
})

describe.skipIf(!ready.ok)(`reading`, () => {
  it(`only an app that asks for encrypted files gets the bytes, always as a download`, async () => {
    const w = await world()
    const f = await w.sealed()
    await w.send({ text: w.text([f]), attachmentIds: [f.attachmentId] })
    for (const query of [``, `?download=1`, `?sealed=0`]) {
      const refused = await read(f.attachmentId, query, w.owner)
      expect([refused.status, await refused.json()]).toEqual([412, { error: `This file is encrypted. Update Exponential to open it.` }])
    }
    const response = await read(f.attachmentId, `?sealed=1`, w.owner)
    expect(response.status).toBe(200)
    expect(response.headers.get(`content-disposition`)).toMatch(/^attachment/)
    expect(response.headers.get(`content-type`)).toBe(`application/octet-stream`)
    expect(new Uint8Array(await response.arrayBuffer())).toEqual(storage.objects.get((await file(f.attachmentId)).storageKey)!.body)
  })

  it(`a readable file is served as before, whatever the request says`, async () => {
    const w = await world()
    const id = await w.readable()
    const before = await read(id, ``, w.mate)
    const asked = await read(id, `?sealed=1`, w.mate)
    for (const response of [before, asked]) {
      expect(response.status).toBe(200)
      expect(await response.text()).toBe(`%PDF-1`)
    }
    expect([...asked.headers]).toEqual([...before.headers])
  })

  it(`an unsent one is its uploader's alone; a private chat's its starter's; both look like no file`, async () => {
    const w = await world()
    const [unsent, sent] = [await w.sealed(), await w.sealed()]
    const { messageId } = await w.send({ text: w.text([sent]), attachmentIds: [sent.attachmentId] })
    await db.execute(sql`UPDATE sessions SET shared = false WHERE id = ${w.rootId}`)
    await db.update(messages).set({ shared: false }).where(eq(messages.id, messageId!))
    for (const f of [unsent, sent]) {
      expect((await read(f.attachmentId, `?sealed=1`, w.owner)).status).toBe(200)
      expect((await read(f.attachmentId, `?sealed=1`, w.mate)).status).toBe(404)
      expect((await read(f.attachmentId, ``, w.mate)).status).toBe(404)
    }
    const [mine, theirs] = [attachmentsRouter.createCaller(ctx(w.owner)), attachmentsRouter.createCaller(ctx(w.mate))]
    const found = await mine.sealedMessage({ id: sent.attachmentId })
    expect(found).toMatchObject({ messageId, sessionId: w.rootId, rootId: w.rootId, authorKind: `user`, authorId: w.owner, authorSessionId: null, attachmentIds: [sent.attachmentId] })
    expect(openMessage(found.body, { ...found, rootId: found.rootId! }, w.keys).files![0]!.name).toBe(`my name.pdf`)
    const other = await w.readable()
    const refused = await Promise.all(
      [
        theirs.sealedMessage({ id: sent.attachmentId }),
        mine.sealedMessage({ id: unsent.attachmentId }),
        mine.sealedMessage({ id: other }),
        mine.sealedMessage({ id: crypto.randomUUID() }),
      ].map((call) => call.catch((error: Error & { code: string }) => [error.code, error.message]))
    )
    expect(refused).toEqual(refused.map(() => [`NOT_FOUND`, `Attachment not found`]))
  })

  it(`an agent gets no link to an unsent one, and is not told it is there unless it is its own`, async () => {
    const w = await world()
    const f = await w.sealed()
    const as = (userId: string) =>
      loadLooseAttachment({ id: f.attachmentId, userId, access: { full: true } as never, caller: async () => null })
    expect(await as(w.owner)).toMatchObject({ sealed: true })
    expect(await as(w.mate)).toBeNull()
  })

  it(`deleting: the uploader an unsent one, nobody a sent one`, async () => {
    const w = await world()
    const [unsent, sent] = [await w.sealed(), await w.sealed()]
    await w.send({ text: w.text([sent]), attachmentIds: [sent.attachmentId] })
    const [mine, theirs] = [attachmentsRouter.createCaller(ctx(w.owner)), attachmentsRouter.createCaller(ctx(w.mate))]
    await expect(theirs.delete({ id: unsent.attachmentId })).rejects.toThrow(/not found/)
    for (const as of [mine, theirs]) await expect(as.delete({ id: sent.attachmentId })).rejects.toThrow(/not found/)
    await mine.delete({ id: unsent.attachmentId })
    expect([await file(unsent.attachmentId), (await file(sent.attachmentId)).sealed]).toEqual([undefined, true])
  })
})
