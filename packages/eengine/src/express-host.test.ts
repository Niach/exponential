// #VAPP-324: src/express-host.ts replays every case of fixtures/express-host.json.
import { describe, expect, test } from "bun:test"
import fx from "../fixtures/express-host.json" with { type: "json" }
import { decText, hostArgs, hostChanges, hostState, hostView, kindName7, refOf, storedKind, uuidOf } from "./express-host"

const f = fx as any

describe(`express-host.json`, () => {
  for (const c of f.viewCases) test(`view ${c.id}`, () => expect(hostView(c.envelope) as unknown).toEqual(c.expect))
  for (const c of f.stateCases) test(`state ${c.id}`, () => expect(hostState({ body: f.body, rows: c.rows })).toEqual(c.expect))
  for (const c of f.changeCases) test(`changes ${c.id}`, () => expect(hostChanges({ app: f.app, body: f.body, rows: c.rows, post: c.post }) as unknown).toEqual(c.expect))
  for (const c of f.argsCases) test(`args ${c.id}`, () => expect(hostArgs({ body: f.body, action: c.action, args: c.args, ...(c.inputs ? { inputs: c.inputs } : {}) })).toEqual(c.expect))
  for (const c of f.decCases) test(`decText ${c.number}`, () => expect(decText(c.number)).toBe(c.expect))
  for (const c of f.storedKindCases) test(`storedKind ${c.kind}`, () => expect(storedKind(c.kind, c.stored)).toBe(c.expect))
})

test(`kindName7 is idempotent on PascalCase`, () => {
  for (const k of [`entry`, `time_entry`, `a1b`, `a__b`]) expect(kindName7(kindName7(k))).toBe(kindName7(k))
})

test(`ids round-trip`, () => {
  const u = `0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0`
  expect(uuidOf(refOf(u))).toBe(u)
  expect(refOf(`singleton`)).toBe(`singleton`)
})
