// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, apps, attachments, boards, composerDrafts, designSystems, devices, goneUploads, installs, issues, messages, sessionKeys, sessions, teamMembers, teams } from "@/db/schema"
import { sessionsSendInputSchema } from "@exp/db-schema/domain"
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
const storage = vi.hoisted(() => ({ objects: new Map<string, { body: Uint8Array; contentType: string }>(), copies: 0, failCopies: false }))
vi.mock(`@/lib/storage`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/storage")>()),
  uploadObject: async (o: { key: string; body: Uint8Array; contentType: string }) => void storage.objects.set(o.key, o),
  getObject: async (key: string) => ({ Body: storage.objects.get(key)!.body }),
  toResponseBody: async (body: Uint8Array) => body,
  copyObject: async (from: string, to: string) => {
    storage.copies++
    if (storage.failCopies) throw new Error(`storage down`)
    storage.objects.set(to, storage.objects.get(from)!)
  },
  deleteObject: async (key: string) => void storage.objects.delete(key),
}))

const ready = await probeRealDb(`
  SELECT (
    EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'attachments' AND column_name = 'removing_at')
    AND EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors')
  ) AS ok
`)
if (!ready.ok) console.info(`[sealed-files.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
const { attachmentsRouter } = await import(`@/lib/trpc/attachments`)
const { claimUploadsAsIssueFilesInTx, issuesRouter } = await import(`@/lib/trpc/issues`)
const { copyChatIntoCall } = await import(`@/lib/sessions/call-chat`)
const { isFileBody } = await import(`@/lib/sessions/sealed`)
const { stampAnsweredCard } = await import(`@/lib/sessions/answer`)
const { claimCardAttachments, postShowCard, buildSealedShowCard } = await import(`@/lib/sessions/plan`)
const { composeSessionBrief } = await import(`@/lib/sessions/brief`)
const { copySealedFiles, forwardMessageFiles } = await import(`@/lib/sessions/forward-attachments`)
const { reclaimOrphanSessionAttachmentsInTx } = await import(`@/lib/session-attachment-sweep`)
const { handleTeamSessionAttachmentUpload } = await import(`@/lib/storage/session-attachment-upload`)
const { loadLooseAttachment } = await import(`@/lib/emcp/handlers/attachments-loose`)
const { removeReplacedUploads, REPLACED_UPLOAD_GRACE_MS } = await import(`@/lib/replaced-uploads`)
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
  const send = (input: Record<string, unknown>) => sendSession({
      userId: owner,
      input: { sessionId: rootId, ...(isFileBody(input.text as string) ? { rootId: input.sessionId ?? rootId } : {}), ...input } as never,
    })
  const keys = new Map([[1, tree.secret]])
  return { owner, mate, teamId, deviceId, boardId: board!.id, tree, keys, seal, rootId, plainRoot, upload, readable, sealed, text, send }
}

/** Every way to start a chat. */
async function starts(w: { teamId: string; owner: string; deviceId: string }): Promise<Record<string, string>[]> {
  const base = { teamId: w.teamId, name: `Look` }
  const { deviceId } = w
  const [agent] = await db.insert(agents).values({ ...base, ownerId: w.owner, defaults: { deviceId } } as never).returning({ id: agents.id })
  const [app] = await db.insert(apps).values({ ...base, creatorId: w.owner, slug: `app-${id8()}` } as never).returning({ id: apps.id })
  const [system] = await db.insert(designSystems).values({ ...base, slug: `look-${id8()}` } as never).returning({ id: designSystems.id })
  return [{ teamId: w.teamId, deviceId }, { agentId: agent!.id }, { appId: app!.id, deviceId }, { designSystemId: system!.id, deviceId }]
}

const opening = (w: Awaited<ReturnType<typeof world>>, rootId: string, files: SealedFile[]) => ({
  rootId,
  seal: w.seal,
  text: sealMessage(w.tree.publicKey, 1, { rootId, sender: w.owner, text: `look`, files }),
  attachmentIds: files.map((f) => f.attachmentId),
})

const message = async (id: string) => (await db.select().from(messages).where(eq(messages.id, id)).limit(1))[0]!
const file = async (id: string) => (await db.select().from(attachments).where(eq(attachments.id, id)).limit(1))[0]!
const read = (id: string, query: string, userId: string) => {
  signedIn.id = userId
  return get({ params: { attachmentId: id }, request: new Request(`http://x.test/api/attachments/${id}${query}`) })
}

