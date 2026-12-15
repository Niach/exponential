// VAPP-315 (epic VAPP-310, docs/spec/apps.md Part I A3): THE FORMAT 7
// PACKAGE ENVELOPE. One envelope for every kind (`app`, `catalog`,
// `component` reserved), its load refusals in the spec's order
// (packages/eengine/fixtures/express-package.json `envelopeCases`), the
// content address (`hash` = blake3 over "exp.package.v1" + RFC 8785 JCS of
// the envelope without `hash` and `signature`), assets covered by their own
// blake3 entries, `uses` pinned by hash, and Ed25519 over the 32 hash bytes
// (express-sign.json). The Rust core mirrors it (`host/envelope.rs`).

import { blake3, blake3Hash, toHex } from "./blake3"
import { base64UrlDecode, base64UrlEncode, canonicalJson } from "./signature"
import schema from "./format7-schema.json" with { type: "json" }

export const ENVELOPE_FORMAT = `exponential-app`
export const ENVELOPE_VERSION = 7
/** The engine (stdlib + semantics) this host runs. */
export const ENGINE_VERSION = 1
export const PACKAGE_HASH_DOMAIN = `exp.package.v1`
export const PACKAGE_ID_PATTERN = /^[a-z][a-z0-9-]{0,63}$/
export const PACKAGE_HASH_PATTERN = /^blake3:[0-9a-f]{64}$/
/** `provider` (EXP-2784) runs only in a desktop provider runtime: this reader refuses it like `component`. */
export const PACKAGE_KINDS: Readonly<Record<string, { loadable: boolean }>> = { app: { loadable: true }, catalog: { loadable: true }, component: { loadable: false }, provider: { loadable: false } }
/** The port kinds every engine 1 host has (express-package.json `builtinPortKinds`). */
export const BUILTIN_PORT_KINDS: readonly string[] = [`seq`, `app`, `ui`]
const SEMVER = /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$/

export interface EnvelopeAsset {
  path: string
  mime: string
  size: number
  hash: string
}

export interface EnvelopeUse {
  kind: `app` | `catalog`
  id: string
  major: number
  hash: string
}

export interface EnvelopeSignature {
  alg: `ed25519`
  /** The 32-byte public key, unpadded base64url. */
  key: string
  /** The 64-byte signature over the 32 hash bytes, unpadded base64url. */
  sig: string
}

export interface PackageEnvelope {
  format: typeof ENVELOPE_FORMAT
  version: typeof ENVELOPE_VERSION
  kind: `app` | `catalog` | `component` | `provider`
  id: string
  packageVersion: string
  engine: number
  name: string
  description?: string
  icon?: Record<string, unknown>
  requires?: string[]
  uses?: EnvelopeUse[]
  assets?: EnvelopeAsset[]
  body: Record<string, unknown>
  hash?: string
  signature?: EnvelopeSignature
}

