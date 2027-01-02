import { beforeEach, describe, expect, it, vi } from "vitest"

// deliverableRecipients() is the membership guard at deliver()'s chokepoint
// (REV-8): stale issue_subscribers rows / assignee ids left behind by a
// removed member must never fan out to inbox/push/email. The db is mocked
// billing.test.ts-style — `db.select()` shifts the next pre-seeded result
// array off a FIFO queue, so the joined membership query can be scripted
// without Postgres.
const { selectResults, selectCalls, executeState } = vi.hoisted(() => ({
  selectResults: [] as unknown[][],
  selectCalls: { count: 0 },
  // EXP-801: the insert…returning statement sendAgentMessage runs.
  executeState: { rows: [] as unknown[], calls: 0, params: [] as unknown[] },
}))

function chain(): Promise<unknown[]> & Record<string, () => unknown> {
  const p = Promise.resolve(
    selectResults.shift() ?? []
  ) as Promise<unknown[]> & Record<string, () => unknown>
  for (const m of [`from`, `where`, `innerJoin`, `leftJoin`, `limit`, `orderBy`]) {
    p[m] = () => p
  }
  return p
}

vi.mock(`@/db/connection`, () => ({
  db: {
    select: () => {
      selectCalls.count += 1
      return chain()
    },
    execute: async (query: { queryChunks?: unknown[] }) => {
      executeState.calls += 1
      // #EXP-1456: the bound values of the insert (drizzle Param chunks).
      // A bare `${value}` stays a primitive chunk, a `sql.param` a Param.
      executeState.params = (query.queryChunks ?? []).flatMap((chunk) =>
        typeof chunk === `string`
          ? [chunk]
          : chunk && typeof chunk === `object` && `value` in chunk && !Array.isArray((chunk as { value: unknown }).value)
            ? [(chunk as { value: unknown }).value]
            : []
      )
      return { rows: executeState.rows }
    },
  },
}))

// Importing the module under test must touch neither FCM nor the email
// transport.
vi.mock(`@/lib/integrations/fcm`, () => ({
  sendToUsers: vi.fn(async () => {}),
  // #EXP-1639: an ask kicks the Live Activity sync; no relay here.
  getRelayUrl: () => null,
}))
vi.mock(`@/lib/email`, () => ({
  emailEnabled: false,
  sendReporterResolutionEmail: vi.fn(),
}))

vi.mock(`@/lib/metrics/registry`, () => ({
  recordNotificationFanout: vi.fn(),
}))

import { sendToUsers } from "@/lib/integrations/fcm"
import { generateTreeKey, sealBody, sealCard } from "@exp/domain-contract/sealed-content"
import { questionPushBody } from "@exp/domain-contract/question-push"
import {
  deliverableRecipients,
  notifyDeviceShareRemoved,
  notificationActionData,
  notifyApp,
  notifySessionAsk,
  notifySessionBlocked,
  notifySessionLeftover,
  sendAgentMessage,
} from "./notifications"

beforeEach(() => {
  selectResults.length = 0
  selectCalls.count = 0
  executeState.rows = []
  executeState.calls = 0
  vi.mocked(sendToUsers).mockClear()
})

describe(`deliverableRecipients — membership guard at the deliver() chokepoint`, () => {
  it(`drops recipients who are not current team members, preserving input order`, async () => {
    // The team_members ⋈ users query returns only the current,
    // non-agent members among the candidates — `removed-b` (an ex-member
    // with a stale subscriber row) is absent.
    selectResults.push([{ id: `member-a` }, { id: `member-c` }])

    const result = await deliverableRecipients(`ws-1`, [
      `member-c`,
      `removed-b`,
      `member-a`,
    ])

    expect(result).toEqual([`member-c`, `member-a`])
    expect(selectCalls.count).toBe(1)
  })

  it(`short-circuits an empty recipient list without querying the db`, async () => {
    const result = await deliverableRecipients(`ws-1`, [])

    expect(result).toEqual([])
    expect(selectCalls.count).toBe(0)
  })
})