beforeEach(() => {
  storage.objects.clear()
  storage.copies = 0
  storage.failCopies = false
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
    const child = await sendSession({ userId: w.owner, input: { parentId: w.rootId, rootId: w.rootId, text, attachmentIds: [f.attachmentId] } })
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

  it(`a call that starts later gets the message as its sender's, files and all; others as before`, async () => {
    const w = await world()
    const f = await w.sealed()
    const readUpTo = new Date(Date.now() - 60_000).toISOString()
    const [call] = await db
      .insert(sessions)
      .values({
        teamId: w.teamId,
        parentId: w.rootId,
        rootId: w.rootId,
        depth: 1,
        userId: w.owner,
        deviceId: w.deviceId,
        status: `idle`,
        voiceCall: { readUpTo, startedAt: readUpTo, endedAt: null },
      } as never)
      .returning()
    const { messageId } = await w.send({ text: w.text([f]), attachmentIds: [f.attachmentId] })
    await w.send({ text: sealBody(w.tree.publicKey, 1, `no files`) })
    await db.transaction((tx) => copyChatIntoCall(tx, call!))
    const copies = await db.select().from(messages).where(eq(messages.sessionId, call!.id))
    const copy = copies.find((row) => row.originMessageId === messageId)!
    expect(copy).toMatchObject({ authorKind: `user`, authorId: w.owner, authorSessionId: w.rootId, consumedAt: null, attachmentIds: [f.attachmentId] })
    const opened = openMessage(copy.body, { ...copy, rootId: copy.rootId! }, w.keys)
    expect(shownFiles(opened.files!, copy.attachmentIds)).toMatchObject([{ gone: false }])
    // The file stays the first message's.
    expect((await file(f.attachmentId)).messageId).toBe(messageId)
    const others = copies.filter((row) => row !== copy)
    expect(others.length).toBeGreaterThan(0)
    for (const row of others) expect(row).toMatchObject({ authorKind: `agent`, authorId: null, authorSessionId: w.rootId, attachmentIds: null })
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

  it(`opens a new chat, an agent's, an app's or a design system's under the id the envelope names`, async () => {
    const w = await world()
    const targets = await starts(w)
    for (const target of targets) {
      const f = await w.sealed()
      const rootId = crypto.randomUUID()
      const input = { ...target, ...opening(w, rootId, [f]) }
      const key = crypto.randomUUID()
      const sent = await sendSession({ userId: w.owner, clientMessageId: key, input: input as never })
      expect(sent.sessionId, JSON.stringify(target)).toBe(rootId)
      const m = await message(sent.messageId!)
      expect(openMessage(m.body, { ...m, rootId: m.rootId! }, w.keys)).toMatchObject({ status: `opened`, text: `look` })
      expect((await file(f.attachmentId)).messageId).toBe(m.id)
      // The answer got lost: the same start again is the same chat.
      const again = await sendSession({ userId: w.owner, clientMessageId: key, input: input as never })
      expect([again.sessionId, again.messageId]).toEqual([rootId, m.id])
      expect(await db.$count(messages, eq(messages.rootId, rootId))).toBe(1)
    }
    // A sub-session names its root.
    const f = await w.sealed()
    await sendSession({ userId: w.owner, input: { parentId: w.rootId, rootId: w.rootId, text: w.text([f]), attachmentIds: [f.attachmentId] } })
  })

  it(`refuses a taken id and a chat the envelope does not name; nothing is stored`, async () => {
    const w = await world()
    const targets = await starts(w)
    const f = await w.sealed()
    const count = async () => [
      await db.$count(sessions, eq(sessions.teamId, w.teamId)),
      await db.$count(messages, eq(messages.teamId, w.teamId)),
      await db.$count(sessionKeys, eq(sessionKeys.installId, w.seal.installId)),
    ]
    const start = (input: object) => sendSession({ userId: w.owner, input: input as never })
    let before = await count()
    for (const target of targets) {
      await expect(start({ ...target, ...opening(w, w.rootId, [f]) }), JSON.stringify(target)).rejects.toThrow(/^The id of the new chat is already in use: pick a new one$/)
    }
    expect(await count()).toEqual(before)
    // Each was started elsewhere meanwhile: the envelope names the one that never came to be.
    const elsewhere: string[] = []
    for (const target of targets) elsewhere.push((await start({ ...target, text: sealBody(w.tree.publicKey, 1, `hello`), seal: w.seal })).sessionId)
    before = await count()
    for (const target of targets.slice(1)) {
      const { seal: _seal, ...input } = opening(w, crypto.randomUUID(), [f])
      await expect(start({ ...target, ...input }), JSON.stringify(target)).rejects.toThrow(/^This chat has changed/)
    }
    for (const place of [{ sessionId: elsewhere[0] }, { parentId: elsewhere[0] }]) {
      await expect(start({ ...place, rootId: w.rootId, text: w.text([f]), attachmentIds: [f.attachmentId] })).rejects.toThrow(/^This chat has changed/)
    }
    expect(await count()).toEqual(before)
    expect((await file(f.attachmentId)).messageId).toBeNull()
  })

  it(`the id goes with an encrypted message with files, always, and with nothing else`, () => {
    const id = crypto.randomUUID()
    const v2 = `exp-sealed:v2:1:${`A`.repeat(80)}`
    const ok = (input: object) => sessionsSendInputSchema.safeParse({ sessionId: id, ...input }).success
    expect([ok({ text: v2, rootId: id }), ok({ text: v2 }), ok({ text: `hi`, rootId: id }), ok({ text: `hi` })]).toEqual([true, false, false, true])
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

describe.skipIf(!ready.ok)(`passing a sealed file on`, () => {
  const sentFile = async (w: Awaited<ReturnType<typeof world>>) => {
    const f = await w.sealed()
    await w.send({ text: w.text([f]), attachmentIds: [f.attachmentId] })
    return f
  }
  const copyOf = (f: SealedFile): SealedFile => ({ ...f, attachmentId: crypto.randomUUID() })

  it(`copies it under the id the sender picked, beside a new one; the source stays`, async () => {
    const w = await world()
    const [source, fresh] = [await sentFile(w), await w.sealed(`new`)]
    const copy = copyOf(source)
    const ids = [copy.attachmentId, fresh.attachmentId]
    const { messageId } = await w.send({
      text: w.text([copy, fresh]),
      attachmentIds: ids,
      sealedCopies: [{ from: source.attachmentId, to: copy.attachmentId }],
    })
    expect((await message(messageId!)).attachmentIds).toEqual(ids)
    const [from, to] = [await file(source.attachmentId), await file(copy.attachmentId)]
    expect(to).toMatchObject({ messageId, sealed: true, filename: `file`, sizeBytes: from.sizeBytes, uploaderId: w.owner })
    expect(from.messageId).not.toBe(messageId)
    expect(to.storageKey).not.toBe(from.storageKey)
    expect(storage.objects.get(to.storageKey)).toEqual(storage.objects.get(from.storageKey))
  })

  it(`an id that is taken, a file they can't read and one that is not sealed are refused; nothing is stored`, async () => {
    const w = await world()
    const source = await sentFile(w)
    const [unsent, mates] = [await w.sealed(), await w.sealed(`x`, w.mate)]
    const plain = await w.readable()
    await sendSession({ userId: w.owner, input: { sessionId: w.plainRoot, text: `look`, attachmentIds: [plain] } })
    const objects = new Map(storage.objects)
    const send = (from: string, to: string) =>
      w.send({ text: w.text([{ ...source, attachmentId: to }]), attachmentIds: [to], sealedCopies: [{ from, to }] })
    for (const taken of [source.attachmentId, unsent.attachmentId, mates.attachmentId, plain]) {
      await expect(send(source.attachmentId, taken)).rejects.toThrow(/already in use/)
    }
    // Readable, or on no message, or unknown.
    for (const from of [plain, unsent.attachmentId, mates.attachmentId, crypto.randomUUID()]) {
      await expect(send(from, crypto.randomUUID())).rejects.toThrow(/encrypted files you uploaded/)
    }
    // A good copy beside a file that can't be claimed: the storage never sees it.
    const good = crypto.randomUUID()
    await expect(
      w.send({
        text: w.text([{ ...source, attachmentId: good }, mates]),
        attachmentIds: [good, mates.attachmentId],
        sealedCopies: [{ from: source.attachmentId, to: good }],
      })
    ).rejects.toThrow(/encrypted files you uploaded/)
    expect(storage.copies).toBe(0)
    // The storage fails: no row, no message.
    storage.failCopies = true
    const to = crypto.randomUUID()
    await expect(send(source.attachmentId, to)).rejects.toThrow(/storage down/)
    expect(await file(to)).toBeUndefined()
    expect(storage.objects).toEqual(objects)
  })

  it(`a private message's file is not passed on by someone else`, async () => {
    const w = await world()
    const source = await sentFile(w)
    const { messageId } = await file(source.attachmentId)
    await db.update(messages).set({ shared: false }).where(eq(messages.id, messageId!))
    const to = crypto.randomUUID()
    await expect(
      db.transaction((tx) => copySealedFiles(tx, { copies: [{ from: source.attachmentId, to }], messageId: messageId!, teamId: w.teamId, readerIds: [w.mate] }))
    ).rejects.toThrow(/encrypted files you uploaded/)
  })

  it(`a retry, also one at the same moment, gets the first message and copies nothing twice`, async () => {
    const w = await world()
    const source = await sentFile(w)
    const fresh = await w.sealed(`new`)
    const copy = copyOf(source)
    const input = {
      sessionId: w.rootId,
      rootId: w.rootId,
      text: w.text([copy, fresh]),
      attachmentIds: [copy.attachmentId, fresh.attachmentId],
      sealedCopies: [{ from: source.attachmentId, to: copy.attachmentId }],
      clientMessageId: crypto.randomUUID(),
    }
    const as = sessionsRouter.createCaller(ctx(w.owner))
    const sent = await Promise.all([0, 1, 2].map(() => as.send(input)))
    const again = await as.send(input)
    expect(new Set([...sent, again].map((result) => result.messageId)).size).toBe(1)
    expect(storage.copies).toBe(1)
    // Another key is another message: its files are taken.
    await expect(as.send({ ...input, clientMessageId: crypto.randomUUID() })).rejects.toThrow(/encrypted files you uploaded/)
  })

  it(`only an envelope with files may name copies or replaced uploads, and only of its own files`, async () => {
    const w = await world()
    const f = await sentFile(w)
    const [from, to] = [f.attachmentId, crypto.randomUUID()]
    const as = sessionsRouter.createCaller(ctx(w.owner))
    for (const extra of [{ sealedCopies: [{ from, to }] }, { sealedFrom: [{ id: from, by: to }] }]) {
      await expect(as.send({ sessionId: w.rootId, text: sealBody(w.tree.publicKey, 1, `x`), attachmentIds: [to], ...extra })).rejects.toThrow(/go with an encrypted message/)
      await expect(as.send({ sessionId: w.rootId, rootId: w.rootId, text: w.text([f]), attachmentIds: [from], ...extra })).rejects.toThrow(/name files of attachmentIds/)
    }
  })
})

describe.skipIf(!ready.ok)(`removing the readable copy`, () => {
  const objects = {
    head: async (key: string) => (storage.objects.has(key) ? { sizeBytes: storage.objects.get(key)!.body.length } : null),
    remove: async (key: string) => void storage.objects.delete(key),
  }
  const quiet = () => vi.spyOn(console, `error`).mockImplementation(() => {})
  const pass = (hours: number, over = objects) => removeReplacedUploads(new Date(Date.now() + hours * 3_600_000), over)

  /** A readable upload of the New composer, sent sealed. */
  const replaced = async (w: Awaited<ReturnType<typeof world>>) => {
    const copy = await w.readable()
    const f = await w.sealed()
    const { messageId } = await w.send({ text: w.text([f]), attachmentIds: [f.attachmentId], sealedFrom: [{ id: copy, by: f.attachmentId }] })
    const { storageKey } = await file(copy)
    return { copy, storageKey, sealedId: f.attachmentId, messageId: messageId! }
  }
  const kept = async (r: { copy: string; storageKey: string }) => {
    expect((await file(r.copy)).removingAt).toBeNull()
    expect(storage.objects.has(r.storageKey)).toBe(true)
    expect(await db.select().from(goneUploads).where(eq(goneUploads.attachmentId, r.copy))).toEqual([])
  }

  it(`goes after a day, row and object, and a composer still open is told`, async () => {
    const w = await world()
    const r = await replaced(w)
    await pass(23)
    await kept(r)
    expect(await pass(25)).toBe(1)
    expect(await file(r.copy)).toBeUndefined()
    expect(storage.objects.has(r.storageKey)).toBe(false)
    // The sealed one is untouched, and still what the message has.
    const sealed = await file(r.sealedId)
    expect(sealed).toMatchObject({ messageId: r.messageId, sealed: true })
    expect(storage.objects.has(sealed.storageKey)).toBe(true)
    const { messageId } = await sendSession({ userId: w.owner, input: { sessionId: w.plainRoot, text: `look`, attachmentIds: [r.copy] } })
    expect((await message(messageId!)).body).toContain(`(1 attached file is no longer available.)`)
  })

  it(`stays while anything needs it`, async () => {
    const w = await world()
    const need: Record<string, (r: Awaited<ReturnType<typeof replaced>>) => Promise<unknown>> = {
      draft: (r) =>
        db.insert(composerDrafts).values({ userId: w.owner, teamId: w.teamId, key: `new:${id8()}`, state: { attachmentIds: [r.copy] } }),
      "draft text": (r) =>
        db.insert(composerDrafts).values({ userId: w.owner, teamId: w.teamId, key: `new:${id8()}`, text: `![a](/api/attachments/${r.copy})` }),
      issue: (r) => issuesRouter.createCaller(ctx(w.owner)).create({ boardId: w.boardId, title: `Bug`, attachmentIds: [r.copy] }),
      message: (r) => sendSession({ userId: w.owner, input: { sessionId: w.plainRoot, text: `look`, attachmentIds: [r.copy] } }),
      "team icon": (r) => db.update(teams).set({ iconUrl: `/api/attachments/${r.copy}` }).where(eq(teams.id, w.teamId)),
      "message gone": (r) => db.delete(messages).where(eq(messages.id, r.messageId)),
      "message taken back": (r) => db.update(attachments).set({ messageId: null }).where(eq(attachments.id, r.sealedId)),
      "sealed file gone": async (r) => storage.objects.delete((await file(r.sealedId)).storageKey),
      "sealed file cut": async (r) => {
        const { storageKey } = await file(r.sealedId)
        storage.objects.set(storageKey, { body: new Uint8Array(3), contentType: `` })
      },
    }
    const error = quiet()
    for (const [name, use] of Object.entries(need)) {
      const r = await replaced(w)
      await use(r)
      await pass(24 * 30)
      await expect(kept(r), name).resolves.toBeUndefined()
      // What stops one must not stop the next.
      if (name === `team icon`) await db.update(teams).set({ iconUrl: null }).where(eq(teams.id, w.teamId))
      await db.delete(attachments).where(eq(attachments.id, r.copy))
    }
    error.mockRestore()
  })

  it(`a message or a card that takes the copy after all clears the mark`, async () => {
    const w = await world()
    const [r, onCard] = [await replaced(w), await replaced(w)]
    const { messageId } = await sendSession({ userId: w.owner, input: { sessionId: w.plainRoot, text: `look`, attachmentIds: [r.copy] } })
    await db.transaction((tx) => claimCardAttachments(tx, { ids: [onCard.copy], messageId: messageId!, teamId: w.teamId, uploaderId: w.owner }))
    for (const id of [r.copy, onCard.copy]) expect(await file(id)).toMatchObject({ messageId, replacedBy: null, replacedAt: null })
    // Taken back later: an unsent upload like any other.
    await db.update(attachments).set({ messageId: null }).where(eq(attachments.id, r.copy))
    await pass(24 * 30)
    await kept(r)
  })

  it(`the storage does not answer: the file stays usable; it fails to delete: the row stays and is tried again`, async () => {
    const w = await world()
    const r = await replaced(w)
    const error = quiet()
    const down = async () => Promise.reject(new Error(`down`))
    expect(await pass(25, { ...objects, head: down })).toBe(0)
    await kept(r)
    expect(await pass(25, { ...objects, remove: down })).toBe(0)
    // Said to be deleted, and still there.
    expect(await pass(25, { ...objects, remove: async () => {} })).toBe(0)
    expect((await file(r.copy)).removingAt).not.toBeNull()
    expect(storage.objects.has(r.storageKey)).toBe(true)
    // Decided: no message, issue, reader or other sweep takes it now.
    expect((await read(r.copy, ``, w.owner)).status).toBe(404)
    await expect(claimUploadsAsIssueFilesInTx(db, { ids: [r.copy], issueId: crypto.randomUUID(), boardId: w.boardId, teamId: w.teamId, uploaderId: w.owner })).rejects.toThrow(/not sent yet/)
    await db.update(attachments).set({ createdAt: new Date(0) }).where(eq(attachments.id, r.copy))
    await db.transaction((tx) => reclaimOrphanSessionAttachmentsInTx(tx, new Date(1)))
    expect(await file(r.copy)).toBeDefined()
    expect(await pass(25)).toBe(1)
    expect(await file(r.copy)).toBeUndefined()
    error.mockRestore()
  })

  it(`an issue that takes the copy while the pass decides keeps it`, async () => {
    const w = await world()
    const r = await replaced(w)
    const [issue] = await db.insert(issues).values({ boardId: w.boardId, teamId: w.teamId, title: `Bug`, creatorId: w.owner }).returning({ id: issues.id })
    let done: Promise<number>
    await db.transaction(async (tx) => {
      await claimUploadsAsIssueFilesInTx(tx, { ids: [r.copy], issueId: issue!.id, boardId: w.boardId, teamId: w.teamId, uploaderId: w.owner })
      done = pass(25)
      // The pass is waiting for this row by now.
      await new Promise((resolve) => setTimeout(resolve, 400))
    })
    expect(await done!).toBe(0)
    await kept(r)
    expect((await file(r.copy)).issueId).toBe(issue!.id)
  })

  it(`only the sender's own unsent readable uploads are marked; the message goes out either way`, async () => {
    const w = await world()
    const f = await w.sealed()
    const used = await w.readable()
    await sendSession({ userId: w.owner, input: { sessionId: w.plainRoot, text: `look`, attachmentIds: [used] } })
    signedIn.id = w.mate
    const mates = (await w.upload(new File([`x`], `x.txt`, { type: `text/plain` }), {}, w.mate)).id
    const other = await w.sealed()
    const ids = [used, mates, other.attachmentId, crypto.randomUUID()]
    await w.send({ text: w.text([f]), attachmentIds: [f.attachmentId], sealedFrom: ids.map((id) => ({ id, by: f.attachmentId })) })
    for (const id of ids.slice(0, 3)) expect(await file(id)).toMatchObject({ replacedBy: null, replacedAt: null })
  })

  it(`nothing an app does today marks a copy: there is nothing to remove, however late`, async () => {
    const w = await world()
    const v1 = sealBody(w.tree.publicKey, 1, `look`)
    const files = await Promise.all(Array.from({ length: 5 }, () => w.readable()))
    const [unsent, sent, inSealed, onIssue, forwarded] = files as [string, string, string, string, string]
    await sendSession({ userId: w.owner, input: { sessionId: w.plainRoot, text: `look`, attachmentIds: [sent] } })
    await w.send({ text: v1, attachmentIds: [inSealed] })
    await issuesRouter.createCaller(ctx(w.owner)).create({ boardId: w.boardId, title: `Bug`, attachmentIds: [onIssue] })
    await w.send({ text: v1, attachmentIds: [forwarded] })
    await w.send({ text: v1, attachmentIds: [forwarded] })
    // Sealed files without the mark, too: the readable one stays.
    const f = await w.sealed()
    await w.send({ text: w.text([f]), attachmentIds: [f.attachmentId] })
    const all = () => db.select().from(attachments).where(eq(attachments.teamId, w.teamId)).orderBy(attachments.id)
    const [before, stored] = [await all(), new Map(storage.objects)]
    expect(before.length).toBeGreaterThan(6)
    expect(before.every((row) => !row.replacedAt && !row.replacedBy && !row.removingAt)).toBe(true)
    expect(await pass(24 * 365)).toBe(0)
    expect(await all()).toEqual(before)
    expect(storage.objects).toEqual(stored)
    expect(before.some((row) => row.id === unsent && !row.messageId)).toBe(true)
    expect(REPLACED_UPLOAD_GRACE_MS).toBe(86_400_000)
  })
})
