// VAPP-311: the App Express / format 7 fixtures are the spec; `eengine-core`
// (VAPP-312) replays their cases. This checks they stay well formed and
// internally consistent, so the Rust, FFI and wasm replays read one contract.
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"

import actions from "../fixtures/express-actions.json" with { type: "json" }
import check from "../fixtures/express-check.json" with { type: "json" }
import grammar from "../fixtures/express-grammar.json" with { type: "json" }
import log from "../fixtures/express-log.json" with { type: "json" }
import pkg from "../fixtures/express-package.json" with { type: "json" }
import values from "../fixtures/express-values.json" with { type: "json" }

const files = { actions, check, grammar, log, package: pkg, values } as Record<string, Record<string, unknown>>

type Case = { id: string }
const caseLists = (fixture: Record<string, unknown>): [string, Case[]][] =>
  Object.entries(fixture).filter(([key, value]) => key.endsWith(`Cases`) || (key === `cases` && Array.isArray(value))) as [string, Case[]][]

describe(`express fixtures`, () => {
  for (const [name, fixture] of Object.entries(files)) {
    test(`${name}: a spec comment, engine 1, unique case ids`, () => {
      expect(typeof fixture.$comment).toBe(`string`)
      expect((fixture.$comment as string).startsWith(`VAPP-311`)).toBe(true)
      expect(fixture.engine).toBe(1)
      for (const [list, cases] of caseLists(fixture)) {
        const ids = cases.map((c) => c.id)
        expect(ids.every((id) => typeof id === `string` && id.length > 0)).toBe(true)
        expect(new Set(ids).size, list).toBe(ids.length)
      }
    })
  }

  test(`the spec indexes every fixture`, () => {
    const spec = readFileSync(join(import.meta.dir, `../../../docs/spec/apps.md`), `utf8`)
    for (const name of Object.keys(files)) expect(spec).toContain(`express-${name}.json`)
  })

  test(`the checker's code list is exactly the codes its cases use`, () => {
    const used = new Set<string>()
    for (const [, cases] of caseLists(check)) {
      for (const c of cases as unknown as { expect: Record<string, { code: string }[] | boolean> }[]) {
        for (const key of [`errors`, `refused`, `warnings`]) {
          const list = c.expect[key]
          if (Array.isArray(list)) for (const e of list) used.add(e.code)
        }
      }
    }
    expect([...used].sort()).toEqual(check.codes)
  })

  test(`checker cases answer exactly one verdict`, () => {
    for (const [, cases] of caseLists(check)) {
      for (const c of cases as unknown as { id: string; expect: Record<string, unknown> }[]) {
        const verdicts = [`ok`, `errors`, `refused`].filter((k) => k in c.expect)
        expect(verdicts, c.id).toHaveLength(1)
      }
    }
  })

  test(`the component kind is reserved, a provider runs outside the engine, and there is no pack kind`, () => {
    expect(pkg.kinds.component.loadable).toBe(false)
    expect(pkg.kinds.provider.loadable).toBe(false)
    expect(Object.keys(pkg.kinds).sort()).toEqual([`app`, `catalog`, `component`, `provider`])
    expect(pkg.schema.properties.kind.enum).toEqual([`app`, `catalog`, `component`, `provider`])
  })

  test(`only seq, app and ui (VAPP-315) are built-in port kinds; test kinds stay test kinds`, () => {
    expect(pkg.builtinPortKinds).toEqual([`seq`, `app`, `ui`])
    for (const [kind, def] of Object.entries(check.portKinds)) {
      const builtin = (def as { builtin?: boolean }).builtin === true
      expect(builtin || kind.startsWith(`test.`), kind).toBe(true)
    }
  })

  test(`action outcomes are complete`, () => {
    for (const c of actions.cases as unknown as { id: string; expect: Record<string, unknown> }[]) {
      const e = c.expect
      expect([`committed`, `rolledBack`, `refused`], c.id).toContain(e.outcome as string)
      if (e.outcome === `committed`) {
        for (const key of [`preRoot`, `postRoot`, `argsHash`]) expect(e[key] as string, `${c.id} ${key}`).toMatch(/^[0-9a-f]{64}$/)
        expect(Array.isArray(e.outbox), c.id).toBe(true)
        for (const o of e.outbox as { key: string }[]) expect(o.key).toMatch(/^[0-9a-f]{32}$/)
        for (const rows of Object.values(e.state as Record<string, { id: string }[]>)) {
          const ids = rows.map((r) => r.id)
          expect(ids, c.id).toEqual([...ids].sort())
        }
      } else {
        expect(e.state, c.id).toBe(`unchanged`)
        expect(typeof e.code, c.id).toBe(`string`)
      }
    }
  })

  test(`decimal cases are in the JSON form`, () => {
    const dec = new RegExp(values.jsonForms.Dec.pattern)
    for (const c of values.decimalCases as unknown as { a: string; b: string; value?: string; error?: string }[]) {
      expect(dec.test(c.a) && dec.test(c.b)).toBe(true)
      if (c.value === undefined) expect(typeof c.error).toBe(`string`)
      else expect(c.value).toMatch(dec)
    }
  })

  test(`the log chains its entries and the roots are hex`, () => {
    expect(log.entryCases[0].entry.prev).toBe(`0`.repeat(64))
    expect(log.entryCases[1].entry.prev).toBe(log.entryCases[0].entry.hash)
    expect(log.rootCases[0].root).toBe(log.emptyRoot)
    for (const c of log.rootCases) expect(c.root).toMatch(/^[0-9a-f]{64}$/)
  })

  test(`grammar cases lower to IR the package schema accepts at the top level`, () => {
    const allowed = new Set(Object.keys(pkg.schema.$defs.appBody.properties))
    for (const c of grammar.cases as unknown as { id: string; ir: { body: Record<string, unknown> } }[]) {
      for (const key of Object.keys(c.ir.body)) expect(allowed.has(key), `${c.id}: ${key}`).toBe(true)
    }
  })
})
