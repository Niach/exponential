// The fixtures are the contract; every mirror replays them.
import { describe, expect, test } from "bun:test"

import appRecords from "@exp/domain-contract/fixtures/app-records.json" with { type: "json" }

import lifecycle from "../fixtures/lifecycle.json" with { type: "json" }
import outbox from "../fixtures/outbox.json" with { type: "json" }
import providers from "../fixtures/providers.json" with { type: "json" }
import {
  engineRecordRefusal,
  engineViewer,
  lifecycleStep,
  networkAllows,
  outboxMode,
  outboxRows,
  STOPPED,
  validateHostConfig,
  type EngineIdentity,
  type LifecycleEvent,
  type LifecycleState,
} from "./index"

describe(`lifecycle`, () => {
  for (const c of lifecycle.cases) {
    test(c.name, () => {
      let state: LifecycleState = STOPPED
      for (const step of c.steps) {
        const next = lifecycleStep(state, step.event as LifecycleEvent, { pkg: lifecycle.package, lastScreen: c.lastScreen })
        expect(next.effects).toEqual(step.effects as never)
        expect(next.state).toEqual(step.state as LifecycleState)
        state = next.state
      }
    })
  }
})

describe(`providers`, () => {
  for (const c of providers.validateCases) {
    test(`validate: ${c.name}`, () => expect(validateHostConfig(c.config)).toEqual(c.expected as never))
  }
  for (const [host, config] of Object.entries(providers.hosts)) {
    test(`host ${host} passes`, () => expect(validateHostConfig(config)).toEqual([]))
  }
  for (const c of providers.identityCases) {
    test(`identity: ${c.name}`, () => {
      const identity = c.identity as EngineIdentity
      expect(engineViewer(identity)).toEqual(c.expected.viewer as never)
      expect(engineRecordRefusal(identity, c.policy as never, c.op as never, c.row)).toBe(c.expected.refusal)
    })
  }
  for (const c of providers.networkCases) {
    test(`network ${c.policy} ${c.target} ${c.declared}`, () => expect(networkAllows(c.policy as never, c.target as never, c.declared)).toEqual(c.expected))
  }
})

describe(`outbox`, () => {
  test(`the $ref names O1's section`, () => {
    expect(outbox.$ref).toBe(`../../domain-contract/fixtures/app-records.json#/outbox`)
    expect(appRecords.outbox.rowsCases.length).toBeGreaterThan(0)
  })
  test(`O1's rows replay through the Engine's re-export`, () => {
    for (const c of appRecords.outbox.rowsCases) expect(outboxRows(c.rows as never, c.entries as never, c.me)).toEqual(c.expected as never)
  })
  for (const c of outbox.modeCases) test(`mode: ${c.name}`, () => expect(outboxMode(c.sync)).toBe(c.expected as never))
})