// EXP-801: the agent-message send answers synchronously with one bucket per
// recipient. Select order inside sendAgentMessage: team slug → blocklist →
// sender name → membership guard → (after the insert) per-type push prefs.
describe(`sendAgentMessage — blocked recipients never get a row, self always passes`, () => {
  it(`buckets declined, non-member, deduped and delivered recipients`, async () => {
    selectResults.push([{ slug: `acme` }])
    // `blocked` turned teammates' agents off; the sender is never looked up.
    selectResults.push([{ userId: `blocked` }])
    selectResults.push([{ name: `Ada`, email: `ada@example.com` }])
    // Membership guard: `gone` is no longer a member.
    selectResults.push([{ id: `sender` }, { id: `peer` }, { id: `dup` }])
    // The insert wrote rows for sender + peer; `dup` hit the dedupe window.
    executeState.rows = [
      { id: `n-1`, user_id: `sender` },
      { id: `n-2`, user_id: `peer` },
    ]
    // Push prefs: nobody muted the type.
    selectResults.push([])

    const outcome = await sendAgentMessage({
      teamId: `team-1`,
      senderUserId: `sender`,
      recipientIds: [`sender`, `peer`, `blocked`, `gone`, `dup`, `peer`],
      title: `Build finished`,
      body: `All green.`,
    })

    expect(outcome).toEqual({
      delivered: [`sender`, `peer`],
      declined: [`blocked`],
      notMembers: [`gone`],
      deduped: [`dup`],
    })
    expect(executeState.calls).toBe(1)
    // Push-first like every other fan-out; the payload carries the team, no
    // issue keys, and the sender's name in the sentence.
    expect(sendToUsers).toHaveBeenCalledTimes(1)
    const [recipients, payload] = vi.mocked(sendToUsers).mock.calls[0]!
    expect(recipients.map((r) => r.userId)).toEqual([`sender`, `peer`])
    expect(payload).toMatchObject({
      title: `Ada's agent: Build finished`,
      body: `All green.`,
      data: { type: `agent_message`, teamId: `team-1`, teamSlug: `acme` },
    })
  })

  it(`skips the insert entirely when every recipient declined`, async () => {
    selectResults.push([{ slug: `acme` }])
    selectResults.push([{ userId: `blocked` }])
    selectResults.push([{ name: `Ada`, email: `ada@example.com` }])
    // Membership guard short-circuits on an empty list — no query.

    const outcome = await sendAgentMessage({
      teamId: `team-1`,
      senderUserId: `sender`,
      recipientIds: [`blocked`],
      title: `Ping`,
      body: null,
    })

    expect(outcome).toEqual({
      delivered: [],
      declined: [`blocked`],
      notMembers: [],
      deduped: [],
    })
    expect(executeState.calls).toBe(0)
    expect(sendToUsers).not.toHaveBeenCalled()
  })
})

// EXP-980: a walled run tells its OWNER — every run, not only a child's
// parent agent.
// FEED-159: an instance admin's key reset tells the owner without naming the
// admin (no actor lookup at all); a team owner's drop names them.
describe(`notifyDeviceShareRemoved — an admin key reset names no one`, () => {
  const args = { ownerId: `owner`, actorId: `admin`, teamId: `team-1`, deviceLabel: `box`, endedCount: 1 }

  it(`reads the neutral line for cause admin`, async () => {
    selectResults.push([{ slug: `acme`, name: `Acme` }]) // the team
    selectResults.push([{ id: `owner` }]) // membership guard
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]
    selectResults.push([]) // push prefs
    await notifyDeviceShareRemoved({ ...args, cause: `admin` })
    expect(vi.mocked(sendToUsers).mock.calls[0]![1]).toMatchObject({
      title: `An instance admin reset the key of box, which removed your share with Acme`,
      body: `1 session running on it for a teammate ended.`,
    })
  })

  it(`names a team owner's drop`, async () => {
    selectResults.push([{ slug: `acme`, name: `Acme` }])
    selectResults.push([{ name: `Ada`, email: `ada@example.com` }]) // the actor
    selectResults.push([{ id: `owner` }])
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]
    selectResults.push([])
    await notifyDeviceShareRemoved({ ...args, cause: `dropped` })
    expect(vi.mocked(sendToUsers).mock.calls[0]![1].title).toBe(`Ada removed your share of box with Acme`)
  })
})

