import { beforeEach, describe, expect, it, vi } from "vitest"

// REV2-26: comment EDITS must resolve @mentions like the issue-description
// edit path does — delta-based, so only members mentioned in the NEW body get
// subscribed + notified and re-saving an unchanged comment never re-pings.
// The fan-out is mention-only (fireAndForgetIssueMentionNotify): an edit is
// not a new comment, so subscribers must not get an issue_comment ping.

const h = vi.hoisted(() => ({
  resolveTeamAccess: vi.fn(async () => ({ kind: `member` }) as unknown),
  getIssueTeamContext: vi.fn(async () => ({
    issueId: `issue-1`,
    boardId: `proj-1`,
    teamId: `ws-1`,
  })),
  resolveMentions: vi.fn(async (..._args: unknown[]) => [] as string[]),
  ensureSubscribed: vi.fn(async (..._args: unknown[]) => undefined),
  fireAndForgetCommentNotify: vi.fn(),
  fireAndForgetIssueMentionNotify: vi.fn(),
  deleteStorageObjects: vi.fn(async (..._args: unknown[]) => undefined),
  syncReferenceRelations: vi.fn(async (..._args: unknown[]) => undefined),
  // SLOP-4: the reporter-audience email.
  sendReporterReplyEmail: vi.fn(
    async (
      ..._args: unknown[]
    ): Promise<{
      delivered: boolean
      provider: string | null
      messageId: string | null
      subject: string
    }> => ({
      delivered: true,
      provider: `smtp`,
      messageId: `m-1`,
      subject: `Acme replied to your report`,
    })
  ),
  emailEnabled: { value: true },
}))

// lib/trpc.ts imports db/auth at module scope; runtime here only needs the
// exports to exist.
vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/auth`, () => ({ auth: {} }))
// #EXP-2677: the comment events (events.real-db.test.ts covers them).
vi.mock(`@/lib/events`, () => ({ emitCommentEventInTx: vi.fn(async () => null) }))

vi.mock(`@/lib/team-membership`, () => ({
  resolveTeamAccess: h.resolveTeamAccess,
  getIssueTeamContext: h.getIssueTeamContext,
}))
vi.mock(`@/lib/integrations/mentions`, () => ({
  resolveMentions: h.resolveMentions,
}))
vi.mock(`@/lib/integrations/subscriptions`, () => ({
  ensureSubscribed: h.ensureSubscribed,
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetCommentNotify: h.fireAndForgetCommentNotify,
  fireAndForgetIssueMentionNotify: h.fireAndForgetIssueMentionNotify,
}))
vi.mock(`@/lib/storage/issue-attachment-cleanup`, () => ({
  deleteStorageObjects: h.deleteStorageObjects,
}))
// EXP-736: the `#IDENT` reference rows are delta-maintained by the same tx.
// The row-level SQL has its own unit tests (lib/issue-relations.test.ts); what
// this file locks is the prev/next/slot triple each comment path hands it.
vi.mock(`@/lib/issue-relations`, () => ({
  syncReferenceRelations: h.syncReferenceRelations,
}))
// SLOP-4: the reporter email + its transport switch + the magic link.
vi.mock(`@/lib/email`, () => ({
  sendReporterReplyEmail: h.sendReporterReplyEmail,
  deliveryStatus: (result: { delivered: boolean }) =>
    result.delivered ? `sent` : `failed`,
}))
vi.mock(`@/lib/email-enabled`, () => ({
  get emailEnabled() {
    return h.emailEnabled.value
  },
}))
vi.mock(`@/lib/reporter/token`, () => ({
  mintReporterToken: (issueId: string) => `${issueId}.mac`,
}))
vi.mock(`@/lib/reporter/service`, () => ({
  reporterConversationUrl: (token: string) => `http://localhost/support/${token}`,
}))

import {
  attachments as attachmentsTable,
  comments as commentsTable,
  emailDeliveries as emailDeliveriesTable,
  issues as issuesTable,
  widgetSubmissions as widgetSubmissionsTable,
} from "@/db/schema"
import { commentsRouter } from "@/lib/trpc/comments"
import { extractMentionEmails } from "@/lib/mention-refs"

const COMMENT_ID = `11111111-1111-4111-8111-111111111111`
const ISSUE_ID = `22222222-2222-4222-8222-222222222222`

// The real resolver only returns ids of TEAM MEMBERS; this stand-in keeps the
// same contract over the real `@email` token regex.
const MEMBER_IDS: Record<string, string> = {
  [`alice@example.com`]: `user-alice`,
  [`bob@example.com`]: `user-bob`,
}

