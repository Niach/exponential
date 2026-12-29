// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { attachments, devices, messages, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import type { McpUser } from "./server"
import { clampMcpAccessToTeam, FULL_ACCESS, type McpAccess } from "./scope"

// EXP-1516: an MCP caller sends an image to a session. `exponential_attachments
// {op: "upload"}` without issueId = a LOOSE upload (issue, draft, message and
// board NULL) in the caller's session's team, which `sessions_send
// {attachmentIds}` then claims onto its message: both tools through the noun
// router against the REAL migrated Postgres (the object store is stubbed).

const uploaded = vi.hoisted(() => [] as string[])
const objects = vi.hoisted(() => new Map<string, { body: Uint8Array; contentType: string }>())
vi.mock(`@/lib/storage`, () => ({
  uploadObject: async (input: { key: string; body: Uint8Array; contentType: string }) => {
    uploaded.push(input.key)
    objects.set(input.key, input)
  },
  deleteObject: async (key: string) => {
    objects.delete(key)
  },
  getObject: async (key: string) => {
    const object = objects.get(key)
    return object ? { Body: { transformToByteArray: async () => object.body } } : null
  },
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifySessionAsk: async () => {},
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: async () => {},
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
}))
vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))

const ready = await probeRealDb(`
  SELECT (
    EXISTS (SELECT 1 FROM information_schema.columns
      WHERE table_name = 'sessions' AND column_name = 'root_id')
    AND EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors')
  ) AS ok
`)
if (!ready.ok) console.info(`[attachments-loose.real-db] skipped: ${ready.reason}`)

const { registerNounTools } = await import(`./nouns`)
const { sendSession } = await import(`@/lib/sessions/send`)
const { endSession } = await import(`@/lib/sessions/lifecycle`)
const { handleSignedAttachmentUpload } = await import(`@/lib/storage/signed-attachment-upload-route`)

type ToolResult = { isError?: boolean; content: Array<{ type: string; text?: string }> }

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

// A 1×1 PNG: the paste path probes its pixels.
const PNG = `iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==`

async function user(): Promise<McpUser> {
  const id = `loose-mcp-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@loose.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return { id, email: `${id}@loose.test`, name: `Tester`, image: null, emailVerified: true, isAdmin: false } as unknown as McpUser
}

async function team(owner: McpUser): Promise<string> {
  const [row] = await db.insert(teams).values({ name: `Loose`, slug: `loose-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values({ teamId: row!.id, userId: owner.id, role: `owner` })
  return row!.id
}

/** One noun tool as this user sees it, optionally inside a session. */
function noun(u: McpUser, name: string, sessionId: string | null = null, access: McpAccess = FULL_ACCESS) {
  let handler: ((args: Record<string, unknown>, extra?: unknown) => Promise<ToolResult>) | undefined
  const server = {
    registerTool: (n: string, _def: unknown, h: typeof handler) => {
      if (n === name) handler = h
    },
  }
  registerNounTools(server as never, u, new Request(`https://x.test/api/mcp`), access, sessionId)
  return (args: Record<string, unknown>) => handler!(args, {})
}

const payload = (result: ToolResult) => {
  expect(result.isError, result.content[0]?.text).toBeFalsy()
  return JSON.parse(result.content[0]!.text!) as Record<string, unknown>
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) {
    await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  }
  if (made.users.length) {
    await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
  }
})