// #VAPP-45 (question-push.json): a ROOT's ask pushes its owner; #EXP-1456
// (inbox-route.json): the issue-less row and the push NAME the session.
describe(`notifySessionAsk — a root's question pushes its owner`, () => {
  const root = {
    id: `conv-1`,
    parentId: null,
    rootId: `conv-1`,
    title: `Fix the login`,
    userId: `owner`,
    teamId: `team-1`,
    teamSlug: `acme`,
    agentRole: null as string | null,
  }
  const question = { kind: `question`, question: `Ship it today?\nMore detail`, options: [`yes`, `no`] } as const

  function delivered() {
    selectResults.push([{ id: `owner` }]) // membership guard
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]
    selectResults.push([]) // push prefs: not muted
  }

  it(`an Assistant's plaintext question: its decision title, the question as the body, the session in row + push`, async () => {
    selectResults.push([{ ...root, agentRole: `assistant` }])
    delivered()

    await notifySessionAsk({ sessionId: `conv-1`, messageId: `m-1`, card: question as never })

    expect(executeState.calls).toBe(1)
    expect(executeState.params).toContain(`conv-1`)
    expect(executeState.params).toContain(`agent_message`)
    expect(executeState.params).toContain(`Your Assistant needs a decision`)
    expect(executeState.params).toContain(`Question: Ship it today?`)
    const [recipients, payload] = vi.mocked(sendToUsers).mock.calls[0]!
    expect(recipients.map((r) => r.userId)).toEqual([`owner`])
    expect(payload.data).toEqual({
      type: `agent_message`,
      sessionId: `conv-1`,
      teamId: `team-1`,
      teamSlug: `acme`,
      rootId: `conv-1`,
      // #EXP-1641: what the notification's actions answer.
      messageId: `m-1`,
      cardKind: `question`,
      options: `["yes","no"]`,
      custom: `1`,
      // #EXP-1815: the chat it stacks and clears under.
      thread: `session:conv-1`,
    })
  })

  it(`a chat root's plan: the session's title + needs you, the plan's first block`, async () => {
    selectResults.push([root])
    delivered()

    await notifySessionAsk({
      sessionId: `conv-1`,
      messageId: `m-1`,
      card: { kind: `plan`, pages: [{ title: `Migrate`, text: `1. Add\n\nLater`, pictures: [], question: null }] } as never,
    })

    const [, payload] = vi.mocked(sendToUsers).mock.calls[0]!
    expect(payload.title).toBe(`Fix the login needs you`)
    expect(payload.body).toBe(`Plan: Migrate`)
    expect(payload.data).toMatchObject({ messageId: `m-1`, cardKind: `plan`, planQuestions: `0` })
  })

  it(`a child's ask routes to its parent agent: no row, no push`, async () => {
    selectResults.push([{ ...root, id: `child`, parentId: `conv-1` }])

    await notifySessionAsk({ sessionId: `child`, messageId: `m-1`, card: question as never })

    expect(executeState.calls).toBe(0)
    expect(sendToUsers).not.toHaveBeenCalled()
  })

  it(`a SEALED question: only ciphertext reaches Postgres, logs and the push; the phone opens it`, async () => {
    const SECRET = `Should we rotate the prod database password tonight?`
    const tree = generateTreeKey()
    const sealedAskText = sealBody(tree.publicKey, 1, `Asks: ${SECRET}\nAnswer with …`)
    const card = sealCard(tree.publicKey, 1, { kind: `question`, question: SECRET })
    const logged: string[] = []
    const spies = ([`log`, `info`, `warn`, `error`, `debug`] as const).map((level) =>
      vi.spyOn(console, level).mockImplementation((...args: unknown[]) => {
        logged.push(args.map(String).join(` `))
      })
    )
    try {
      selectResults.push([root])
      delivered()

      await notifySessionAsk({ sessionId: `conv-1`, messageId: `m-1`, card: card as never, sealedAskText })

      expect(JSON.stringify(executeState.params)).not.toContain(SECRET)
      expect(executeState.params).toContain(`New message in a session`)
      const [, payload] = vi.mocked(sendToUsers).mock.calls[0]!
      expect(JSON.stringify(payload)).not.toContain(SECRET)
      expect(payload.body).toBe(`New message in a session`)
      expect(payload.data.sealedText).toBe(sealedAskText)
      expect(payload.data.rootId).toBe(`conv-1`)
      // #EXP-1641: a sealed card names only its kind; no option leaves in clear.
      expect(payload.data).toMatchObject({ messageId: `m-1`, cardKind: `question`, sealed: `1` })
      expect(payload.data.options).toBeUndefined()
      expect(logged.join(`\n`)).not.toContain(SECRET)
      // The phone holding the tree key shows the question; without it, the push body.
      const keys = new Map([[1, tree.secret]])
      expect(questionPushBody(payload.data, () => keys, payload.body!)).toBe(`Question: ${SECRET}`)
      expect(questionPushBody(payload.data, () => null, payload.body!)).toBe(`New message in a session`)
    } finally {
      for (const spy of spies) spy.mockRestore()
    }
  })

  it(`a sealed card without a sealed ask text: the generic copy, no sealedText`, async () => {
    const tree = generateTreeKey()
    selectResults.push([root])
    delivered()

    await notifySessionAsk({ sessionId: `conv-1`, messageId: `m-1`, card: sealCard(tree.publicKey, 1, question) as never, sealedAskText: `plaintext!` })

    const [, payload] = vi.mocked(sendToUsers).mock.calls[0]!
    expect(payload.body).toBe(`New message in a session`)
    expect(payload.data.sealedText).toBeUndefined()
  })
})

