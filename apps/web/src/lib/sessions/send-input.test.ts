import { describe, expect, it } from "vitest"
import { parseSessionWatchSpec, sessionsConfigureInputSchema, sessionsSendInputSchema } from "@exp/db-schema/domain"

// EXP-849: `account` on a message (`sessionId`) is an account SWITCH and may
// ride alone; every other message still needs text or attachments.
const SESSION = `3f1c2b7a-5d4e-4f60-8a9b-0c1d2e3f4a5b`

describe(`sessionsSendInputSchema — a message`, () => {
  it(`takes an account alone (a switch, no text)`, () => {
    const parsed = sessionsSendInputSchema.safeParse({ sessionId: SESSION, account: `0a1b2c3d` })
    expect(parsed.success).toBe(true)
  })

  it(`takes an account with text`, () => {
    const parsed = sessionsSendInputSchema.safeParse({
      sessionId: SESSION,
      account: `0a1b2c3d`,
      text: `carry on`,
    })
    expect(parsed.success).toBe(true)
  })

  // EXP-1376: a model (or any runner pick) alone configures the session.
  it(`takes a model or another runner pick alone`, () => {
    for (const pick of [{ model: `opus` }, { effort: `high` }, { account: `0a1b2c3d`, model: `opus` }]) {
      expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, ...pick }).success).toBe(true)
    }
    // #EXP-2307: ultracode is gone (floor clients never send it): stripped, no pick.
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, ultracode: false }).success).toBe(false)
    // #NEW-14: plan mode is gone; a pre-S-3 client's planMode is stripped, no pick.
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, planMode: false }).success).toBe(false)
    // A stale client's blank model is no pick.
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, model: `` }).success).toBe(false)
  })

  it(`refuses a message with neither text, attachments, an answer nor an account`, () => {
    const parsed = sessionsSendInputSchema.safeParse({ sessionId: SESSION, text: `   ` })
    expect(parsed.success).toBe(false)
    expect(parsed.error?.issues[0]?.message).toBe(
      `a message needs text, attachments, issues, an answer, an account, a runner pick or a device`
    )
  })

  // NEW-1: the bus's answer op and the watch list.
  it(`takes an answer alone on a message, never on a start`, () => {
    expect(
      sessionsSendInputSchema.safeParse({ sessionId: SESSION, answer: { answers: [`Yes`] } }).success
    ).toBe(true)
    expect(
      sessionsSendInputSchema.safeParse({
        sessionId: SESSION,
        answer: { decision: `approved`, answers: { q1: [`A`] }, feedback: `go` },
      }).success
    ).toBe(true)
    const start = sessionsSendInputSchema.safeParse({ text: `go`, answer: { answer: `x` } })
    expect(start.success).toBe(false)
    expect(start.error?.issues.map((issue) => issue.message)).toContain(
      `an answer goes to a session (sessionId)`
    )
  })

  it(`takes wakeOn alone (a watch), on a message and as a bare call`, () => {
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, wakeOn: [SESSION] }).success).toBe(true)
    expect(sessionsSendInputSchema.safeParse({ wakeOn: [SESSION] }).success).toBe(true)
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, wakeOn: [] }).success).toBe(false)
  })

  it(`#NEW-49: wakeOn takes event watches and -<id> cancels; anything else is refused`, () => {
    const ok = (entry: string) => sessionsSendInputSchema.safeParse({ wakeOn: [entry] }).success
    for (const entry of [`pr:1130`, `pr:#1130`, `pr:org/repo#1130:closed`, `pr:1130:checks`, `issue:EXP-12`, `issue:EXP-12:In Review`, `at:2026-11-16T14:30:00Z`, `at:2026-11-16T14:30:00+01:00`, `-${SESSION}`]) {
      expect(ok(entry), entry).toBe(true)
    }
    for (const entry of [`pr:`, `pr:abc`, `issue:`, `at:2026-11-16T14:30:00`, `at:soon`, `-nope`, `soon`, `EXP-12`]) {
      expect(ok(entry), entry).toBe(false)
    }
    expect(parseSessionWatchSpec(`pr:org/repo#7:closed`)).toEqual({ kind: `pr`, ref: `org/repo#7`, on: `closed` })
    expect(parseSessionWatchSpec(`issue:exp-12:Done`)).toEqual({ kind: `issue`, ref: `exp-12`, status: `Done` })
    expect(parseSessionWatchSpec(`at:2026-11-16T15:30:00+01:00`)).toEqual({ kind: `at`, at: `2026-11-16T14:30:00.000Z` })
    expect(parseSessionWatchSpec(SESSION.toUpperCase())).toEqual({ kind: `session`, id: SESSION })
    // #EXP-2582: a lane grant (eagent lanes.json), the four classes only.
    expect(parseSessionWatchSpec(`lane:Heavy`)).toEqual({ kind: `lane`, lane: `heavy` })
    expect(parseSessionWatchSpec(`lane:gpu`)).toBeNull()
  })

  it(`takes a device alone (EXP-1252: a move), with an account too`, () => {
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, deviceId: `dev-b` }).success).toBe(true)
    expect(
      sessionsSendInputSchema.safeParse({ sessionId: SESSION, deviceId: `dev-b`, account: `p1` }).success
    ).toBe(true)
  })

  it(`refuses an empty account id`, () => {
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, account: `` }).success).toBe(false)
  })
})