describe.skipIf(!ready.ok)(`loose MCP upload → sessions_send (real db)`, () => {
  it(`uploads without issueId into the session's team, and sessions_send claims it onto the message`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    // A second team: the session, not "the only team", picks where it lands.
    await team(owner)
    const deviceId = `dev-${id8()}`
    await db.insert(devices).values({ userId: owner.id, deviceId, label: `box`, kind: `server`, sharedTeamIds: [] })
    const root = await sendSession({ userId: owner.id, input: { teamId, deviceId, text: `start` } })

    const upload = payload(
      await noun(owner, `exponential_attachments`, root.sessionId)({
        op: `upload`,
        filename: `shot.png`,
        contentType: `image/png`,
        dataBase64: PNG,
      })
    )
    const id = upload.id as string
    expect(upload).toMatchObject({ url: `/api/attachments/${id}`, width: 1, height: 1 })
    const [row] = await db.select().from(attachments).where(eq(attachments.id, id))
    expect(row).toMatchObject({
      teamId,
      boardId: null,
      issueId: null,
      draftId: null,
      messageId: null,
      uploaderId: owner.id,
      storageKey: `session-attachments/pending/${teamId}/${id}-shot.png`,
    })
    expect(uploaded).toContain(row!.storageKey)

    const sent = payload(
      await noun(owner, `exponential_sessions_send`, root.sessionId)({
        sessionId: root.sessionId,
        text: `look`,
        attachmentIds: [id],
      })
    )
    const messageId = sent.messageId as string
    const [claimed] = await db.select({ messageId: attachments.messageId }).from(attachments).where(eq(attachments.id, id))
    expect(claimed!.messageId).toBe(messageId)
    const [message] = await db
      .select({ body: messages.body, attachmentIds: messages.attachmentIds })
      .from(messages)
      .where(eq(messages.id, messageId))
    expect(message!.attachmentIds).toEqual([id])
    expect(message!.body).toBe(`look\n\n![shot.png](/api/attachments/${id})`)
  })

  it(`without a session: the only team, else a clear refusal`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const upload = noun(owner, `exponential_attachments`)
    const args = { op: `upload`, filename: `shot.png`, contentType: `image/png`, dataBase64: PNG }
    const id = payload(await upload(args)).id as string
    const [row] = await db.select({ teamId: attachments.teamId }).from(attachments).where(eq(attachments.id, id))
    expect(row!.teamId).toBe(teamId)

    // Two teams and no session: ambiguous (membership is cached ~10 s per
    // user, hence a second user).
    const multi = await user()
    await team(multi)
    await team(multi)
    const refused = await noun(multi, `exponential_attachments`)(args)
    expect(refused.isError).toBe(true)
    expect(refused.content[0]!.text).toContain(`pass issueId, or upload from a session`)
  })
})