const state = {
  // Body the comment row holds BEFORE the edit.
  previousBody: ``,
  // Author of the stored comment row (the caller is `actor`).
  authorId: `actor`,
  // FIFO of row sets for tx-scope selects (EXP-554 attachment queries run in
  // the same tx). Empty queue falls back to the previous-body row the update
  // path reads, so the mention tests stay oblivious.
  selectQueue: [] as unknown[][],
  // Team markdown the placeholder rewrite scans before any attachment hard
  // delete (lib/storage/attachment-references), plus what it wrote back.
  issueRows: [] as { id: string; description: string | null }[],
  commentRows: [] as { id: string; body: string }[],
  issueUpdates: [] as Record<string, unknown>[],
  commentUpdates: [] as Record<string, unknown>[],
  // Rows the NON-tx attachments probe sees (the update path's existing-links
  // check, EXP-560).
  dbAttachmentRows: [] as { id: string }[],
  // EXP-741: what the stored comment row (the reply parent lookup) hangs off.
  storedParentId: null as string | null,
  storedIssueId: ISSUE_ID,
  // EXP-741: the reply parent vanished between the client's read and the
  // insert (the lookup runs inside the tx, so this must be a NOT_FOUND).
  parentMissing: false,
  // Every `where` the tx saw, so a test can prove WHICH rows a delete names.
  selectWheres: [] as { table: unknown; condition: unknown }[],
  deleteWheres: [] as { table: unknown; condition: unknown }[],
  // SLOP-4: the issue's widget submission as the reporter-recipient lookup
  // sees it (null = no submission row at all).
  reporter: null as { email: string | null; teamName: string; issueTitle: string } | null,
  // SLOP-4: non-tx writes (the email ledger row + the comment's stamp).
  dbInserts: [] as { table: unknown; values: Record<string, unknown> }[],
  dbUpdates: [] as { table: unknown; values: Record<string, unknown> }[],
}

/**
 * The values a drizzle condition binds, in order — `eq(comments.id, x)` and
 * `inArray(attachments.commentId, ids)` both land here. EXP-741: what the
 * delete path names is the whole invariant (the named row and nothing else),
 * and the fake tx ignores conditions, so the test has to read them.
 */
function boundParams(condition: unknown): unknown[] {
  const found: unknown[] = []
  const walk = (node: unknown) => {
    if (!node || typeof node !== `object`) return
    if (Array.isArray(node)) {
      node.forEach(walk)
      return
    }
    const record = node as {
      constructor?: { name?: string }
      value?: unknown
      queryChunks?: unknown
    }
    if (record.constructor?.name === `Param`) {
      found.push(record.value)
      return
    }
    if (Array.isArray(record.queryChunks)) record.queryChunks.forEach(walk)
  }
  walk(condition)
  return found
}

function resetMarkdownState() {
  state.selectWheres = []
  state.deleteWheres = []
  state.issueRows = []
  state.commentRows = []
  state.issueUpdates = []
  state.commentUpdates = []
}

const nextSelectRows = () =>
  state.selectQueue.length > 0
    ? state.selectQueue.shift()!
    : [{ body: state.previousBody }]

// The rewrite scan reads `id` + text from issues and comments; every other
// tx-scope select rides the FIFO queue. EXP-741: the reply-parent lookup moved
// INTO the insert tx and is the only comments select naming `issueId` and
// `parentId` together, so it gets its own branch.
function selectRowsFor(fields: Record<string, unknown>, table: unknown) {
  if (table === issuesTable) return state.issueRows
  if (table === commentsTable && `parentId` in fields && `issueId` in fields) {
    return state.parentMissing
      ? []
      : [
          {
            id: COMMENT_ID,
            issueId: state.storedIssueId,
            parentId: state.storedParentId,
          },
        ]
  }
  if (table === commentsTable && `id` in fields && !(`parentId` in fields)) {
    return state.commentRows
  }
  return nextSelectRows()
}

const fakeTx = {
  execute: async () => ({ rows: [{ txid: `42` }] }),
  select: (fields: Record<string, unknown> = {}) => ({
    from: (table?: unknown) => ({
      where: (condition?: unknown) => {
        state.selectWheres.push({ table, condition })
        // Drizzle builders are awaitable at every stage: `.where()` is awaited
        // directly by the attachment queries and `.limit()` by the body read.
        const rows = selectRowsFor(fields, table)
        return Object.assign(Promise.resolve(rows), {
          limit: async () => rows,
        })
      },
    }),
  }),
  update: (table?: unknown) => ({
    set: (values: Record<string, unknown>) => ({
      where: () => {
        if (table === issuesTable) state.issueUpdates.push(values)
        else if (table === commentsTable) state.commentUpdates.push(values)
        return Object.assign(Promise.resolve(undefined), {
          returning: async () => [{ id: COMMENT_ID, ...values }],
        })
      },
    }),
  }),
  insert: () => ({
    values: (values: Record<string, unknown>) => ({
      returning: async () => [{ id: COMMENT_ID, ...values }],
    }),
  }),
  delete: (table?: unknown) => ({
    where: async (condition?: unknown) => {
      state.deleteWheres.push({ table, condition })
    },
  }),
}

