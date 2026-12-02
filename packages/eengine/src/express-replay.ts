// #VAPP-317: replays every `fixtures/express-*.json` case against an
// `ExpressEngine` (the wasm build; scripts/express-wasm.test.ts). The same
// steps as the Rust (`crates/eengine-express/tests/replay.rs`), Kotlin and
// Swift replayers: build the request from the case, compare with `expect`.
import { describe, expect, test } from "bun:test"

import { readFileSync } from "node:fs"
import { join } from "node:path"

import { parseExact, type ExpressEngine } from "./express"

// Read as text: an imported JSON module would round the i64 bounds through a Double.
const fixture = (name: string): J => parseExact(readFileSync(join(import.meta.dir, `../fixtures/${name}`), `utf8`))
const actions = fixture(`express-actions.json`)
const check = fixture(`express-check.json`)
const grammar = fixture(`express-grammar.json`)
const log = fixture(`express-log.json`)
const pkg = fixture(`express-package.json`)
const values = fixture(`express-values.json`)

type J = Record<string, any>

/** Every key of `expect` matches the answer (`state: "unchanged"` = no state). */
const matches = (id: string, got: J, want: J) => {
  for (const [k, v] of Object.entries(want)) {
    if (k === `state` && v === `unchanged`) expect(got.state, `${id}: state changed`).toBeUndefined()
    else expect(got[k], `${id}: ${k}`).toEqual(v)
  }
}

/** The fixture's `base` with a case's `body` merged in (sections by name; `invariants` appended, `[]` clears). */
export const mergedBody = (base: J, body?: J): J => {
  const b = structuredClone(base)
  for (const [k, v] of Object.entries(body ?? {})) {
    if (k === `invariants`) b.invariants = (v as unknown[]).length === 0 ? [] : [...b.invariants, ...(v as unknown[])]
    else b[k] = { ...(b[k] ?? {}), ...(v as J) }
  }
  return b
}

const sortDiags = (list: { code: string; path: string }[]) =>
  [...list].sort((a, b) => (a.code < b.code ? -1 : a.code > b.code ? 1 : a.path < b.path ? -1 : a.path > b.path ? 1 : 0))

export const replayExpress = (engine: () => ExpressEngine) => {
  describe(`express fixtures through the engine`, () => {
    test(`express-package: envelope refusals`, () => {
      for (const c of pkg.envelopeCases as J[]) matches(c.id, engine().load(c.package, c.hostPortKinds ?? [`seq`, `app`]), c.expect)
    })

    test(`express-grammar: the lowered IR loads`, () => {
      for (const c of grammar.cases as J[]) expect(engine().parseIr(c.ir.body), c.id).toEqual({ ok: true })
    })

    test(`express-values: Decimal`, () => {
      for (const c of values.decimalCases as J[]) {
        expect(engine().decimal(c.a, c.op, c.b), c.id).toEqual(`value` in c ? { value: c.value } : { error: c.error })
      }
    })

    test(`express-values: CEL`, () => {
      for (const c of values.celCases as J[]) {
        const got = engine().eval({ records: values.shapes, expr: c.expr, env: c.env }) as J
        if (`error` in c.expect) expect(got, c.id).toEqual({ error: c.expect.error })
        else {
          expect(got.value, c.id).toEqual(c.expect.value)
          expect((got.type as string).replace(/\?$/, ``), `${c.id}: type`).toBe((c.expect.type as string).replace(/\?$/, ``))
        }
      }
    })

    test(`express-check: the checker's verdicts`, () => {
      let n = 0
      for (const list of [`typeCases`, `totalityCases`, `portCases`, `labelCases`, `syncCases`] as const) {
        for (const c of check[list] as J[]) {
          n++
          const req: J = { body: mergedBody(check.base, c.body), portKinds: check.portKinds }
          for (const k of [`uses`, `installed`, `grants`]) if (k in c) req[k] = c[k]
          const want: J = { ...c.expect }
          for (const k of [`errors`, `refused`, `warnings`]) if (k in want) want[k] = sortDiags(want[k])
          expect(engine().check(req as never), c.id).toEqual(want as never)
        }
      }
      expect(n).toBeGreaterThan(60)
    })

    test(`express-actions: one transaction per action`, () => {
      const base = structuredClone(check.base) as J
      Object.assign(base.ports, actions.extraPorts)
      Object.assign(base.actions, actions.extraActions)
      for (const c of actions.cases as J[]) {
        const inputs = (c.inputs ?? []) as J[]
        let next = 0
        const got = engine().run(
          { package: actions.package, body: mergedBody(base, c.body), portKinds: check.portKinds, state: c.state, invocation: c.invocation },
          (port, op, args) => {
            const i = inputs[next++]
            if (!i) throw new Error(`${c.id}: no recorded input for ${port}.${op}`)
            expect([i.port, i.op, i.args], `${c.id}: input`).toEqual([port, op, args])
            return `error` in i ? { error: i.error } : { result: i.result }
          },
        ) as J
        matches(c.id, got, c.expect)
        if (got.outcome === `committed`) expect(next, `${c.id}: every input consumed`).toBe(inputs.length)
      }
    })

    test(`express-actions: cross-app calls run inside the caller's transaction`, () => {
      const base = structuredClone(check.base) as J
      Object.assign(base.ports, actions.extraPorts)
      Object.assign(base.actions, actions.extraActions)
      for (const c of actions.crossAppCases as J[]) {
        // An import's `body: "base"` is the action cases' package.
        const imports = Object.fromEntries(Object.entries(c.imports as J).map(([b, i]) => [b, { ...i, body: i.body === `base` ? base : i.body }]))
        const got = engine().run(
          { package: c.callerPackage, body: actions.crossAppBody, portKinds: check.portKinds, state: c.state, imports, invocation: c.invocation },
          (port, op) => {
            throw new Error(`${c.id}: no recorded input for ${port}.${op}`)
          },
        ) as J
        matches(c.id, got, c.expect)
      }
    })

    test(`express-log: CVE, state roots, entry hashes`, () => {
      expect(engine().emptyRoot()).toBe(log.emptyRoot)
      for (const c of log.cveCases as J[]) expect(engine().cveHex(c.value), c.id).toBe(c.hex)
      for (const c of log.rootCases as J[]) expect(engine().root(c.records), c.id).toEqual({ leaves: c.leaves, root: c.root })
      for (const c of log.entryCases as J[]) expect(engine().entryHash(c.entry), c.id).toBe(c.entry.hash)
    })

    test(`a malformed request throws`, () => {
      expect(() => engine().check({} as never)).toThrow()
      expect(() => engine().decimal(`1`, `%` as never, `2`)).toThrow()
    })
  })
}