// NEW-1: the `/btw` aside is gone; an unknown key is stripped, never refused.
describe(`sessionsSendInputSchema — no asides`, () => {
  it(`strips a legacy aside flag and starts a plain child`, () => {
    const parsed = sessionsSendInputSchema.safeParse({ parentId: SESSION, text: `why?`, aside: true })
    expect(parsed.success).toBe(true)
    expect(parsed.data && `aside` in parsed.data).toBe(false)
  })
})

describe(`sessionsConfigureInputSchema (EXP-1334)`, () => {
  it(`takes any one option, a null effort included`, () => {
    for (const option of [
      { effort: null },
      { effort: `high` },
      { computerUse: true },
      { mcpServerIds: [] },
      { skillIds: [] },
    ]) {
      expect(sessionsConfigureInputSchema.safeParse({ sessionId: SESSION, ...option }).success).toBe(true)
    }
  })

  it(`refuses nothing to configure and a non-uuid MCP pick`, () => {
    expect(sessionsConfigureInputSchema.safeParse({ sessionId: SESSION }).success).toBe(false)
    expect(sessionsConfigureInputSchema.safeParse({ sessionId: SESSION, planMode: true }).success).toBe(false)
    expect(
      sessionsConfigureInputSchema.safeParse({ sessionId: SESSION, mcpServerIds: [`linear`] }).success
    ).toBe(false)
  })
})

describe(`sessionsConfigureInputSchema model (EXP-1334)`, () => {
  it(`takes a model alone, never a blank one`, () => {
    expect(sessionsConfigureInputSchema.safeParse({ sessionId: SESSION, model: `opus` }).success).toBe(true)
    expect(sessionsConfigureInputSchema.safeParse({ sessionId: SESSION, model: `` }).success).toBe(false)
  })
})

// EXP-1341/NEW-1: `name` names a NEW session; `issueIds` = a child's own rows
// or a message's forward.
describe(`sessionsSendInputSchema — name and issues`, () => {
  const ISSUE = `7e1c2b7a-5d4e-4f60-8a9b-0c1d2e3f4a5b`

  it(`takes a name on a new root and on a child`, () => {
    expect(sessionsSendInputSchema.safeParse({ text: `go`, name: `Perf pass` }).success).toBe(true)
    expect(
      sessionsSendInputSchema.safeParse({ parentId: SESSION, text: `go`, name: `Perf pass` }).success
    ).toBe(true)
  })

  it(`refuses a name on a message, on an agent, and a blank one`, () => {
    const cases: Array<[unknown, string]> = [
      [{ sessionId: SESSION, text: `go`, name: `x` }, `a name is for a new session`],
      [
        { agentId: `11111111-1111-4111-8111-111111111111`, text: `hi`, name: `x` },
        `a message to an agent takes no root facets`,
      ],
    ]
    for (const [input, message] of cases) {
      const parsed = sessionsSendInputSchema.safeParse(input)
      expect(parsed.success).toBe(false)
      expect(parsed.error?.issues.map((issue) => issue.message)).toContain(message)
    }
    expect(sessionsSendInputSchema.safeParse({ text: `go`, name: `   ` }).success).toBe(false)
  })

  it(`takes issueIds on a child (its rows) and on a message (forwarded, even alone)`, () => {
    expect(
      sessionsSendInputSchema.safeParse({ parentId: SESSION, text: `go`, issueIds: [ISSUE] }).success
    ).toBe(true)
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, issueIds: [ISSUE] }).success).toBe(true)
  })
})