const fakeDb = {
  // loadCommentForMutation's author/team lookup, plus the update path's
  // existing-attachments probe (EXP-560) and the reporter-recipient lookup
  // (SLOP-4, a joined select off widget_submissions), keyed by table.
  select: () => {
    const chain = (table?: unknown) => ({
      innerJoin: () => chain(table),
      where: () => ({
        limit: async () => {
          if (table === attachmentsTable) return state.dbAttachmentRows
          if (table === widgetSubmissionsTable) {
            return state.reporter ? [state.reporter] : []
          }
          return [
            {
              id: COMMENT_ID,
              authorId: state.authorId,
              issueId: state.storedIssueId,
              teamId: `ws-1`,
              parentId: state.storedParentId,
            },
          ]
        },
      }),
    })
    return { from: (table?: unknown) => chain(table) }
  },
  insert: (table?: unknown) => ({
    values: (values: Record<string, unknown>) => ({
      returning: async () => {
        state.dbInserts.push({ table, values })
        return [{ id: `ledger-1`, ...values }]
      },
    }),
  }),
  update: (table?: unknown) => ({
    set: (values: Record<string, unknown>) => ({
      where: async () => {
        state.dbUpdates.push({ table, values })
      },
    }),
  }),
  transaction: async (fn: (tx: unknown) => Promise<unknown>) => fn(fakeTx),
}

const caller = commentsRouter.createCaller({
  session: { user: { id: `actor` } },
  db: fakeDb,
  request: new Request(`http://localhost/`),
} as never)

// The MCP server's synthetic context (lib/emcp/tools.ts buildCtx) — the one
// thing that marks a comment as agent-posted (EXP-741).
const mcpCaller = commentsRouter.createCaller({
  session: { user: { id: `actor` } },
  db: fakeDb,
  request: new Request(`http://localhost/`),
  viaMcp: true,
} as never)

describe(`comments.update mention resolution (REV2-26)`, () => {
  beforeEach(() => {
    state.previousBody = ``
    state.authorId = `actor`
    state.selectQueue = []
    state.dbAttachmentRows = []
    resetMarkdownState()
    h.resolveMentions.mockReset()
    h.resolveMentions.mockImplementation(async (...args: unknown[]) =>
      extractMentionEmails(args[1] as string)
        .map((email) => MEMBER_IDS[email])
        .filter(Boolean)
    )
    h.ensureSubscribed.mockClear()
    h.fireAndForgetIssueMentionNotify.mockClear()
    h.fireAndForgetCommentNotify.mockClear()
  })

  it(`subscribes and notifies a mention added by the edit`, async () => {
    state.previousBody = `no mentions yet`

    const result = await caller.update({
      id: COMMENT_ID,
      body: `ping @alice@example.com`,
    })

    expect(result.comment.body).toBe(`ping @alice@example.com`)
    expect(h.ensureSubscribed).toHaveBeenCalledTimes(1)
    expect(h.ensureSubscribed.mock.calls[0][1]).toMatchObject({
      issueId: ISSUE_ID,
      userId: `user-alice`,
      teamId: `ws-1`,
      source: `mention`,
    })
    expect(h.fireAndForgetIssueMentionNotify).toHaveBeenCalledWith({
      issueId: ISSUE_ID,
      actorUserId: `actor`,
      actorAgentId: null,
      mentionedUserIds: [`user-alice`],
    })
    // An edit is not a new comment — subscribers get no issue_comment ping.
    expect(h.fireAndForgetCommentNotify).not.toHaveBeenCalled()
  })

  it(`only fires for NEWLY added mentions`, async () => {
    state.previousBody = `hi @alice@example.com`

    await caller.update({
      id: COMMENT_ID,
      body: `hi @alice@example.com and @bob@example.com`,
    })

    expect(h.ensureSubscribed).toHaveBeenCalledTimes(1)
    expect(h.ensureSubscribed.mock.calls[0][1]).toMatchObject({
      userId: `user-bob`,
    })
    expect(h.fireAndForgetIssueMentionNotify).toHaveBeenCalledWith(
      expect.objectContaining({ mentionedUserIds: [`user-bob`] })
    )
  })

  it(`re-saving the same mentions re-pings nobody`, async () => {
    state.previousBody = `hi @alice@example.com`

    await caller.update({ id: COMMENT_ID, body: `hi @alice@example.com!` })

    expect(h.ensureSubscribed).not.toHaveBeenCalled()
    expect(h.fireAndForgetIssueMentionNotify).not.toHaveBeenCalled()
  })

  it(`removing a mention notifies nobody`, async () => {
    state.previousBody = `hi @alice@example.com`

    await caller.update({ id: COMMENT_ID, body: `hi` })

    expect(h.ensureSubscribed).not.toHaveBeenCalled()
    expect(h.fireAndForgetIssueMentionNotify).not.toHaveBeenCalled()
  })

  it(`create still resolves mentions and notifies via the comment fan-out`, async () => {
    await caller.create({
      issueId: ISSUE_ID,
      body: `welcome @bob@example.com`,
    })

    // Commenter auto-subscribe + the mention subscribe.
    expect(h.ensureSubscribed).toHaveBeenCalledTimes(2)
    expect(h.fireAndForgetCommentNotify).toHaveBeenCalledWith(
      expect.objectContaining({
        issueId: ISSUE_ID,
        actorUserId: `actor`,
        mentionedUserIds: [`user-bob`],
      })
    )
    expect(h.fireAndForgetIssueMentionNotify).not.toHaveBeenCalled()
  })
})