export type EnvelopeCheck = { ok: true } | { refused: string; detail?: string }

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)
const escape = (key: string) => key.replace(/~/g, `~0`).replace(/\//g, `~1`)

/** A relative asset path: no leading `/`, no `\`, no empty, `.` or `..` segment. */
export function assetPathValid(path: unknown): boolean {
  if (typeof path !== `string` || !path || path.length > 200 || path.includes(`\\`)) return false
  return path.split(`/`).every((s) => s !== `` && s !== `.` && s !== `..`)
}

// ---- the IR schema (a draft 2020-12 subset: what format7-schema.json uses) ----

type Schema = Record<string, unknown>
const DEFS = (schema as Schema).$defs as Record<string, Schema>

function typeOk(type: string, v: unknown): boolean {
  switch (type) {
    case `object`:
      return isObject(v)
    case `array`:
      return Array.isArray(v)
    case `string`:
      return typeof v === `string`
    case `integer`:
      return typeof v === `number` && Number.isInteger(v)
    case `number`:
      return typeof v === `number`
    case `boolean`:
      return typeof v === `boolean`
    case `null`:
      return v === null
  }
  return false
}

const codePoints = (s: string) => [...s].length

/** The JSON pointer of the FIRST place `value` breaks `s` (instance document
 *  order; a `required` miss points at the missing key, a `oneOf` that does not
 *  match exactly one branch at the instance itself), or null. */
export function schemaViolation(s: Schema, value: unknown, at: string): string | null {
  if (typeof s.$ref === `string`) {
    const hit = schemaViolation(DEFS[s.$ref.slice(`#/$defs/`.length)], value, at)
    if (hit !== null) return hit
  }
  if (typeof s.type === `string` && !typeOk(s.type, value)) return at
  if (`const` in s && canonicalJson(s.const) !== canonicalJson(value)) return at
  if (Array.isArray(s.enum) && !s.enum.some((e) => canonicalJson(e) === canonicalJson(value))) return at
  if (typeof value === `string`) {
    if (typeof s.pattern === `string` && !new RegExp(s.pattern, `u`).test(value)) return at
    if (typeof s.minLength === `number` && codePoints(value) < s.minLength) return at
    if (typeof s.maxLength === `number` && codePoints(value) > s.maxLength) return at
  }
  if (typeof value === `number`) {
    if (typeof s.minimum === `number` && value < s.minimum) return at
    if (typeof s.maximum === `number` && value > s.maximum) return at
  }
  if (isObject(value)) {
    if (Array.isArray(s.required)) for (const k of s.required as string[]) if (!(k in value)) return `${at}/${escape(k)}`
    const props = isObject(s.properties) ? (s.properties as Record<string, Schema>) : {}
    for (const [k, v] of Object.entries(value)) {
      const child = `${at}/${escape(k)}`
      if (isObject(s.propertyNames) && schemaViolation(s.propertyNames, k, child) !== null) return child
      if (k in props) {
        const hit = schemaViolation(props[k], v, child)
        if (hit !== null) return hit
      } else if (s.additionalProperties === false) return child
      else if (isObject(s.additionalProperties)) {
        const hit = schemaViolation(s.additionalProperties, v, child)
        if (hit !== null) return hit
      }
    }
  }
  if (Array.isArray(value)) {
    if (typeof s.minItems === `number` && value.length < s.minItems) return at
    if (typeof s.maxItems === `number` && value.length > s.maxItems) return at
    if (s.uniqueItems === true && new Set(value.map((v) => canonicalJson(v))).size !== value.length) return at
    if (isObject(s.items))
      for (let i = 0; i < value.length; i++) {
        const hit = schemaViolation(s.items, value[i], `${at}/${i}`)
        if (hit !== null) return hit
      }
  }
  if (Array.isArray(s.oneOf) && (s.oneOf as Schema[]).filter((b) => schemaViolation(b, value, at) === null).length !== 1) return at
  if (isObject(s.if) && isObject(s.then) && schemaViolation(s.if, value, at) === null) {
    const hit = schemaViolation(s.then, value, at)
    if (hit !== null) return hit
  }
  return null
}

/** The load refusals of an envelope, the first wins (express-package.json
 *  `envelopeCases`): format, version, kind, kindNotLoadable, engine, id,
 *  packageVersion, assetPath, missingPortKind (`portKinds` = the host
 *  profile's kinds; unset = not checked), then `ir` with the JSON pointer. */
export function checkEnvelope(pkg: unknown, options: { portKinds?: readonly string[]; engine?: number } = {}): EnvelopeCheck {
  if (!isObject(pkg) || pkg.format !== ENVELOPE_FORMAT) return { refused: `format` }
  if (pkg.version !== ENVELOPE_VERSION) return { refused: `version` }
  if (typeof pkg.kind !== `string` || !Object.prototype.hasOwnProperty.call(PACKAGE_KINDS, pkg.kind)) return { refused: `kind` }
  if (!PACKAGE_KINDS[pkg.kind].loadable) return { refused: `kindNotLoadable` }
  if (typeof pkg.engine !== `number` || !Number.isInteger(pkg.engine) || pkg.engine < 1 || pkg.engine > (options.engine ?? ENGINE_VERSION)) return { refused: `engine` }
  if (typeof pkg.id !== `string` || !PACKAGE_ID_PATTERN.test(pkg.id)) return { refused: `id` }
  if (typeof pkg.packageVersion !== `string` || !SEMVER.test(pkg.packageVersion)) return { refused: `packageVersion` }
  if (Array.isArray(pkg.assets)) {
    const seen = new Set<string>()
    for (let i = 0; i < pkg.assets.length; i++) {
      const path = isObject(pkg.assets[i]) ? (pkg.assets[i] as Record<string, unknown>).path : undefined
      if (!assetPathValid(path) || seen.has(path as string)) return { refused: `assetPath` }
      seen.add(path as string)
    }
  }
  if (options.portKinds && Array.isArray(pkg.requires))
    for (const kind of pkg.requires) if (typeof kind === `string` && !options.portKinds.includes(kind)) return { refused: `missingPortKind`, detail: kind }
  const hit = schemaViolation(schema as Schema, pkg, ``)
  if (hit !== null) return { refused: `ir`, detail: hit }
  return { ok: true }
}

/** The bytes the content address hashes: the domain, then JCS of the
 *  envelope without `hash` and `signature`. */
export function envelopeHashedBytes(env: Record<string, unknown>): Uint8Array {
  const { hash: _hash, signature: _signature, ...rest } = env
  return new TextEncoder().encode(PACKAGE_HASH_DOMAIN + canonicalJson(rest))
}

/** The 32 hash bytes of an envelope (what the signature covers). */
export const envelopeDigest = (env: Record<string, unknown>): Uint8Array => blake3(envelopeHashedBytes(env))

/** `blake3:<hex>`: the envelope's content address. */
export const envelopeHash = (env: Record<string, unknown>): string => `blake3:${toHex(envelopeDigest(env))}`

/** An asset entry for these bytes. */
export const assetEntry = (path: string, mime: string, bytes: Uint8Array): EnvelopeAsset => ({ path, mime, size: bytes.length, hash: blake3Hash(bytes) })

const PKCS8_ED25519_PREFIX = Uint8Array.from([0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20])

/** The envelope with its `hash` and the Ed25519 `signature` of the holder
 *  of the 32-byte `seed` (both replaced when present). */
export async function signEnvelope<T extends Record<string, unknown>>(env: T, seed: Uint8Array): Promise<T & { hash: string; signature: EnvelopeSignature }> {
  if (seed.length !== 32) throw new Error(`signEnvelope: the seed is 32 bytes`)
  const pkcs8 = new Uint8Array(48)
  pkcs8.set(PKCS8_ED25519_PREFIX)
  pkcs8.set(seed, 16)
  const privateKey = await crypto.subtle.importKey(`pkcs8`, pkcs8, { name: `Ed25519` }, true, [`sign`])
  const jwk = await crypto.subtle.exportKey(`jwk`, privateKey)
  const { hash: _hash, signature: _signature, ...rest } = env
  const digest = envelopeDigest(rest)
  const sig = new Uint8Array(await crypto.subtle.sign({ name: `Ed25519` }, privateKey, digest as Uint8Array<ArrayBuffer>))
  return { ...rest, hash: `blake3:${toHex(digest)}`, signature: { alg: `ed25519`, key: jwk.x as string, sig: base64UrlEncode(sig) } } as never
}

export type EnvelopeVerification = { status: `valid`; key: string; hash: string } | { status: `unsigned`; hash: string } | { status: `invalid`; code: string; detail?: string }

/** Is the envelope what its address and signature claim (express-sign.json
 *  `verifyCases`), in order: `hash` (present and = the content address;
 *  required once signed), the assets against their bytes when `assets` is
 *  given (`assetMissing`, `assetHash`, detail = the path), then `signature`;
 *  no signature = `unsigned`, refused as `unsigned` unless `allowUnsigned`. */
export async function verifyEnvelope(env: unknown, options: { assets?: Readonly<Record<string, Uint8Array>>; allowUnsigned?: boolean } = {}): Promise<EnvelopeVerification> {
  if (!isObject(env)) return { status: `invalid`, code: `format` }
  const digest = envelopeDigest(env)
  const hash = `blake3:${toHex(digest)}`
  if ((env.hash !== undefined || env.signature !== undefined) && env.hash !== hash) return { status: `invalid`, code: `hash` }
  if (options.assets && Array.isArray(env.assets))
    for (const a of env.assets as EnvelopeAsset[]) {
      const bytes = Object.prototype.hasOwnProperty.call(options.assets, a.path) ? options.assets[a.path] : undefined
      if (!bytes) return { status: `invalid`, code: `assetMissing`, detail: a.path }
      if (bytes.length !== a.size || blake3Hash(bytes) !== a.hash) return { status: `invalid`, code: `assetHash`, detail: a.path }
    }
  if (env.signature === undefined) return options.allowUnsigned ? { status: `unsigned`, hash } : { status: `invalid`, code: `unsigned` }
  const s = env.signature
  const key = isObject(s) && s.alg === `ed25519` && typeof s.key === `string` ? base64UrlDecode(s.key) : null
  const sig = isObject(s) && typeof s.sig === `string` ? base64UrlDecode(s.sig) : null
  if (key?.length !== 32 || sig?.length !== 64) return { status: `invalid`, code: `signature` }
  let ok = false
  try {
    const publicKey = await crypto.subtle.importKey(`raw`, key, { name: `Ed25519` }, false, [`verify`])
    ok = await crypto.subtle.verify({ name: `Ed25519` }, publicKey, sig, digest as Uint8Array<ArrayBuffer>)
  } catch {
    ok = false
  }
  return ok ? { status: `valid`, key: (s as Record<string, unknown>).key as string, hash } : { status: `invalid`, code: `signature` }
}

/** `uses` pinned by hash (express-sign.json `usesCases`): every use names an
 *  installed package of that kind and id (`usesMissing`, detail = the id)
 *  with exactly that content hash (`usesHash`) and major (`usesMajor`). */
export function checkUses(env: { uses?: readonly EnvelopeUse[] }, installed: readonly { kind: string; id: string; packageVersion: string; hash: string }[]): EnvelopeCheck {
  for (const use of env.uses ?? []) {
    const hit = installed.find((p) => p.kind === use.kind && p.id === use.id)
    if (!hit) return { refused: `usesMissing`, detail: use.id }
    if (hit.hash !== use.hash) return { refused: `usesHash`, detail: use.id }
    if (Number(hit.packageVersion.split(`.`)[0]) !== use.major) return { refused: `usesMajor`, detail: use.id }
  }
  return { ok: true }
}

/** A host's one read of a package file: the envelope checks, then the
 *  address, assets and signature. */
export async function readEnvelope(
  json: unknown,
  options: { portKinds?: readonly string[]; assets?: Readonly<Record<string, Uint8Array>>; allowUnsigned?: boolean } = {}
): Promise<{ ok: true; envelope: PackageEnvelope; verification: EnvelopeVerification } | { refused: string; detail?: string }> {
  const checked = checkEnvelope(json, options)
  if (`refused` in checked) return checked
  const verification = await verifyEnvelope(json, options)
  if (verification.status === `invalid`) return { refused: verification.code, ...(verification.detail ? { detail: verification.detail } : {}) }
  return { ok: true, envelope: json as PackageEnvelope, verification }
}