describe(`notifySessionBlocked — the run's owner gets a row and a push that route to the run`, () => {
  const blocked = {
    kind: `rate_limit`,
    agent: `claude`,
    window: `weekly`,
    resetsAt: null,
    since: `2026-09-19T00:00:00Z`,
  } as const

  const session = {
    id: `sess-1`,
    rootId: `sess-1`,
    title: null,
    userId: `owner`,
    teamId: `team-1`,
    teamSlug: `acme`,
    deviceId: `dev-1`,
    cli: `claude`,
    account: null,
  }

  it(`names the session by its title and pushes the session target`, async () => {
    selectResults.push([{ ...session, title: `Fix login` }])
    selectResults.push([]) // throttle: no recent wall
    // EXP-1341: a stored title names it before any lookup.
    selectResults.push([{ id: `owner` }]) // membership guard
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]
    selectResults.push([]) // push prefs: not muted

    await notifySessionBlocked(`sess-1`, blocked)

    expect(executeState.calls).toBe(1)
    const [recipients, payload] = vi.mocked(sendToUsers).mock.calls[0]!
    expect(recipients).toEqual([{ userId: `owner`, data: { notificationId: `n-1` } }])
    expect(payload).toMatchObject({
      title: `Fix login hit a rate limit`,
      body: `Rate limited`,
      data: { type: `session_blocked`, sessionId: `sess-1`, teamId: `team-1`, teamSlug: `acme` },
    })
  })

  it(`derives an untitled chat's name from its first issue, else Untitled`, async () => {
    selectResults.push([session])
    selectResults.push([]) // throttle
    // EXP-1341 session-title.json: the tree's links, then the input messages.
    selectResults.push([
      {
        sessionId: `sess-1`,
        issueId: `i-12`,
        sortOrder: 1,
        id: `i-12`,
        identifier: `EXP-12`,
        title: `Login bug`,
      },
    ])
    selectResults.push([])
    selectResults.push([{ id: `owner` }])
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]
    selectResults.push([])
    await notifySessionBlocked(`sess-1`, blocked)
    expect(vi.mocked(sendToUsers).mock.calls[0]![1].title).toBe(`#EXP-12 Login bug hit a rate limit`)

    vi.mocked(sendToUsers).mockClear()
    selectResults.push([session])
    selectResults.push([])
    selectResults.push([]) // links: none
    selectResults.push([]) // messages: none
    selectResults.push([{ id: `owner` }])
    selectResults.push([])
    await notifySessionBlocked(`sess-2`, blocked)
    expect(vi.mocked(sendToUsers).mock.calls[0]![1].title).toBe(`Untitled hit a rate limit`)
  })

  it(`writes nothing for an owner who left the team, and never throws`, async () => {
    selectResults.push([{ ...session, title: `Gone` }])
    selectResults.push([]) // throttle: no recent wall
    selectResults.push([]) // membership guard: gone
    await notifySessionBlocked(`sess-1`, blocked)
    expect(executeState.calls).toBe(0)
    expect(sendToUsers).not.toHaveBeenCalled()

    // A vanished run row is a no-op too.
    selectResults.push([])
    await expect(notifySessionBlocked(`sess-9`, blocked)).resolves.toBeUndefined()
  })

  // EXP-1005: at most one wall notification per PROFILE (device × agent ×
  // account) per owner per hour. The throttle query returns the owner's
  // recent session_blocked rows with their runs' profiles.
  describe(`the per-profile hourly throttle`, () => {
    const walled = { ...session }
    const minutesAgo = (m: number) => new Date(Date.now() - m * 60_000)

    function expectDelivered() {
      selectResults.push([]) // title: links
      selectResults.push([]) // title: input messages
      selectResults.push([{ id: `owner` }]) // membership guard
      executeState.rows = [{ id: `n-2`, user_id: `owner` }]
      selectResults.push([]) // push prefs
    }

    it(`a second wall on the same profile within the hour is not delivered`, async () => {
      selectResults.push([walled])
      selectResults.push([
        {
          createdAt: minutesAgo(20),
          deviceId: `dev-1`,
          cli: `claude`,
          account: null,
        },
      ])
      await notifySessionBlocked(`sess-2`, blocked)
      expect(executeState.calls).toBe(0)
      expect(sendToUsers).not.toHaveBeenCalled()
    })

    it(`a wall on another profile of the same device is delivered`, async () => {
      selectResults.push([{ ...walled, account: `work` }])
      selectResults.push([
        {
          createdAt: minutesAgo(5),
          deviceId: `dev-1`,
          cli: `claude`,
          account: null, // an unrecorded account
        },
        {
          createdAt: minutesAgo(5),
          deviceId: `dev-1`,
          cli: `codex`,
          account: `work`,
        },
      ])
      expectDelivered()
      await notifySessionBlocked(`sess-2`, blocked)
      expect(executeState.calls).toBe(1)
      expect(sendToUsers).toHaveBeenCalledTimes(1)
    })

    it(`an older wall past the hour is delivered again`, async () => {
      selectResults.push([walled])
      selectResults.push([
        {
          createdAt: minutesAgo(61),
          deviceId: `dev-1`,
          cli: `claude`,
          account: null,
        },
      ])
      expectDelivered()
      await notifySessionBlocked(`sess-2`, blocked)
      expect(executeState.calls).toBe(1)
      expect(sendToUsers).toHaveBeenCalledTimes(1)
    })
  })
})