// EXP-398: editing or deleting someone else's words is nobody's business —
// not even a global admin's. The router asks about authorship ONLY; there is
// no admin lookup left to bypass it, and the clients hide the menu to match.
describe(`comments are author-only`, () => {
  beforeEach(() => {
    state.previousBody = `someone else's words`
    state.authorId = `not-actor`
    state.selectQueue = []
    state.dbAttachmentRows = []
    resetMarkdownState()
    h.resolveTeamAccess.mockClear()
  })

  it(`refuses an update by a non-author`, async () => {
    await expect(
      caller.update({ id: COMMENT_ID, body: `rewritten` })
    ).rejects.toMatchObject({ code: `FORBIDDEN` })
  })

  it(`refuses a delete by a non-author`, async () => {
    await expect(caller.delete({ id: COMMENT_ID })).rejects.toMatchObject({
      code: `FORBIDDEN`,
    })
  })

  it(`still requires the author to be a current team member`, async () => {
    state.authorId = `actor`
    // Delete's linked-attachments collection pass finds nothing.
    state.selectQueue = [[]]
    await caller.delete({ id: COMMENT_ID })

    expect(h.resolveTeamAccess).toHaveBeenCalledWith(`actor`, `ws-1`, `comment`)
  })

  // SLOP-4: a reporter's comment has no author row — nobody edits it, any
  // member may remove it (moderation).
  it(`a reporter comment is edited by nobody`, async () => {
    state.authorId = null as unknown as string
    await expect(
      caller.update({ id: COMMENT_ID, body: `rewritten` })
    ).rejects.toMatchObject({ code: `FORBIDDEN` })
  })

  it(`a reporter comment is deletable by any member`, async () => {
    state.authorId = null as unknown as string
    state.selectQueue = [[]]
    await caller.delete({ id: COMMENT_ID })
    expect(h.resolveTeamAccess).toHaveBeenCalledWith(`actor`, `ws-1`, `comment`)
    expect(state.deleteWheres.some((w) => w.table === commentsTable)).toBe(true)
  })
})

