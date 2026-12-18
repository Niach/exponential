// @vitest-environment node
// #FEED-386 (packages/eagent/fixtures/start-replay.json): a retried new-root
// start from a session returns the root it STARTED; a person's start never.
import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

const { findStartReplay, startReplayDigest } = await import(`@/lib/sessions/start-replay`)

const NOW = new Date(`2026-12-17T12:00:00Z`)
const START = { teamId: `t1`, deviceId: `mac`, issueIds: [] as string[], text: `T` }
const DIGEST = startReplayDigest(START)!
const row = (over: Record<string, unknown> = {}) => ({
  id: `r1`,
  userId: `u1`,
  startedBySessionId: `s1`,
  digest: DIGEST,
  status: `queued`,
  createdAt: new Date(NOW.getTime() - 5 * 60_000).toISOString(),
  messageId: `m1`,
  ...over,
})
const executor = (rows: unknown[]) => {
  const execute = vi.fn(async () => ({ rows }))
  return { execute } as unknown as Parameters<typeof findStartReplay>[0] & { execute: typeof execute }
}
const args = { callerId: `s1`, userId: `u1`, teamId: `t1`, digest: DIGEST, sealed: false, now: NOW }

describe(`startReplayDigest`, () => {
  it(`is a sha256 hex, equal for a retried start and different for another choice`, () => {
    expect(DIGEST).toMatch(/^[0-9a-f]{64}$/)
    expect(startReplayDigest({ ...START })).toBe(DIGEST)
    expect(startReplayDigest({ ...START, model: `opus` })).not.toBe(DIGEST)
    expect(startReplayDigest({ ...START, deviceId: `pc` })).not.toBe(DIGEST)
  })
  it(`a sealed start without the gateway's startDigest has none`, () => {
    expect(startReplayDigest({ ...START, text: `exp-sealed:v1:AAAA` })).toBeNull()
    expect(startReplayDigest({ ...START, text: `exp-sealed:v1:AAAA`, startDigest: `a`.repeat(64) })).toMatch(/^[0-9a-f]{64}$/)
  })
})

describe(`findStartReplay`, () => {
  it(`returns the root the same caller started with the same start`, async () => {
    expect(await findStartReplay(executor([row()]), args)).toEqual({
      id: `r1`,
      status: `queued`,
      messageId: `m1`,
      warning: `You started r1 5 min ago with the same brief, so it was returned instead of starting a second session.`,
    })
  })

  it(`a root the caller only messaged is no replay`, async () => {
    // S sent {sessionId: R, text: "T"} into a teammate's fresh root R, then
    // starts {text: "T"} itself: R was started by someone else.
    expect(await findStartReplay(executor([row({ startedBySessionId: null, userId: `u2` })]), args)).toBeNull()
    expect(await findStartReplay(executor([row({ startedBySessionId: `s9` })]), args)).toBeNull()
  })

  it(`the caller's own root, another user or another start is no replay`, async () => {
    expect(await findStartReplay(executor([row({ id: `s1` })]), args)).toBeNull()
    expect(await findStartReplay(executor([row({ userId: `u2` })]), args)).toBeNull()
    expect(await findStartReplay(executor([row({ digest: startReplayDigest({ ...START, model: `opus` }) })]), args)).toBeNull()
  })

  it(`a sealed replay says its brief keeps the first try's key`, async () => {
    const hit = await findStartReplay(executor([row()]), { ...args, sealed: true })
    expect(hit?.warning).toMatch(/Its brief stays sealed to the first try's key\.$/)
  })

  it(`a person's start, or one without a digest, never looks`, async () => {
    const ex = executor([row()])
    expect(await findStartReplay(ex, { ...args, callerId: null })).toBeNull()
    expect(await findStartReplay(ex, { ...args, digest: null })).toBeNull()
    expect(ex.execute).not.toHaveBeenCalled()
  })
})