// #EXP-1815 (notification-delivery.json SOURCE SWITCHES): the server mutes a
// session's row per its root's source before any delivery. Select order in
// notifySessionLeftover: session → membership → origin → source prefs →
// (insert) → push type prefs.
describe(`deliverToTeam — the source switches mute push, keep the row`, () => {
  const session = { id: `child-1`, rootId: `r1`, title: `Fix login`, userId: `owner`, teamId: `team-1`, teamSlug: `acme` }
  const origin = {
    rootId: `r1`,
    agentId: `a1`,
    agentRole: `assistant`,
    agentName: `Assistant`,
    startedByAgentId: null,
    startedByAgentRole: null,
    startedByAgentName: null,
  }

  it(`a muted Assistant: the row is written with pushed_at NULL, nothing is pushed`, async () => {
    selectResults.push([session])
    selectResults.push([{ id: `owner` }]) // membership guard
    selectResults.push([origin])
    selectResults.push([{ userId: `owner`, sourcePrefs: { assistant: false } }])
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]

    await notifySessionLeftover(`child-1`, `exp/leftover-1`)

    // The inbox row is still written (its pushed_at NULL comes from the
    // muted list bound into the insert).
    expect(executeState.calls).toBe(1)
    expect(sendToUsers).not.toHaveBeenCalled()
  })

  it(`an allowed team agent: the push names the chat's thread and the source`, async () => {
    selectResults.push([session])
    selectResults.push([{ id: `owner` }])
    selectResults.push([{ ...origin, agentId: `a2`, agentRole: `agent`, agentName: `Triage` }])
    selectResults.push([{ userId: `owner`, sourcePrefs: { assistant: false, agents: { a3: false } } }])
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]
    selectResults.push([]) // push type prefs

    await notifySessionLeftover(`child-1`, `exp/leftover-1`)

    const [recipients, payload] = vi.mocked(sendToUsers).mock.calls[0]!
    expect(recipients).toEqual([{ userId: `owner`, data: { notificationId: `n-1` } }])
    expect(payload.data).toMatchObject({
      type: `agent_message`,
      sessionId: `child-1`,
      thread: `session:r1`,
      source: `agent:a2`,
      sourceName: `Triage`,
    })
  })
})