// SLOP-4: `audience: 'reporter'` = the words leave the team. Accepted only
// top-level and only when the issue's widget submission has an email; the
// server emails the reporter after commit, stamps the ledger row on the
// comment and reports `reporterEmailed` for the member's toast.
describe(`comments.create audience (SLOP-4)`, () => {
  beforeEach(() => {
    state.previousBody = ``
    state.authorId = `actor`
    state.selectQueue = []
    state.storedParentId = null
    state.storedIssueId = ISSUE_ID
    state.parentMissing = false
    state.reporter = {
      email: `ada@example.com`,
      teamName: `Acme`,
      issueTitle: `Login broken`,
    }
    state.dbInserts = []
    state.dbUpdates = []
    resetMarkdownState()
    h.resolveMentions.mockReset()
    h.resolveMentions.mockImplementation(async () => [])
    h.sendReporterReplyEmail.mockClear()
    h.fireAndForgetCommentNotify.mockClear()
    h.emailEnabled.value = true
  })

  it(`defaults to a team comment with reporterEmailed null`, async () => {
    const result = await caller.create({ issueId: ISSUE_ID, body: `internal` })
    expect(result.comment).toMatchObject({ audience: `team` })
    expect(result.reporterEmailed).toBeNull()
    expect(h.sendReporterReplyEmail).not.toHaveBeenCalled()
  })

  it(`emails the reporter, stamps the ledger and reports true`, async () => {
    const result = await caller.create({
      issueId: ISSUE_ID,
      body: `We shipped a fix.`,
      audience: `reporter`,
    })
    expect(result.comment).toMatchObject({ audience: `reporter`, source: `user` })
    expect(result.reporterEmailed).toBe(true)
    expect(h.sendReporterReplyEmail).toHaveBeenCalledWith({
      to: `ada@example.com`,
      teamName: `Acme`,
      replyText: `We shipped a fix.`,
      conversationUrl: `http://localhost/support/${ISSUE_ID}.mac`,
    })
    const ledger = state.dbInserts.find((i) => i.table === emailDeliveriesTable)
    expect(ledger?.values).toMatchObject({
      kind: `reporter_reply`,
      toEmail: `ada@example.com`,
      issueId: ISSUE_ID,
      status: `sent`,
    })
    expect(state.dbUpdates).toContainEqual({
      table: commentsTable,
      values: { emailDeliveryId: `ledger-1` },
    })
    // The team fan-out still runs — members see the reply too.
    expect(h.fireAndForgetCommentNotify).toHaveBeenCalledTimes(1)
  })

  it(`reports false (comment saved) when there is no mail transport`, async () => {
    h.emailEnabled.value = false
    const result = await caller.create({
      issueId: ISSUE_ID,
      body: `We shipped a fix.`,
      audience: `reporter`,
    })
    expect(result.comment).toMatchObject({ audience: `reporter` })
    expect(result.reporterEmailed).toBe(false)
    expect(h.sendReporterReplyEmail).not.toHaveBeenCalled()
    expect(state.dbInserts).toHaveLength(0)
  })

  it(`reports false when the send fails`, async () => {
    h.sendReporterReplyEmail.mockResolvedValueOnce({
      delivered: false,
      provider: `smtp`,
      messageId: null,
      subject: `x`,
    })
    const result = await caller.create({
      issueId: ISSUE_ID,
      body: `hello`,
      audience: `reporter`,
    })
    expect(result.reporterEmailed).toBe(false)
    const ledger = state.dbInserts.find((i) => i.table === emailDeliveriesTable)
    expect(ledger?.values).toMatchObject({ status: `failed`, sentAt: null })
  })

  it(`refuses a reporter audience without a reporter email`, async () => {
    state.reporter = { email: null, teamName: `Acme`, issueTitle: `x` }
    await expect(
      caller.create({ issueId: ISSUE_ID, body: `hi`, audience: `reporter` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    state.reporter = null
    await expect(
      caller.create({ issueId: ISSUE_ID, body: `hi`, audience: `reporter` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(h.sendReporterReplyEmail).not.toHaveBeenCalled()
  })

  it(`refuses a reporter audience on a reply`, async () => {
    await expect(
      caller.create({
        issueId: ISSUE_ID,
        body: `hi`,
        audience: `reporter`,
        parentId: COMMENT_ID,
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })
})

// EXP-554: comment attachments link via attachments.comment_id — never inline
// markdown. The router validates the ids, reconciles the linked set on update,
// and hard-deletes linked rows (and their blobs) with the comment.
describe(`comment attachments (EXP-554)`, () => {
  const ATTACHMENT_A = `33333333-3333-4333-8333-333333333333`
  const ATTACHMENT_B = `44444444-4444-4444-8444-444444444444`
  const OTHER_COMMENT = `55555555-5555-4555-8555-555555555555`

  const uploadedRow = (id: string, overrides?: Record<string, unknown>) => ({
    id,
    issueId: ISSUE_ID,
    commentId: null,
    uploaderId: `actor`,
    ...overrides,
  })

  beforeEach(() => {
    state.previousBody = ``
    state.authorId = `actor`
    state.selectQueue = []
    state.dbAttachmentRows = []
    resetMarkdownState()
    h.getIssueTeamContext.mockImplementation(async () => ({
      issueId: ISSUE_ID,
      boardId: `proj-1`,
      teamId: `ws-1`,
    }))
    h.resolveMentions.mockReset()
    h.resolveMentions.mockImplementation(async () => [])
    h.fireAndForgetCommentNotify.mockClear()
    h.deleteStorageObjects.mockClear()
  })

  it(`create links uploaded attachments and reports the count to notify`, async () => {
    state.selectQueue = [
      // syncCommentAttachmentsInTx: the requested rows, then currently linked.
      [uploadedRow(ATTACHMENT_A)],
      [],
    ]

    await caller.create({
      issueId: ISSUE_ID,
      body: ``,
      attachmentIds: [ATTACHMENT_A],
    })

    expect(h.fireAndForgetCommentNotify).toHaveBeenCalledWith(
      expect.objectContaining({ attachmentCount: 1 })
    )
  })

  it(`rejects an empty comment with no attachments`, async () => {
    await expect(
      caller.create({ issueId: ISSUE_ID, body: `   `, attachmentIds: [] })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`rejects attachments of another issue`, async () => {
    state.selectQueue = [
      [uploadedRow(ATTACHMENT_A, { issueId: `66666666-6666-4666-8666-666666666666` })],
    ]

    await expect(
      caller.create({
        issueId: ISSUE_ID,
        body: `hi`,
        attachmentIds: [ATTACHMENT_A],
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`rejects attachments uploaded by someone else`, async () => {
    state.selectQueue = [
      [uploadedRow(ATTACHMENT_A, { uploaderId: `someone-else` })],
    ]

    await expect(
      caller.create({
        issueId: ISSUE_ID,
        body: `hi`,
        attachmentIds: [ATTACHMENT_A],
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`rejects attachments already claimed by another comment`, async () => {
    state.selectQueue = [
      [uploadedRow(ATTACHMENT_A, { commentId: OTHER_COMMENT })],
    ]

    await expect(
      caller.create({
        issueId: ISSUE_ID,
        body: `hi`,
        attachmentIds: [ATTACHMENT_A],
      })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`update accepts an empty body when attachmentIds is omitted but links exist (EXP-560)`, async () => {
    state.previousBody = `old`
    state.dbAttachmentRows = [{ id: ATTACHMENT_A }]

    const result = await caller.update({ id: COMMENT_ID, body: `` })

    expect(result.comment.body).toBe(``)
  })

  it(`update refuses an empty body when attachmentIds is omitted and nothing is linked`, async () => {
    state.previousBody = `old`
    state.dbAttachmentRows = []

    await expect(
      caller.update({ id: COMMENT_ID, body: `` })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`update refuses an empty body with an explicitly empty attachment set`, async () => {
    state.previousBody = `old`
    state.dbAttachmentRows = [{ id: ATTACHMENT_A }]

    await expect(
      caller.update({ id: COMMENT_ID, body: ``, attachmentIds: [] })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`update hard-deletes linked rows dropped from the list and reclaims blobs`, async () => {
    state.previousBody = `old`
    state.selectQueue = [
      // Previous-body read.
      [{ body: `old` }],
      // sync: requested rows (the kept attachment, already linked)...
      [uploadedRow(ATTACHMENT_A, { commentId: COMMENT_ID })],
      // ...then currently linked: kept + one to remove.
      [
        { id: ATTACHMENT_A, filename: `a.png`, storageKey: `key-a` },
        { id: ATTACHMENT_B, filename: `b.png`, storageKey: `key-b` },
      ],
    ]

    await caller.update({
      id: COMMENT_ID,
      body: `new`,
      attachmentIds: [ATTACHMENT_A],
    })

    expect(h.deleteStorageObjects).toHaveBeenCalledWith([`key-b`])
  })

  it(`delete hard-deletes its own linked attachments and reclaims their blobs`, async () => {
    state.selectQueue = [
      [
        { id: ATTACHMENT_A, filename: `a.png`, storageKey: `key-a` },
        { id: ATTACHMENT_B, filename: `b.png`, storageKey: `key-b` },
      ],
    ]

    await caller.delete({ id: COMMENT_ID })

    expect(h.deleteStorageObjects).toHaveBeenCalledWith([`key-a`, `key-b`])
  })

  // The link gate only asks for same issue + same uploader + unclaimed, so an
  // attachment that is ALSO embedded inline (issue description, or a comment
  // body written by an old client) can end up linked to a comment. Hard
  // deleting it without the attachments.delete placeholder rewrite would leave
  // a dead `![](/api/attachments/{id})` behind, and the next issues.update
  // would 400 on the round-trip guard.
  it(`unlinking via update rewrites inline references to the placeholder`, async () => {
    state.previousBody = `old`
    state.selectQueue = [
      [{ body: `old` }],
      [uploadedRow(ATTACHMENT_A, { commentId: COMMENT_ID })],
      [
        { id: ATTACHMENT_A, filename: `a.png`, storageKey: `key-a` },
        { id: ATTACHMENT_B, filename: `dropped.png`, storageKey: `key-b` },
      ],
    ]
    state.issueRows = [
      {
        id: ISSUE_ID,
        description: `before ![shot](/api/attachments/${ATTACHMENT_B}) after`,
      },
    ]
    state.commentRows = [
      { id: OTHER_COMMENT, body: `old client ![](/api/attachments/${ATTACHMENT_B})` },
    ]

    await caller.update({
      id: COMMENT_ID,
      body: `new`,
      attachmentIds: [ATTACHMENT_A],
    })

    expect(state.issueUpdates).toEqual([
      { description: `before *(deleted image: shot)* after` },
    ])
    // No alt text — the placeholder falls back to the stored filename.
    expect(state.commentUpdates).toContainEqual({
      body: `old client *(deleted image: dropped.png)*`,
    })
    expect(h.deleteStorageObjects).toHaveBeenCalledWith([`key-b`])
  })

  it(`delete rewrites inline references to the placeholder`, async () => {
    state.selectQueue = [
      [{ id: ATTACHMENT_A, filename: `cascade.png`, storageKey: `key-a` }],
    ]
    state.issueRows = [
      {
        id: ISSUE_ID,
        description: `see ![](/api/attachments/${ATTACHMENT_A}?w=480)`,
      },
    ]

    await caller.delete({ id: COMMENT_ID })

    expect(state.issueUpdates).toEqual([
      { description: `see *(deleted image: cascade.png)*` },
    ])
    expect(h.deleteStorageObjects).toHaveBeenCalledWith([`key-a`])
  })

  it(`leaves a body the exact markdown parser does not match alone`, async () => {
    state.selectQueue = [
      [{ id: ATTACHMENT_A, filename: `cascade.png`, storageKey: `key-a` }],
    ]
    // Matched by the LIKE prefilter (bare id in the text) but not by the
    // markdown parser — nothing to rewrite.
    state.issueRows = [{ id: ISSUE_ID, description: `mentions ${ATTACHMENT_A}` }]

    await caller.delete({ id: COMMENT_ID })

    expect(state.issueUpdates).toEqual([])
  })
})

// EXP-736: `#IDENT` tokens in a comment body become `related` rows the same
// way description tokens do. Getting the SLOT wrong is what breaks it: the
// comment being written is excluded from the survivor scan (its stored body is
// stale mid-write), and every path must name the text it is replacing.
describe(`comment #IDENT references (EXP-736)`, () => {
  beforeEach(() => {
    state.previousBody = ``
    state.authorId = `actor`
    state.selectQueue = []
    state.dbAttachmentRows = []
    resetMarkdownState()
    h.resolveMentions.mockReset()
    h.resolveMentions.mockImplementation(async () => [])
    h.syncReferenceRelations.mockClear()
  })

  it(`create passes the new body as the whole delta, excluding itself`, async () => {
    await caller.create({ issueId: ISSUE_ID, body: `fixes #EXP-2` })

    expect(h.syncReferenceRelations).toHaveBeenCalledTimes(1)
    expect(h.syncReferenceRelations.mock.calls[0][1]).toMatchObject({
      issueId: ISSUE_ID,
      teamId: `ws-1`,
      actorUserId: `actor`,
      previousText: ``,
      nextText: `fixes #EXP-2`,
      excludeCommentId: COMMENT_ID,
    })
  })

  it(`update passes the stored body as previous and the edit as next`, async () => {
    state.previousBody = `fixes #EXP-2`

    await caller.update({ id: COMMENT_ID, body: `fixes #EXP-3` })

    expect(h.syncReferenceRelations.mock.calls[0][1]).toMatchObject({
      issueId: ISSUE_ID,
      previousText: `fixes #EXP-2`,
      nextText: `fixes #EXP-3`,
      excludeCommentId: COMMENT_ID,
    })
  })

  it(`delete takes the dying body's references with it`, async () => {
    state.previousBody = `fixes #EXP-2`
    // The linked-attachments collection pass finds nothing; the body read
    // falls through to the stored comment.
    state.selectQueue = [[]]

    await caller.delete({ id: COMMENT_ID })

    expect(h.syncReferenceRelations.mock.calls[0][1]).toMatchObject({
      issueId: ISSUE_ID,
      previousText: `fixes #EXP-2`,
      nextText: ``,
      excludeCommentId: COMMENT_ID,
    })
  })
})

// EXP-741: nesting is ONE level deep and `source` is stamped by the
// context, never by input. The parent lookup rides the non-tx db (the same
// stored-row probe loadCommentForMutation uses).
describe(`comment replies (EXP-741)`, () => {
  const PARENT_ID = COMMENT_ID
  const ROOT_ID = `66666666-6666-4666-8666-666666666666`
  const REPLY_ID = `77777777-7777-4777-8777-777777777777`
  const ATTACHMENT_R = `88888888-8888-4888-8888-888888888888`

  beforeEach(() => {
    state.previousBody = ``
    state.authorId = `actor`
    state.selectQueue = []
    state.storedParentId = null
    state.storedIssueId = ISSUE_ID
    state.parentMissing = false
    resetMarkdownState()
    h.getIssueTeamContext.mockImplementation(async () => ({
      issueId: ISSUE_ID,
      boardId: `proj-1`,
      teamId: `ws-1`,
    }))
    h.resolveMentions.mockReset()
    h.resolveMentions.mockImplementation(async () => [])
    h.syncReferenceRelations.mockClear()
    h.deleteStorageObjects.mockClear()
  })

  it(`a reply hangs off the named top-level comment as a user comment`, async () => {
    const result = await caller.create({
      issueId: ISSUE_ID,
      body: `agreed`,
      parentId: PARENT_ID,
    })
    expect(result.comment).toMatchObject({
      parentId: PARENT_ID,
      source: `user`,
    })
  })

  it(`a top-level comment carries no parent`, async () => {
    const result = await caller.create({ issueId: ISSUE_ID, body: `hi` })
    expect(result.comment).toMatchObject({ parentId: null, source: `user` })
  })

  it(`a reply to a reply flattens onto the root`, async () => {
    state.storedParentId = ROOT_ID
    const result = await caller.create({
      issueId: ISSUE_ID,
      body: `still agreed`,
      parentId: PARENT_ID,
    })
    expect(result.comment).toMatchObject({ parentId: ROOT_ID })
  })

  it(`refuses a parent from another issue`, async () => {
    state.storedIssueId = `99999999-9999-4999-8999-999999999999`
    await expect(
      caller.create({ issueId: ISSUE_ID, body: `x`, parentId: PARENT_ID })
    ).rejects.toMatchObject({ code: `BAD_REQUEST` })
  })

  it(`the MCP context stamps source=mcp, a client never can`, async () => {
    const result = await mcpCaller.create({ issueId: ISSUE_ID, body: `bot` })
    expect(result.comment).toMatchObject({ source: `mcp` })
    // `source` is not an input: the zod object strips unknown keys, so a
    // client claiming to be an agent still lands as a user comment.
    const spoofed = await caller.create({
      issueId: ISSUE_ID,
      body: `not a bot`,
      source: `mcp`,
    } as never)
    expect(spoofed.comment).toMatchObject({ source: `user` })
  })

  it(`a vanished parent is a NOT_FOUND, not an FK failure`, async () => {
    // The lookup runs INSIDE the insert tx (a parent deleted between the
    // client's read and the insert must not surface as a 500).
    state.parentMissing = true
    await expect(
      caller.create({ issueId: ISSUE_ID, body: `x`, parentId: PARENT_ID })
    ).rejects.toMatchObject({ code: `NOT_FOUND` })
  })

  // EXP-741 + EXP-398: `comments.parent_id` is ON DELETE SET NULL, so deleting
  // a root leaves every reply standing (it flattens to a top-level card via
  // nestComments) — nobody's words, attachments or references are destroyed
  // by someone else's delete. The delete path therefore names the ONE row.
  it(`deleting a root leaves its replies and their attachments alone`, async () => {
    state.previousBody = `root #EXP-1`
    state.selectQueue = [
      // The linked rows: the ROOT's own attachment only.
      [{ id: ATTACHMENT_R, filename: `r.png`, storageKey: `key-r` }],
    ]

    await caller.delete({ id: COMMENT_ID })

    // The attachment scan + hard delete are scoped to the dying comment, so a
    // reply's attachment is never collected and its blob never reclaimed.
    const attachmentScan = state.selectWheres.find(
      (entry) => entry.table === attachmentsTable
    )
    expect(boundParams(attachmentScan?.condition)).toEqual([COMMENT_ID])
    expect(
      state.deleteWheres.map((entry) => [
        entry.table === attachmentsTable ? `attachments` : `comments`,
        boundParams(entry.condition),
      ])
    ).toEqual([
      [`attachments`, [COMMENT_ID]],
      [`comments`, [COMMENT_ID]],
    ])
    expect(h.deleteStorageObjects).toHaveBeenCalledWith([`key-r`])

    // Only the dying body is a previous→empty reference delta; the reply's
    // `#IDENT` rows survive with the reply.
    expect(
      h.syncReferenceRelations.mock.calls.map((call) => call[1])
    ).toMatchObject([
      {
        previousText: `root #EXP-1`,
        nextText: ``,
        excludeCommentId: COMMENT_ID,
      },
    ])
    expect(h.syncReferenceRelations).toHaveBeenCalledTimes(1)
    // Nothing ever looks up the replies: there is no replies-wide pass left.
    expect(
      state.selectWheres.some(
        (entry) =>
          entry.table === commentsTable &&
          boundParams(entry.condition).includes(REPLY_ID)
      )
    ).toBe(false)
  })
})
