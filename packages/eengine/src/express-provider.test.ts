// EXP-2784: express-provider.json, the body of a `provider` package. The
// runtime that loads one is Rust (apps/desktop/crates/eengine-provider,
// tests/fixture.rs replays every case, the script checks need Rhai); this
// replays what needs no script: the envelope refusal of every SDK reader,
// the first four refusals (notForProviders, uiBlockWithoutPort,
// unknownPort, the schema's `ir`)
// and the fixture's own consistency.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/express-provider.json" with { type: "json" }
import { checkEnvelope, schemaViolation } from "../../exponential-ui/src/host/package7"

type J = Record<string, any>
const fx = fixture as J

/** RFC 7396 merge patch (null deletes). */
const mergePatch = (target: unknown, patch: unknown): unknown => {
  if (patch === null || typeof patch !== `object` || Array.isArray(patch)) return patch
  const out: J = target !== null && typeof target === `object` && !Array.isArray(target) ? { ...(target as J) } : {}
  for (const [k, v] of Object.entries(patch as J)) {
    if (v === null) delete out[k]
    else out[k] = mergePatch(out[k], v)
  }
  return out
}

/** notForProviders, uiBlockWithoutPort, unknownPort, then the schema (`ir`); null = passes those. */
const precheck = (body: J, envelope: J = {}): { refused: string; detail: string } | null => {
  for (const field of [`requires`, `uses`]) if (Array.isArray(envelope[field]) && envelope[field].length > 0) return { refused: `notForProviders`, detail: field }
  const ports = Object.entries((body.ports ?? {}) as J).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
  const hasUi = ports.some(([, p]) => p?.kind === fx.ui.portKind)
  for (const key of fx.ui.bodyKeys as string[]) if (key in body && !hasUi) return { refused: `uiBlockWithoutPort`, detail: `/body/${key}` }
  for (const [name, p] of ports) if (typeof p?.kind === `string` && !(p.kind in fx.hostPorts)) return { refused: `unknownPort`, detail: name }
  const hit = schemaViolation(fx.schema, body, `/body`)
  return hit === null ? null : { refused: `ir`, detail: hit }
}

describe(`express-provider.json`, () => {
  test(`every SDK reader refuses the kind (kindNotLoadable)`, () => {
    const env = { format: `exponential-app`, version: 7, kind: `provider`, id: fx.base.id, packageVersion: `1.0.0`, engine: 1, name: `Demo`, body: fx.base.body }
    expect(checkEnvelope(env)).toEqual({ refused: `kindNotLoadable` })
  })

  test(`the ui port is a dangerous group and reads only`, () => {
    expect(fx.groups[fx.hostPorts.ui.allowedGroups[0]].dangerous).toBe(true)
    expect(fx.hostPorts.ui.class).toBe(`read`)
    expect(fx.schema.properties.locators.additionalProperties.properties.role.enum).toEqual(fx.ui.roles)
  })

  test(`ids are unique, every code has a case, every expect names a code`, () => {
    const ids = (fx.cases as J[]).map((c) => c.id)
    expect(new Set(ids).size).toBe(ids.length)
    const used = new Set((fx.cases as J[]).map((c) => c.expect.refused).filter(Boolean))
    expect([...used].every((c) => fx.codes.includes(c))).toBe(true)
    expect(fx.codes.every((c: string) => used.has(c))).toBe(true)
  })

  for (const c of fx.cases as J[])
    test(c.id, () => {
      const body = mergePatch(fx.base.body, c.patch ?? {}) as J
      const got = precheck(body, c.envelope)
      const order = fx.codes as string[]
      if (got !== null) expect(got).toEqual(c.expect)
      else if (c.expect.refused === `ir`) expect(c.expect.detail.startsWith(`/body/interface/`)).toBe(true) // a format 7 type, checked in Rust
      else if (c.expect.refused) expect(order.indexOf(c.expect.refused)).toBeGreaterThan(order.indexOf(`ir`))
      else expect(c.expect.ok).toBe(true)
    })
})