// #EXP-2292 (notification-actions.json PAGED PLANS): a plan with exactly one
// single-pick question carries its options + id; anything else only counts.
describe(`notificationActionData`, () => {
  const page = (id: string, multi = false) => ({
    text: `Why`,
    question: { id, prompt: `Which?`, multi, options: [{ label: `Postgres` }, { label: `SQLite` }] },
  })
  it(`a paged plan with one question: its options and id`, () => {
    const card = { kind: `plan`, plan: `x`, title: `T`, pages: [{ text: `Intro` }, page(`db`)] } as never
    expect(notificationActionData(`m`, card, false)).toEqual({
      messageId: `m`,
      cardKind: `plan`,
      planQuestions: `1`,
      questionId: `db`,
      options: `["Postgres","SQLite"]`,
    })
  })
  it(`two questions or a multi-pick one: the count alone`, () => {
    const two = { kind: `plan`, plan: `x`, pages: [page(`a`), page(`b`)] } as never
    expect(notificationActionData(`m`, two, false)).toEqual({ messageId: `m`, cardKind: `plan`, planQuestions: `2` })
    const multi = { kind: `plan`, plan: `x`, pages: [page(`a`, true)] } as never
    expect(notificationActionData(`m`, multi, false)).toEqual({ messageId: `m`, cardKind: `plan`, planQuestions: `1` })
  })
  it(`a legacy plan without questions: zero`, () => {
    const card = { kind: `plan`, plan: `## Do\n1. it` } as never
    expect(notificationActionData(`m`, card, false)).toEqual({ messageId: `m`, cardKind: `plan`, planQuestions: `0` })
  })
})

describe(`notifyApp (#VAPP-356)`, () => {
  const send = async (title: string) => {
    selectResults.push([{ slug: `acme` }]) // team
    selectResults.push([{ id: `owner` }]) // membership guard
    executeState.rows = [{ id: `n-1`, user_id: `owner` }]
    const outcome = await notifyApp({ app: { id: `app-1`, name: `Ripped`, teamId: `team-1` }, senderUserId: `owner`, recipientIds: [`owner`], title, body: null, screen: `today`, params: { day: `1` }, actions: [] })
    expect(outcome.delivered).toEqual([`owner`])
    return vi.mocked(sendToUsers).mock.calls.at(-1)!
  }

  it(`pushes to the member, on the app's own thread and channel`, async () => {
    const [recipients, payload] = await send(`test push`)
    expect(recipients).toEqual([{ userId: `owner`, data: { notificationId: `n-1` } }])
    expect(payload).toEqual({
      title: `Ripped: test push`,
      body: ``,
      data: { type: `agent_message`, teamId: `team-1`, teamSlug: `acme`, thread: `app:app-1`, appId: `app-1`, appScreen: `today`, appParams: `{"day":"1"}`, source: `app:app-1`, sourceName: `Ripped` },
    })
  })

  it(`names the app once`, async () => {
    expect((await send(`Ripped: test push`))[1].title).toBe(`Ripped: test push`)
    expect((await send(`ripped: test push`))[1].title).toBe(`ripped: test push`)
    expect((await send(`Ripped again`))[1].title).toBe(`Ripped: Ripped again`)
  })
})
