import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-2335: every server kill names its path (the relay frame's `reason`,
// <= 32 chars, never `deleted` but for a delete), and the relay helpers
// cannot be called without one (typecheck). The relay is mocked: what it is
// handed is what the device logs.

const h = vi.hoisted(() => ({
  targets: [] as Array<{ id: string; deviceId: string; hostUserId: string }>,
  kills: [] as Array<{ sessionId: string; reason?: string }>,
  relayOn: true,
}))

vi.mock(`@/db/connection`, () => {
  const chain: Record<string, unknown> = {}
  for (const m of [`select`, `from`, `where`]) chain[m] = () => chain
  chain.orderBy = () => Promise.resolve(h.targets)
  return { db: chain }
})
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => (h.relayOn ? { url: `ws://relay.test`, secret: `s` } : null),
  relayPostNudge: async () => {},
  relayPostKill: async (_c: unknown, sessionId: string, _d: unknown, _f: unknown, reason?: string) => {
    h.kills.push({ sessionId, reason })
    return { delivered: true }
  },
}))

import { KILL_REASON_DELETED } from "@exp/domain-contract/held-gone"
import { MEMBER_SPACE } from "@exp/domain-contract/member-space"
import type { SpaceEndCause } from "@exp/domain-contract/member-space"

const {
  deviceReportedKillReason,
  END_LINES,
  hostedKillReason,
  KILL_REASON_MAX,
  KILL_REASONS,
  spaceKillReason,
} = await import(`@/lib/sessions/end-reasons`)
const { endKillReasons, relayKillDeletedBestEffort, relayKillSessionsBestEffort, relayKillTargets } = await import(
  `@/lib/sessions/lifecycle`
)
const { REPORT_REASONS } = await import(`@/lib/sessions/bus`)
const { finishEndedSpaces } = await import(`@/lib/spaces/end`)

const A = `0c5d1426-1111-4111-8111-111111111111`
const B = `427e08d0-2222-4222-8222-222222222222`
const target = (id: string) => ({ id, deviceId: `dev-${id.slice(0, 4)}`, hostUserId: `u1` })

beforeEach(() => {
  h.targets = []
  h.kills = []
  h.relayOn = true
})

describe(`kill reasons`, () => {
  const spaceCauses = MEMBER_SPACE.endCauses as SpaceEndCause[]
  const every = [
    ...Object.values(KILL_REASONS),
    deviceReportedKillReason(),
    ...Object.keys(REPORT_REASONS).map((reason) => deviceReportedKillReason(reason as keyof typeof REPORT_REASONS)),
    ...([`unshared`, `removed`, `dropped`, `admin`, `left`] as const).map(hostedKillReason),
    ...spaceCauses.flatMap((cause) => [spaceKillReason(cause), spaceKillReason(cause, `watchdog`)]),
    ...endKillReasons(A, [A, B]).values(),
  ]

  it(`fit the relay's cap and never say \`deleted\` (a device drops what it holds on that one)`, () => {
    expect(KILL_REASON_MAX).toBe(32)
    for (const reason of every) {
      expect(reason.length, reason).toBeLessThanOrEqual(KILL_REASON_MAX)
      expect(reason, reason).not.toBe(KILL_REASON_DELETED)
      expect(reason, reason).toMatch(/^[a-zA-Z0-9-]+$/)
    }
  })

  it(`name each path`, () => {
    expect(KILL_REASONS).toEqual({
      moved: `moved`,
      callEnded: `call-ended`,
      stoppedUnstarted: `stopped-unstarted`,
      starterDeleted: `starter-account-deleted`,
      hostDeleted: `host-account-deleted`,
      groupChatMove: `group-chat-move`,
      assistantDetached: `assistant-detached`,
      hostSignedOut: `host-signed-out`,
      agentRepository: `agent-repository`,
      memberLeft: `member-left`,
    })
    expect(deviceReportedKillReason()).toBe(`device-reported-gone`)
    expect(deviceReportedKillReason(null)).toBe(`device-reported-gone`)
    expect(deviceReportedKillReason(`stalled`)).toBe(`device-reported-stalled`)
    expect(hostedKillReason(`unshared`)).toBe(`share-withdrawn`)
    expect(hostedKillReason(`removed`)).toBe(`device-removed`)
    expect(hostedKillReason(`dropped`)).toBe(`share-dropped`)
    expect(hostedKillReason(`admin`)).toBe(`device-key-reset`)
    expect(hostedKillReason(`left`)).toBe(`left-team`)
    expect(spaceKillReason(`memberLeft`)).toBe(`space-memberLeft`)
    expect(spaceKillReason(`unshared`, `watchdog`)).toBe(`watchdog-space-unshared`)
  })

  it(`the server-only end lines name the cause`, () => {
    expect(END_LINES.starterDeleted).toBe(`Ended: the account that started this session was deleted.`)
    expect(END_LINES.hostDeleted).toBe(`Ended: the account of the machine this session ran on was deleted.`)
    expect(END_LINES.spaceEnded(`box`)).toBe(`Ended: your Assistant no longer runs on box.`)
    expect(END_LINES.assistantDetached(`box`)).toBe(`Ended: your Assistant now runs on box, where a new conversation starts.`)
  })
})

describe(`the relay kill helpers`, () => {
  it(`one reason for every kill`, async () => {
    h.targets = [target(A), target(B)]
    await relayKillSessionsBestEffort([A, B], KILL_REASONS.moved)
    expect(h.kills).toEqual([
      { sessionId: A, reason: `moved` },
      { sessionId: B, reason: `moved` },
    ])
  })

  it(`a reason per id, an id the map misses = \`ended\``, async () => {
    h.targets = [target(A), target(B)]
    await relayKillSessionsBestEffort([A, B], new Map([[A, KILL_REASONS.starterDeleted]]))
    expect(h.kills).toEqual([
      { sessionId: A, reason: `starter-account-deleted` },
      { sessionId: B, reason: `ended` },
    ])
  })

  it(`clips a reason to what the relay forwards (it drops a longer one whole)`, async () => {
    h.targets = [target(A)]
    await relayKillTargets([target(A)], `x`.repeat(40))
    expect(h.kills).toEqual([{ sessionId: A, reason: `x`.repeat(32) }])
  })

  it(`a delete still says \`deleted\``, async () => {
    await relayKillDeletedBestEffort([target(A)])
    expect(h.kills).toEqual([{ sessionId: A, reason: `deleted` }])
  })

  it(`nothing without a relay`, async () => {
    h.relayOn = false
    h.targets = [target(A)]
    await relayKillSessionsBestEffort([A], KILL_REASONS.callEnded)
    expect(h.kills).toEqual([])
  })
})

describe(`a member space's end`, () => {
  const ended = (cause: SpaceEndCause) => ({
    spaceId: `sp`,
    userId: `u1`,
    cause,
    label: `box`,
    hostUserId: ``,
    hostDeviceId: ``,
    rootId: null,
    kills: [target(A)],
  })

  it(`kills its trees naming the cause, the watchdog's pass too`, async () => {
    await finishEndedSpaces([ended(`picked`)])
    await finishEndedSpaces([ended(`accountDeleted`)], `watchdog`)
    expect(h.kills).toEqual([
      { sessionId: A, reason: `space-picked` },
      { sessionId: A, reason: `watchdog-space-accountDeleted` },
    ])
  })
})
