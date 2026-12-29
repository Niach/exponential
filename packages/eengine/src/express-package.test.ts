// VAPP-315: the format 7 envelope (express-package.json `envelopeCases`), its
// bytes (express-sign.json) and the 6 -> 7 converter (express-convert.json),
// replayed against the TS reference in exponential-ui src/host/. The Rust core
// replays the same files (eui-core tests/express_envelope.rs).
import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"

import pkg from "../fixtures/express-package.json" with { type: "json" }
import ports from "../fixtures/ports.json" with { type: "json" }
import host from "../../exponential-ui/catalog/host.json" with { type: "json" }
import devicePorts from "../fixtures/device-ports.json" with { type: "json" }
import values from "../fixtures/express-values.json" with { type: "json" }
import schemaCopy from "../../exponential-ui/src/host/format7-schema.json" with { type: "json" }
import {
  BUILTIN_PORT_KINDS,
  CAPABILITY_PORT_KINDS,
  CAPABILITY_SCOPE_TOOLS,
  CAPABILITY_UNMAPPED,
  PACKAGE_HASH_PATTERN,
  PACKAGE_ID_PATTERN,
  STDLIB_FUNCTIONS,
  checkEnvelope,
  convertPackage6,
  readEnvelope,
  signEnvelope,
} from "../../exponential-ui/src/host/package7"
import { fillConvert, fillSign } from "../scripts/generate-express-315"

const read = (name: string) => JSON.parse(readFileSync(join(import.meta.dir, `..`, `fixtures`, name), `utf8`))

describe(`express-package.json envelopeCases`, () => {
  test(`the SDK's schema copy is the fixture's`, () => {
    expect(schemaCopy).toEqual(pkg.schema)
  })
  test(`constants`, () => {
    expect(PACKAGE_ID_PATTERN.source).toBe(pkg.idPattern)
    expect(PACKAGE_HASH_PATTERN.source).toBe(pkg.hashPattern)
    expect(BUILTIN_PORT_KINDS).toEqual(pkg.builtinPortKinds)
  })
  for (const c of pkg.envelopeCases as { id: string; package: unknown; hostPortKinds?: string[]; expect: Record<string, unknown> }[])
    test(c.id, () => {
      expect(checkEnvelope(c.package, c.hostPortKinds ? { portKinds: c.hostPortKinds } : {})).toEqual(c.expect as never)
    })
})

describe(`express-sign.json`, () => {
  test(`every expect is what the reference answers`, async () => {
    const fixture = read(`express-sign.json`)
    expect(await fillSign(structuredClone(fixture))).toEqual(fixture)
  })
  test(`a signed envelope reads; a tampered one does not`, async () => {
    const seed = Uint8Array.from(read(`express-sign.json`).key.seed.match(/../g), (h: string) => parseInt(h, 16))
    const env = await signEnvelope({ format: `exponential-app`, version: 7, kind: `app`, id: `notes`, packageVersion: `1.0.0`, engine: 1, name: `Notes`, body: {} }, seed)
    const ok = await readEnvelope(env)
    expect(`ok` in ok && ok.verification.status).toBe(`valid`)
    expect(await readEnvelope({ ...env, name: `Other` })).toEqual({ refused: `hash` })
    expect(await readEnvelope({ ...env, version: 6 })).toEqual({ refused: `version` })
  })
})

describe(`express-convert.json`, () => {
  test(`every expect is what the converter answers`, () => {
    const fixture = read(`express-convert.json`)
    expect(fillConvert(structuredClone(fixture))).toEqual(fixture)
  })
  test(`every converted envelope passes the envelope checks`, () => {
    for (const c of read(`express-convert.json`).cases) {
      const env = c.expect.envelope
      const checked = checkEnvelope(env)
      // A non-SemVer format 6 version stays as written (and is reported).
      if (c.expect.issues.some((i: { code: string }) => i.code === `packageVersion`)) expect(checked).toEqual({ refused: `packageVersion` })
      else expect(checked, c.id).toEqual({ ok: true })
    }
  })
  test(`the capability tables are device-ports.json's tools and ports.json's capabilityPorts`, () => {
    const mapped = ports.capabilityPorts as { kinds: Record<string, string>; unmapped: unknown }
    expect(CAPABILITY_PORT_KINDS).toEqual(mapped.kinds as never)
    expect(CAPABILITY_UNMAPPED).toEqual(mapped.unmapped as never)
    const names = Object.entries(CAPABILITY_SCOPE_TOOLS).flatMap(([scope, tools]) => tools.map((t) => [scope.split(`.`)[0]!, t] as const))
    const tools = devicePorts.tools.map((t) => t.name)
    for (const name of tools) expect(names.map(([cap, t]) => `${cap}_${t}`), name).toContain(name)
    for (const [cap] of names) expect(cap in CAPABILITY_PORT_KINDS || cap in CAPABILITY_UNMAPPED, cap).toBe(true)
  })
  test(`every scope of genUI's host.json is in the converter's table`, () => {
    for (const scope of host.package.capabilities.scopes) expect(Object.keys(CAPABILITY_SCOPE_TOOLS), scope).toContain(scope)
  })
  test(`the stdlib names are express-values.json's`, () => {
    // orElse + coalesce land in express-values.json with eengine-core (#3826).
    expect([...STDLIB_FUNCTIONS].sort()).toEqual([...new Set([...values.stdlib.map((s) => s.name).filter((n) => /^[a-z]/.test(n) && n !== `in`), `orElse`, `coalesce`])].sort())
  })
  test(`the committed format 7 samples are the converter's output`, () => {
    const root = join(import.meta.dir, `..`, `..`, `..`, `samples`, `apps`)
    for (const id of [`crm`, `leave-planner`, `standup`, `time-tracker`]) {
      const converted = convertPackage6({ file: JSON.parse(readFileSync(join(root, `${id}.app.json`), `utf8`)) })
      const committed = JSON.parse(readFileSync(join(root, `v7`, id, `package.json`), `utf8`))
      const { hash: _h, signature: _s, ...unsigned } = committed
      expect(unsigned, id).toEqual(converted.envelope)
      for (const [path, text] of Object.entries(converted.assets)) expect(readFileSync(join(root, `v7`, id, path), `utf8`)).toBe(text)
    }
  })
})
