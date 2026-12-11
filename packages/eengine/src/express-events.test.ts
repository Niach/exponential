// #VAPP-347: src/express-events.ts replays every case of fixtures/express-events.json.
import { describe, expect, test } from "bun:test"
import fx from "../fixtures/express-events.json" with { type: "json" }
import * as E from "./express-events"

const f = fx as any

describe(`express-events.json`, () => {
  test(`limits`, () => expect(f.limits).toEqual(E.EVENTS_LIMITS))
  for (const c of f.nameCases) test(`name ${c.fn}`, () => expect((E as any)[c.fn](...c.args)).toBe(c.expect))
  for (const c of f.declareCases) test(`declare ${c.id}`, () => expect(E.eventDecls(c.body) as unknown).toEqual(c.expect))
  for (const c of f.emitCases) test(`emit ${c.id}`, () => expect(E.emitName({ slug: c.slug, body: c.body, name: c.emit.name, payload: c.emit.payload }) as unknown).toEqual(c.expect))
  for (const c of f.descriptorCases) test(`descriptors ${c.id}`, () => expect(E.appEventDescriptors({ slug: c.slug, body: c.body }) as unknown).toEqual(c.expect))
  for (const c of f.patternCases) test(`pattern ${c.pattern} ~ ${c.name}`, () => expect(E.patternMatches(c.pattern, c.name, c.slug)).toBe(c.expect))
  for (const c of f.matchCases) test(`match ${c.id}`, () => expect(E.matchHandlers({ app: { slug: c.slug }, body: c.body, event: c.event, params: c.params }) as unknown).toEqual(c.expect))
  for (const c of f.replayCases) test(`replay ${c.id}`, () => expect(E.replayHandlers({ app: { slug: c.slug }, body: c.body, cursor: c.cursor, events: c.events }) as unknown).toEqual(c.expect))
})