describe(`skillIds (#EXP-1656)`, () => {
  const ids = (n: number) => Array.from({ length: n }, (_, i) => `00000000-0000-4000-8000-${String(i).padStart(12, `0`)}`)
  it(`a pick alone configures a session, at most 20, uuids only`, () => {
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, skillIds: ids(20) }).success).toBe(true)
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, skillIds: ids(21) }).success).toBe(false)
    expect(sessionsSendInputSchema.safeParse({ sessionId: SESSION, skillIds: [`review`] }).success).toBe(false)
    expect(sessionsConfigureInputSchema.safeParse({ sessionId: SESSION, skillIds: ids(21) }).success).toBe(false)
  })
})

describe(`via (#ARC-66)`, () => {
  const AGENT = `00000000-0000-4000-8000-000000000001`
  it(`marks a message spoken on an ARC; nothing else`, () => {
    expect(sessionsSendInputSchema.parse({ agentId: AGENT, text: `What's next?`, via: `arc` }).via).toBe(`arc`)
    expect(sessionsSendInputSchema.parse({ agentId: AGENT, text: `What's next?` }).via).toBeUndefined()
    expect(sessionsSendInputSchema.safeParse({ agentId: AGENT, text: `What's next?`, via: `phone` }).success).toBe(false)
  })
})

// #EXP-2969: a text or an answer that is an envelope with files names 25
// files and a poster for each; every other cap is what it was.
describe(`attachment caps`, () => {
  const ids = (count: number) => Array.from({ length: count }, () => crypto.randomUUID())
  const issues = (input: object) =>
    sessionsSendInputSchema.safeParse({ sessionId: SESSION, ...input }).error?.issues.map(({ code, path, message }) => ({ code, path, message })) ?? []
  const tooMany = (path: string[], max: number) => [
    { code: `too_big`, path, message: `Too big: expected array to have <=${max} items` },
  ]

  it(`25 files on a message, 8 on an answer`, () => {
    for (const text of [`look`, `exp-sealed:v1:1:AAAA`]) {
      expect(issues({ text, attachmentIds: ids(25) })).toEqual([])
      expect(issues({ text, attachmentIds: ids(26) })).toEqual(tooMany([`attachmentIds`], 25))
    }
    for (const answer of [{ answer: `Yes` }, { sealedCard: { kind: `question`, sealed: `v1:1:AAAA` } }]) {
      expect(issues({ answer: { ...answer, attachmentIds: ids(8) } })).toEqual([])
      expect(issues({ answer: { ...answer, attachmentIds: ids(9) } })).toEqual(tooMany([`answer`, `attachmentIds`], 8))
    }
  })

  it(`50 encrypted ones`, () => {
    const sealedCard = { kind: `question`, sealed: `v2:1:AAAA` }
    for (const count of [50, 51]) {
      const path = count > 50
      expect(issues({ rootId: SESSION, text: `exp-sealed:v2:1:AAAA`, attachmentIds: ids(count) })).toEqual(path ? tooMany([`attachmentIds`], 50) : [])
      expect(issues({ answer: { sealedCard, attachmentIds: ids(count) } })).toEqual(path ? tooMany([`answer`, `attachmentIds`], 50) : [])
    }
  })

  it(`a longer text only for an envelope with files`, () => {
    const long = `A`.repeat(80_000)
    expect(issues({ text: `exp-sealed:v1:1:${long}` }).map((issue) => issue.message)).toContain(`text is too long`)
    expect(issues({ rootId: SESSION, text: `exp-sealed:v2:1:${long}` })).toEqual([])
    expect(issues({ text: long }).map((issue) => issue.message)).toContain(`text is too long`)
  })
})
