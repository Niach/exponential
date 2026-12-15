import { describe, expect, it, vi } from "vitest"

vi.mock(`@/lib/collections`, () => ({ messageCollection: {}, sessionCollection: { get: () => undefined }, deviceCollection: {} }))
vi.mock(`@/hooks/use-session-tree`, () => ({}))
vi.mock(`@/hooks/use-team-data`, () => ({}))
vi.mock(`@/components/chat/chats-list`, () => ({}))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => vi.fn() }))

const { needsYouDestination, needsYouEntries, needsYouListRows } = await import(`./use-needs-you`)

const sessions = new Map<string, { id: string; rootId: string; agentId: string | null; userId: string | null }>([
  [`r`, { id: `r`, rootId: `r`, agentId: null, userId: `me` }],
  [`c`, { id: `c`, rootId: `r`, agentId: null, userId: `me` }],
  [`a`, { id: `a`, rootId: `a`, agentId: `agent`, userId: `me` }],
  [`ac`, { id: `ac`, rootId: `a`, agentId: null, userId: `me` }],
])
const lookup = (id: string) => sessions.get(id)
const go = (row: { sessionId: string; rootId: string; opens: `plan` | `card` }) =>
  needsYouDestination({ messageId: `m`, ...row }, `acme`, lookup, `me`)

describe(`needsYouDestination`, () => {
  it(`a plan = its deep link on the card's own session`, () => {
    expect(go({ sessionId: `c`, rootId: `r`, opens: `plan` })).toEqual({
      to: `/t/$teamSlug/sessions/$sessionId/plan/$messageId`,
      params: { teamSlug: `acme`, sessionId: `c`, messageId: `m` },
    })
  })

  it(`a child's question = the root's Conversation, scrolled to the card`, () => {
    expect(go({ sessionId: `c`, rootId: `r`, opens: `card` })).toEqual({
      to: `/t/$teamSlug/sessions/$sessionId`,
      params: { teamSlug: `acme`, sessionId: `r` },
      search: { card: `m` },
    })
  })

  it(`a question in an agent conversation or its child = the agent's chat`, () => {
    const agent = {
      to: `/t/$teamSlug/agents/$agentId`,
      params: { teamSlug: `acme`, agentId: `agent` },
      search: { card: `m` },
    }
    expect(go({ sessionId: `a`, rootId: `a`, opens: `card` })).toEqual(agent)
    expect(go({ sessionId: `ac`, rootId: `a`, opens: `card` })).toEqual(agent)
  })
})

describe(`needsYouListRows`, () => {
  it(`lists the waiting plans and questions`, () => {
    const rows = needsYouListRows({
      sessions: [{ id: `r1`, rootId: `r1`, status: `idle`, userId: `me`, agentId: null } as never],
      nameOf: () => `Palette`,
      messages: [
        { id: `q1`, sessionId: `r1`, authorSessionId: null, body: ``, createdAt: `2027-01-15T08:00:00.000Z`, answeredAt: null, card: { kind: `question`, question: `Ship it?` } },
        { id: `p1`, sessionId: `r1`, authorSessionId: null, body: ``, createdAt: `2027-01-15T09:00:00.000Z`, answeredAt: null, card: { kind: `plan`, plan: `# Palette`, pageCount: 2, questionCount: 1 } },
        { id: `p0`, sessionId: `r1`, authorSessionId: null, body: ``, createdAt: `2027-01-15T07:00:00.000Z`, answeredAt: `2027-01-15T07:30:00.000Z`, card: { kind: `plan`, plan: `# Old` } },
      ],
      now: Date.parse(`2027-01-15T10:00:00.000Z`),
      me: `me`,
    })
    expect(rows.map((row) => [row.kind, row.messageId, row.meta])).toEqual([
      [`plan`, `p1`, ``],
      [`question`, `q1`, ``],
    ])
  })
})

describe(`needsYouEntries`, () => {
  const row = (messageId: string) => ({ messageId, sessionId: `r`, rootId: `r`, kind: `question` as const, opens: `card` as const, title: messageId, chat: ``, meta: ``, age: ``, createdAt: `` })
  const message = (id: string, answeredAt: string | null, card: Record<string, unknown>) =>
    ({ id, sessionId: `r`, answeredAt, card, body: ``, createdAt: `` }) as never

  it(`draws each row's full card; an answered one the digest still names is gone (#EXP-2776)`, () => {
    const entries = needsYouEntries(
      [row(`q`), row(`stale`), row(`mirror`), row(`later`)],
      [
        message(`q`, null, { kind: `question`, question: `Ship it?`, options: [{ label: `Yes` }] }),
        message(`stale`, `2027-01-15T07:30:00.000Z`, { kind: `question`, question: `Old?` }),
        message(`mirror`, null, { kind: `ask` }),
      ],
      false
    )
    expect(entries.map((entry) => [entry.row.messageId, entry.card?.type ?? null, entry.loading ?? false])).toEqual([
      [`q`, `question`, false],
      [`mirror`, null, false],
      [`later`, null, true],
    ])
  })
})
