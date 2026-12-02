// VAPP-315: fill the `expect`s of fixtures/express-sign.json and
// fixtures/express-convert.json from the TS reference (exponential-ui
// src/host/envelope.ts, blake3.ts, convert6to7.ts). Review the diff: the
// fixtures are the contract the Rust core replays.
//
//   bun packages/eengine/scripts/generate-express-315.ts

import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { blake3, toHex } from "../../exponential-ui/src/host/blake3"
import { assetEntry, checkUses, envelopeHash, envelopeHashedBytes, signEnvelope, verifyEnvelope } from "../../exponential-ui/src/host/envelope"
import { convertPackage6 } from "../../exponential-ui/src/host/convert6to7"

const dir = join(import.meta.dir, `..`, `fixtures`)
const enc = new TextEncoder()
const hexBytes = (hex: string) => Uint8Array.from(hex.match(/../g)!, (h) => parseInt(h, 16))
const PREFIX = `exp.package.v1`

type J = Record<string, any>

/** Set `pointer` to `value` (null removes). */
function setPointer(doc: J, pointer: string, value: unknown) {
  const keys = pointer
    .split(`/`)
    .slice(1)
    .map((k) => k.replace(/~1/g, `/`).replace(/~0/g, `~`))
  let at: any = doc
  for (const k of keys.slice(0, -1)) at = at[k]
  const last = keys[keys.length - 1]
  if (value === null) delete at[last]
  else at[last] = value
}

export async function fillSign(fixture: J): Promise<J> {
  const seed = hexBytes(fixture.key.seed)
  for (const c of fixture.blake3Cases) {
    const bytes = typeof c.text === `string` ? enc.encode(c.text) : Uint8Array.from({ length: c.length }, (_, i) => i % 251)
    c.expect = toHex(blake3(bytes))
  }
  const signed: Record<string, J> = {}
  for (const c of fixture.signCases) {
    const assets = c.assets.map((a: J) => assetEntry(a.path, a.mime, enc.encode(a.text)))
    const env: J = { ...structuredClone(c.envelope), ...(assets.length ? { assets } : {}) }
    const s = await signEnvelope(env, seed)
    signed[c.id] = s
    c.expect = { assets, jcs: new TextDecoder().decode(envelopeHashedBytes(env)).slice(PREFIX.length), hash: s.hash, signature: s.signature }
  }
  for (const c of fixture.verifyCases) {
    const env = structuredClone(signed[c.from])
    for (const [pointer, value] of c.tamper) setPointer(env, pointer, value === `blake3:recompute` ? envelopeHash(env) : value)
    c.envelope = env
    const assets = c.assets ? Object.fromEntries(Object.entries(c.assets as Record<string, string>).map(([k, v]) => [k, enc.encode(v)])) : undefined
    c.expect = await verifyEnvelope(env, { assets, allowUnsigned: !!c.allowUnsigned })
  }
  for (const c of fixture.usesCases) c.expect = checkUses({ uses: c.uses }, c.installed)
  return fixture
}

export function fillConvert(fixture: J): J {
  for (const c of fixture.cases) c.expect = convertPackage6(c.input)
  return fixture
}

/** JSON with the fixture's style: 2 spaces. */
const write = (name: string, value: unknown) => writeFileSync(join(dir, name), `${JSON.stringify(value, null, 2)}\n`)

if (import.meta.main) {
  write(`express-sign.json`, await fillSign(JSON.parse(readFileSync(join(dir, `express-sign.json`), `utf8`))))
  write(`express-convert.json`, fillConvert(JSON.parse(readFileSync(join(dir, `express-convert.json`), `utf8`))))
}
