// The fixtures are the contract; this TypeScript reference replays them
// (eagent-hub-core does the same in Rust, the server its own pure parts).
import { describe, expect, test } from "bun:test"

import { isValidId } from "@exp/ecore"
import reuse from "../fixtures/reuse.json" with { type: "json" }
import watchdog from "../fixtures/watchdog.json" with { type: "json" }
import { silentMinutes } from "./copy"
import { overlap, overlapWarning } from "./overlap"
import { startReplay, startReplayKey, startReplayOf, startReplayWarning } from "./start-replay"
import { lanes as lanesFixture, reduceLanes, saturated, EMPTY_LANES, type LaneEffect, type LaneEvent, type LaneState, type Saturated } from "./lanes"
import { cleanLiveSessionIds, reduce, reuseRefusal } from "./reduce"
import { replayScenarios, SCENARIOS } from "./suite"

replayScenarios(reduce)

describe(`reuse.json refusalCases`, () => {
  for (const entry of reuse.refusalCases) {
    test(entry.name, () =>
      expect(reuseRefusal(entry.root as never, entry.children, entry.now, entry.awaitsCaller ?? false)).toBe(entry.expected)
    )
  }
})

describe(`overlap.json cases`, () => {
  for (const entry of overlap.cases) {
    test(entry.name, () => expect(overlapWarning(entry.issues)).toBe(entry.expected))
  }
})

// #FEED-386: a retried new-root start returns the root it made.
describe(`start-replay.json cases`, () => {
  for (const entry of startReplay.keyCases) {
    test(`key: ${entry.name}`, () => {
      const a = startReplayKey(entry.a)
      expect(a).not.toBeNull()
      expect(a === startReplayKey(entry.b)).toBe(entry.same)
    })
  }
  for (const entry of startReplay.nullKeyCases) {
    test(`key: ${entry.name}`, () => expect(startReplayKey(entry.input)).toBeNull())
  }
  for (const entry of startReplay.cases) {
    test(entry.name, () => expect(startReplayOf(entry.start, entry.candidates, entry.now)).toBe(entry.expected))
  }
  test(`the warning names the root and the minutes`, () => {
    expect(startReplayWarning(`r1`, 0, 30_000)).toBe(startReplay.copy.replayed.replace(`{id}`, `r1`).replace(`{minutes}`, `1`))
    expect(startReplayWarning(`r1`, 0, 300_000)).toContain(`5 min ago`)
    expect(startReplayWarning(`r1`, 0, 300_000, true)).toMatch(/ Its brief stays sealed to the first try's key\.$/)
  })
})

describe(`watchdog.json pure cases`, () => {
  for (const entry of watchdog.silentCases) {
    test(`silent ${entry.alive} → ${entry.expected}`, () => expect(silentMinutes(entry.alive ?? NaN, entry.now)).toBe(entry.expected))
  }
  for (const entry of watchdog.liveIdCases) {
    test(`live ids ${JSON.stringify(entry.ids)}`, () => expect(cleanLiveSessionIds(entry.ids)).toEqual(entry.expected))
  }
})

test(`every id a fixture names follows eCore's id rule`, () => {
  const ids = new Set<string>()
  const walk = (value: unknown, key?: string) => {
    if (Array.isArray(value)) return value.forEach((item) => walk(item, key))
    if (value && typeof value === `object`) return Object.entries(value).forEach(([k, v]) => walk(v, k))
    if (typeof value === `string` && key && /^(id|sessionId|parentId|rootId|callerId|watcherId|freshId|deviceId|rootSessionId|agentId|messageId)$/.test(key)) ids.add(value)
  }
  walk(SCENARIOS)
  for (const id of ids) expect({ id, valid: isValidId(id) }).toEqual({ id, valid: true })
})

// #EXP-2582: the device job queue (fixtures/lanes.json).
describe(`lanes.json cases`, () => {
  for (const entry of lanesFixture.cases) {
    test(entry.name, () => {
      let state = EMPTY_LANES
      for (const step of entry.steps) {
        const out = reduceLanes(state, step.event as LaneEvent)
        expect(out.effects).toEqual(step.effects as LaneEffect[])
        expect(out.saturated).toBe(step.saturated as Saturated)
        expect(out.result).toEqual((step as { result?: unknown }).result as never)
        state = out.state
      }
      expect(state).toEqual(entry.expect as LaneState)
    })
  }
  for (const entry of lanesFixture.saturatedCases) {
    test(`saturated: ${entry.name}`, () => expect(saturated(entry.device)).toBe(entry.expected as Saturated))
  }
})
