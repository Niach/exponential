import { describe, expect, it, vi } from "vitest"

vi.mock(`@/lib/collections`, () => ({ sessionCollection: { get: () => undefined }, deviceCollection: {} }))
vi.mock(`@/hooks/use-session-tree`, () => ({}))
vi.mock(`@/hooks/use-team-data`, () => ({}))
vi.mock(`@/components/chat/chats-list`, () => ({}))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => vi.fn() }))

const { needsYouDestination, needsYouListRows, withApprovals } = await import(`./use-needs-you`)

const sessions = new Map<string, { id: string; rootId: string; agentId: string | null; userId: string | null }>([
  [`r`, { id: `r`, rootId: `r`, agentId: null, userId: `me` }],
  [`c`, { id: `c`, rootId: `r`, agentId: null, userId: `me` }],
  [`a`, { id: `a`, rootId: `a`, agentId: `agent`, userId: `me` }],
  [`ac`, { id: `ac`, rootId: `a`, agentId: null, userId: `me` }],
])
const lookup = (id: string) => sessions.get(id)
const go = (row: { sessionId: string; rootId: string; opens: `plan` | `card` | `results` | `chat` }) =>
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

  it(`a PR = the Results tab; an agent conversation's = its chat`, () => {
    expect(go({ sessionId: `r`, rootId: `r`, opens: `results` })).toEqual({
      to: `/t/$teamSlug/sessions/$sessionId`,
      params: { teamSlug: `acme`, sessionId: `r` },
      search: { tab: `results` },
    })
    expect(go({ sessionId: `a`, rootId: `a`, opens: `chat` })).toEqual({
      to: `/t/$teamSlug/agents/$agentId`,
      params: { teamSlug: `acme`, agentId: `agent` },
    })
  })
})

// #EXP-1710: an `approval` ready PR row's press = Needs approval.
describe(`withApprovals`, () => {
  const ready = {
    messageId: `p1`, sessionId: `r1`, rootId: `r1`, kind: `pr` as const, opens: `results` as const,
    title: `Ship`, chat: `Palette`, meta: `#12`, age: `3h`, createdAt: `2027-01-15T07:00:00.000Z`,
  }
  const pr = { id: `p1`, number: 12 } as never

  it(`approval mode: the ready row carries its PR`, () => {
    expect(withApprovals([ready], [pr], `approval`)[0]?.approve).toBe(pr)
  })

  it(`auto mode: untouched`, () => {
    expect(withApprovals([ready], [pr], `auto`)[0]?.approve).toBeUndefined()
  })
})

// #EXP-2765 (needs-you.json): a PR waiting for a person is no row of its
// own: its server-posted question card is (a plain question row).
describe(`needsYouListRows`, () => {
  it(`a held PR draws no PR row; its held card is a question row`, () => {
    const rows = needsYouListRows({
      sessions: [{ id: `r1`, rootId: `r1`, status: `idle`, userId: `me`, agentId: null, busy: false } as never],
      nameOf: () => `Palette`,
      messages: [
        {
          id: `h1`, sessionId: `r1`, authorSessionId: null, body: ``, createdAt: `2027-01-15T09:00:00.000Z`, answeredAt: null,
          card: { kind: `question`, question: `Merge #12: Fix login?`, pullRequestId: `p1` },
        },
      ],
      pullRequests: [
        { id: `p1`, number: 12, title: `Fix login`, state: `open`, rootSessionId: `r1`, sessionId: `r1`, mergeState: `held`, mergeHold: `person`, checksState: `success`, basePullRequestId: null, createdAt: `2027-01-15T07:00:00.000Z`, updatedAt: `2027-01-15T07:30:00.000Z` } as never,
      ],
      now: Date.parse(`2027-01-15T10:00:00.000Z`),
      me: `me`,
      mergeMode: `auto`,
    })
    expect(rows.map((row) => [row.kind, row.title, row.messageId])).toEqual([[`question`, `Merge #12: Fix login?`, `h1`]])
  })
})