// #FEED-425: an uploaded file on no message yet is read by its uploader and by
// the sessions of the tree it came from, while the uploading child runs and
// after it ended; for anyone else it does not exist.
describe.skipIf(!ready.ok)(`reading a loose upload (real db)`, () => {
  const TEXT = `from the child`
  const file = { op: `upload`, filename: `report.txt`, contentType: `text/plain` }

  async function box(u: McpUser, sharedTeamIds: string[] = []): Promise<string> {
    const deviceId = `dev-${id8()}`
    await db.insert(devices).values({ userId: u.id, deviceId, label: `box`, kind: `server`, sharedTeamIds })
    return deviceId
  }

  async function member(teamId: string): Promise<McpUser> {
    const u = await user()
    await db.insert(teamMembers).values({ teamId, userId: u.id, role: `member` })
    return u
  }

  const start = async (u: McpUser, teamId: string, deviceId: string) =>
    (await sendSession({ userId: u.id, input: { teamId, deviceId, text: `start` } })).sessionId

  const child = async (u: McpUser, parentId: string, deviceId: string) =>
    (await sendSession({ userId: u.id, callerSessionId: parentId, input: { parentId, deviceId, text: `part` } })).sessionId

  const uploadInline = async (u: McpUser, sessionId: string | null) =>
    payload(await noun(u, `exponential_attachments`, sessionId)({ ...file, dataBase64: Buffer.from(TEXT).toString(`base64`) })).id as string

  /** The signed path: mint, PUT, finalize. */
  async function uploadSigned(u: McpUser, sessionId: string): Promise<string> {
    const upload = noun(u, `exponential_attachments`, sessionId)
    const minted = payload(await upload(file)) as { attachmentId: string; uploadUrl: string }
    const put = await handleSignedAttachmentUpload({
      params: { token: minted.uploadUrl.split(`/`).pop()! },
      request: new Request(minted.uploadUrl, { method: `PUT`, body: TEXT }),
    })
    expect(put.status).toBe(200)
    return minted.attachmentId
  }

  const get = (u: McpUser, id: string, sessionId: string | null = null, access?: McpAccess) =>
    noun(u, `exponential_attachments`, sessionId, access)({ op: `get`, id })

  async function expectReads(u: McpUser, id: string, sessionId: string | null) {
    expect(payload(await get(u, id, sessionId))).toMatchObject({ id, filename: `report.txt`, text: TEXT })
  }

  async function expectNotFound(u: McpUser, id: string, sessionId: string | null = null, access?: McpAccess) {
    const result = await get(u, id, sessionId, access)
    expect(result.isError).toBe(true)
    // The same words as an id that never existed.
    const unknown = await get(u, crypto.randomUUID(), sessionId, access)
    expect(result.content).toEqual(unknown.content)
    expect(result.content[0]!.text).toContain(`Attachment not found`)
  }

  async function end(u: McpUser, sessionId: string) {
    await endSession({ userId: u.id, sessionId, summary: `done` })
    const [row] = await db.select({ status: sessions.status }).from(sessions).where(eq(sessions.id, sessionId))
    expect(row!.status).toBe(`ended`)
  }

  it(`the parent reads its child's file during and after the child, inline and signed`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const deviceId = await box(owner)
    const parent = await start(owner, teamId, deviceId)
    const kid = await child(owner, parent, deviceId)
    const ids = [await uploadInline(owner, kid), await uploadSigned(owner, kid)]
    for (const id of ids) {
      const [row] = await db.select().from(attachments).where(eq(attachments.id, id))
      expect(row).toMatchObject({ teamId, sessionId: kid, issueId: null, messageId: null })
      await expectReads(owner, id, parent)
    }
    await end(owner, kid)
    for (const id of ids) await expectReads(owner, id, parent)
  })

  it(`a child on a teammate's shared machine: the parent is not the uploader and still reads it`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const host = await member(teamId)
    const mate = await member(teamId)
    // A shared tree: only that one takes a child on a teammate's machine.
    const own = await box(owner, [teamId])
    const parent = await start(owner, teamId, own)
    const kid = await child(owner, parent, await box(host, [teamId]))
    const ids = [await uploadInline(host, kid), await uploadSigned(host, kid)]
    const other = await start(owner, teamId, own)
    for (const id of ids) {
      const [row] = await db.select().from(attachments).where(eq(attachments.id, id))
      expect(row).toMatchObject({ uploaderId: host.id, sessionId: kid })
      await expectReads(owner, id, parent)
    }
    await end(owner, kid)
    for (const id of ids) {
      await expectReads(owner, id, parent)
      // Outside the tree it is the host's upload, not theirs.
      await expectNotFound(owner, id, other)
      await expectNotFound(owner, id)
      // A shared tree opens its files' messages to the team, not its loose files.
      await expectNotFound(mate, id)
      await expectNotFound(mate, id, parent)
    }
  })

  it(`nobody else: another member, another team, a connection confined to another team`, async () => {
    const owner = await user()
    const teamId = await team(owner)
    const otherTeam = await team(owner)
    const deviceId = await box(owner)
    const parent = await start(owner, teamId, deviceId)
    const kid = await child(owner, parent, deviceId)
    const id = await uploadInline(owner, kid)

    const mate = await member(teamId)
    const mates = await start(mate, teamId, await box(mate))
    const outsider = await user()
    const outside = await start(outsider, await team(outsider), await box(outsider))
    const refused = async () => {
      await expectNotFound(mate, id)
      await expectNotFound(mate, id, mates)
      // A session id that is not theirs is no credential.
      await expectNotFound(mate, id, parent)
      await expectNotFound(outsider, id)
      await expectNotFound(outsider, id, outside)
      await expectNotFound(outsider, id, parent)
      await expectNotFound(owner, id, null, clampMcpAccessToTeam(FULL_ACCESS, otherTeam))
    }
    await refused()
    await end(owner, kid)
    await refused()
    await expectReads(owner, id, parent)
  })
})
