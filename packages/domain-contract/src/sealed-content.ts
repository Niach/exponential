// EXP-1458: sealed session content (fixtures/sealed-content.json is the
// spec). One X25519 keypair per session tree and epoch; content is
// `push_seal(tree_public, plaintext)` (fixtures/push-seal.json, byte-exact
// with enet-core push.rs); the tree secret reaches every reader install
// wrapped with the same primitive. Mirrors: enet-core `sealed.rs` (Rust,
// exported through exponential-net-ffi for Swift/Kotlin and through
// exponential-net-wasm). Pure JS (@noble), so it runs in the browser too.

import { chacha20poly1305 } from "@noble/ciphers/chacha.js"
import { x25519 } from "@noble/curves/ed25519"
import { hkdf } from "@noble/hashes/hkdf.js"
import { sha256 } from "@noble/hashes/sha2.js"
import placeholderFixture from "../fixtures-runtime/sealed-content.json" with { type: "json" }

// ── the push_seal primitive (format v1) ─────────────────────────────────────
//   sealed = 0x01 ‖ eph_pub[32] ‖ ciphertext ‖ tag[16]
//   shared = X25519(eph_secret, recipient_pub)          (all-zero = refused)
//   okm    = HKDF-SHA256(salt = eph_pub ‖ recipient_pub, ikm = shared,
//                        info = "exp/enet/push/1", L = 44)
//   key    = okm[0..32], nonce = okm[32..44]
//   ciphertext ‖ tag = ChaCha20-Poly1305(key, nonce, aad = 0x01, plaintext)

export const PUSH_VERSION = 1
/** Bytes `pushSeal` adds to the plaintext (version + ephemeral key + tag). */
export const PUSH_OVERHEAD = 1 + 32 + 16
const PUSH_INFO = new TextEncoder().encode(`exp/enet/push/1`)
const PUSH_AAD = new Uint8Array([PUSH_VERSION])

function randomBytes(n: number): Uint8Array {
  const out = new Uint8Array(n)
  globalThis.crypto.getRandomValues(out)
  return out
}

function concat(...parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0))
  let at = 0
  for (const part of parts) {
    out.set(part, at)
    at += part.length
  }
  return out
}

function key32(bytes: Uint8Array, what: string): Uint8Array {
  if (bytes.length !== 32) throw new Error(`${what} must be 32 bytes`)
  return new Uint8Array(bytes)
}

function sharedSecret(secret: Uint8Array, pub: Uint8Array): Uint8Array {
  let shared: Uint8Array
  try {
    shared = x25519.getSharedSecret(secret, pub)
  } catch {
    throw new Error(`low-order public key`)
  }
  if (shared.every((b) => b === 0)) throw new Error(`low-order public key`)
  return shared
}

function pushKey(shared: Uint8Array, ephPub: Uint8Array, recipientPub: Uint8Array, info: Uint8Array) {
  const okm = hkdf(sha256, shared, concat(ephPub, recipientPub), info, 44)
  return { key: okm.subarray(0, 32), nonce: okm.subarray(32, 44) }
}

/** The raw X25519 public key of a raw secret (clamped). */
export function pushPublicKey(secret: Uint8Array): Uint8Array {
  return x25519.getPublicKey(key32(secret, `X25519 secret`))
}

/** `pushSeal` with a caller-chosen ephemeral secret: test vectors only.
 *  Another `info` = another kind of content (sealed-file.ts): what was sealed
 *  under one never opens under the other. */
export function pushSealWith(
  ephSecret: Uint8Array,
  recipientPublic: Uint8Array,
  plaintext: Uint8Array,
  info: Uint8Array = PUSH_INFO
): Uint8Array {
  const eph = key32(ephSecret, `ephemeral secret`)
  const recipient = key32(recipientPublic, `recipient public key`)
  const ephPub = x25519.getPublicKey(eph)
  const { key, nonce } = pushKey(sharedSecret(eph, recipient), ephPub, recipient, info)
  const ct = chacha20poly1305(key, nonce, PUSH_AAD).encrypt(new Uint8Array(plaintext))
  return concat(PUSH_AAD, ephPub, ct)
}

/** Seals `plaintext` to a raw X25519 public key with a fresh ephemeral key. */
export function pushSeal(recipientPublic: Uint8Array, plaintext: Uint8Array): Uint8Array {
  return pushSealWith(randomBytes(32), recipientPublic, plaintext)
}

/** Opens a `pushSeal`ed payload; throws on an unknown version, truncation or tampering. */
export function pushOpen(recipientSecret: Uint8Array, sealed: Uint8Array, info: Uint8Array = PUSH_INFO): Uint8Array {
  if (sealed.length < PUSH_OVERHEAD) throw new Error(`sealed payload too short`)
  if (sealed[0] !== PUSH_VERSION) throw new Error(`unknown push format version ${sealed[0]}`)
  const secret = key32(recipientSecret, `recipient secret`)
  const ephPub = sealed.slice(1, 33)
  const { key, nonce } = pushKey(sharedSecret(secret, ephPub), ephPub, x25519.getPublicKey(secret), info)
  try {
    return chacha20poly1305(key, nonce, PUSH_AAD).decrypt(sealed.slice(33))
  } catch {
    throw new Error(`sealed payload failed authentication`)
  }
}

// ── base64url (no padding, canonical) ───────────────────────────────────────

const B64URL = `ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_`

export function b64urlEncode(bytes: Uint8Array): string {
  let out = ``
  for (let i = 0; i < bytes.length; i += 3) {
    const n = (bytes[i]! << 16) | ((bytes[i + 1] ?? 0) << 8) | (bytes[i + 2] ?? 0)
    const chars = Math.min(4, Math.ceil(((bytes.length - i) * 8) / 6))
    for (let c = 0; c < chars; c++) out += B64URL[(n >> (18 - 6 * c)) & 63]
  }
  return out
}

/** Strict: the URL-safe alphabet only, no padding, canonical trailing bits.
 *  Null when `text` is not such an encoding. */
export function b64urlDecode(text: string): Uint8Array | null {
  if (!/^[A-Za-z0-9_-]*$/.test(text) || text.length % 4 === 1) return null
  const out = new Uint8Array(Math.floor((text.length * 6) / 8))
  let acc = 0
  let bits = 0
  let at = 0
  for (const ch of text) {
    acc = (acc << 6) | B64URL.indexOf(ch)
    bits += 6
    if (bits >= 8) {
      bits -= 8
      out[at++] = (acc >> bits) & 0xff
    }
    acc &= (1 << bits) - 1
  }
  return acc === 0 ? out : null
}

// ── tree keys ───────────────────────────────────────────────────────────────

/** A wrapped tree secret: `pushSeal(install_x25519_public, secret[32])`. */
export const WRAPPED_TREE_KEY_BYTES = PUSH_OVERHEAD + 32
/** Epochs are 1-based and fit the `int` columns. */
export const SEAL_EPOCH_MAX = 2_147_483_647

export interface TreeKey {
  /** The tree's X25519 secret (never leaves a reader install unwrapped). */
  secret: Uint8Array
  /** base64url of the 32-byte public key (`sessions.seal_public_key`). */
  publicKey: string
}

export function treeKeyFromSecret(secret: Uint8Array): TreeKey {
  return { secret: key32(secret, `tree secret`), publicKey: b64urlEncode(pushPublicKey(secret)) }
}

export function generateTreeKey(): TreeKey {
  return treeKeyFromSecret(randomBytes(32))
}

function publicKeyBytes(publicKey: string | Uint8Array, what: string): Uint8Array {
  const bytes = typeof publicKey === `string` ? b64urlDecode(publicKey) : publicKey
  if (!bytes || bytes.length !== 32) throw new Error(`${what} must be 32 bytes (base64url)`)
  return bytes
}

/** `wrapTreeKey` with a fixed ephemeral secret: test vectors only. */
export function wrapTreeKeyWith(ephSecret: Uint8Array, installPublic: string | Uint8Array, treeSecret: Uint8Array): string {
  return b64urlEncode(pushSealWith(ephSecret, publicKeyBytes(installPublic, `install public key`), key32(treeSecret, `tree secret`)))
}

/** `session_keys.wrapped` for one reader install (its `installs.x25519_public`). */
export function wrapTreeKey(installPublic: string | Uint8Array, treeSecret: Uint8Array): string {
  return wrapTreeKeyWith(randomBytes(32), installPublic, treeSecret)
}

/** The tree secret from a `session_keys.wrapped` value; throws when it does not open. */
export function unwrapTreeKey(installSecret: Uint8Array, wrapped: string): Uint8Array {
  const bytes = b64urlDecode(wrapped)
  if (!bytes || bytes.length !== WRAPPED_TREE_KEY_BYTES) throw new Error(`malformed wrapped tree key`)
  return pushOpen(installSecret, bytes)
}

// ── envelopes ───────────────────────────────────────────────────────────────

/** A body envelope = this prefix + a sealed value. */
export const SEALED_BODY_PREFIX = `exp-sealed:`
export const SEALED_VERSION = `v1`

/** `version:epoch:payload` (the card's `sealed`, the body after the prefix). */
export type SealedValue =
  | { kind: `sealed`; epoch: number; sealed: Uint8Array }
  | { kind: `unsupported`; version: string }
  | { kind: `malformed` }

export function parseSealedValue(value: string): SealedValue {
  const firstColon = value.indexOf(`:`)
  const version = firstColon < 0 ? value : value.slice(0, firstColon)
  if (version !== SEALED_VERSION) return { kind: `unsupported`, version }
  const rest = value.slice(firstColon + 1)
  const secondColon = rest.indexOf(`:`)
  if (secondColon < 0) return { kind: `malformed` }
  const epochText = rest.slice(0, secondColon)
  if (!/^[1-9][0-9]{0,9}$/.test(epochText)) return { kind: `malformed` }
  const epoch = Number(epochText)
  if (epoch > SEAL_EPOCH_MAX) return { kind: `malformed` }
  const sealed = b64urlDecode(rest.slice(secondColon + 1))
  if (!sealed || sealed.length < PUSH_OVERHEAD) return { kind: `malformed` }
  return { kind: `sealed`, epoch, sealed }
}

function sealedValue(epoch: number, sealed: Uint8Array): string {
  if (!Number.isInteger(epoch) || epoch < 1 || epoch > SEAL_EPOCH_MAX) throw new Error(`epoch must be 1…${SEAL_EPOCH_MAX}`)
  return `${SEALED_VERSION}:${epoch}:${b64urlEncode(sealed)}`
}

export type BodyEnvelope = { kind: `plain`; text: string } | SealedValue

/** A body without the prefix is plaintext (server lines, older rows). */
export function parseBodyEnvelope(body: string): BodyEnvelope {
  if (!body.startsWith(SEALED_BODY_PREFIX)) return { kind: `plain`, text: body }
  return parseSealedValue(body.slice(SEALED_BODY_PREFIX.length))
}

/** The tree secrets this install holds, by epoch. */
export type TreeKeys = ReadonlyMap<number, Uint8Array>

/** Why sealed content did not open: `noKey` = no secret for its epoch
 *  (yet), `unsupported` = a newer envelope version, `malformed` = not an
 *  envelope, `refused` = authentication failed. */
export type OpenStatus = `plain` | `opened` | `noKey` | `unsupported` | `malformed` | `refused`

export type OpenedBody =
  | { status: `plain` | `opened`; epoch: number | null; text: string }
  | { status: `noKey` | `unsupported` | `malformed` | `refused`; epoch: number | null; text: null }

const utf8 = new TextEncoder()
const strictUtf8 = new TextDecoder(`utf-8`, { fatal: true })

/** `sealBody` with a fixed ephemeral secret: test vectors only. */
export function sealBodyWith(ephSecret: Uint8Array, treePublic: string | Uint8Array, epoch: number, text: string): string {
  const sealed = pushSealWith(ephSecret, publicKeyBytes(treePublic, `tree public key`), utf8.encode(text))
  return SEALED_BODY_PREFIX + sealedValue(epoch, sealed)
}

/** `messages.body` / `sessions.sealed_title` sealed to the tree. */
export function sealBody(treePublic: string | Uint8Array, epoch: number, text: string): string {
  return sealBodyWith(randomBytes(32), treePublic, epoch, text)
}

function openValue(value: SealedValue, keys: TreeKeys): { status: Exclude<OpenStatus, `plain`>; epoch: number | null; bytes: Uint8Array | null } {
  if (value.kind !== `sealed`) return { status: value.kind, epoch: null, bytes: null }
  const secret = keys.get(value.epoch)
  if (!secret) return { status: `noKey`, epoch: value.epoch, bytes: null }
  try {
    return { status: `opened`, epoch: value.epoch, bytes: pushOpen(secret, value.sealed) }
  } catch {
    return { status: `refused`, epoch: value.epoch, bytes: null }
  }
}

export function openBody(body: string, keys: TreeKeys): OpenedBody {
  const envelope = parseBodyEnvelope(body)
  if (envelope.kind === `plain`) return { status: `plain`, epoch: null, text: envelope.text }
  const opened = openValue(envelope, keys)
  if (opened.status !== `opened`) return { status: opened.status, epoch: opened.epoch, text: null }
  try {
    return { status: `opened`, epoch: opened.epoch, text: strictUtf8.decode(opened.bytes!) }
  } catch {
    return { status: `refused`, epoch: opened.epoch, text: null }
  }
}

// ── cards ───────────────────────────────────────────────────────────────────

/** The fields of `messages.card` that stay in clear (routing, wake rules,
 *  answered state, the attachments a card shows); everything else exists
 *  only inside `sealed`. `pictures` stays in clear PROJECTED: each entry's
 *  `label` and `attachmentId` only (captions and sizes stay sealed; a
 *  label without an id = a picture still to upload). Opening fills a sealed
 *  picture's missing `attachmentId` from the clear entry of its label
 *  (`resolveClearPictures`); the clear part never replaces it. `result`
 *  (and an older writer's `story`; addendum 5) stays in clear only when a
 *  boolean: PR pictures honour it (false = chat only) without opening the card. */
export const CARD_CLEAR_FIELDS = [
  `kind`,
  `messageId`,
  `sessionId`,
  `issueId`,
  `pullRequestId`,
  `event`,
  `status`,
  `final`,
  `decision`,
  `fresh`,
  `answered`,
  `pictures`,
  `story`,
  `result`,
] as const

/** The clear projection of a card's `pictures`: `{label, attachmentId}`
 *  per entry that names an attachment, `{label}` per entry still to upload
 *  (the server mints its upload and files it by label); null when none
 *  names either. */
export function clearPictures(pictures: unknown): Array<{ label?: string; attachmentId?: string }> | null {
  if (!Array.isArray(pictures)) return null
  const out: Array<{ label?: string; attachmentId?: string }> = []
  for (const picture of pictures) {
    if (!picture || typeof picture !== `object`) continue
    const { label, attachmentId } = picture as Record<string, unknown>
    const entry: { label?: string; attachmentId?: string } = {}
    if (typeof label === `string`) entry.label = label
    if (typeof attachmentId === `string`) entry.attachmentId = attachmentId
    if (entry.label !== undefined || entry.attachmentId !== undefined) out.push(entry)
  }
  return out.length > 0 ? out : null
}

/** A sealed card's pictures uploaded AFTER it was sealed: the server filed
 *  them on the clear `pictures` entry of their label. Each sealed picture
 *  without an `attachmentId` takes its label's clear id and, on a plan,
 *  every `](upload:<label>)` embed of its texts points at the attachment
 *  (plan-card.ts `resolveUpload`). A sealed id is never replaced. */
export function resolveClearPictures(card: Card, clear: unknown): Card {
  if (!Array.isArray(clear) || !Array.isArray(card.pictures)) return card
  const uploaded = new Map<string, string>()
  for (const entry of clear) {
    const { label, attachmentId } = (entry ?? {}) as Record<string, unknown>
    if (typeof label === `string` && typeof attachmentId === `string` && !uploaded.has(label)) uploaded.set(label, attachmentId)
  }
  if (uploaded.size === 0) return card
  const resolved: Array<[string, string]> = []
  const pictures = card.pictures.map((picture: unknown) => {
    if (!picture || typeof picture !== `object`) return picture
    const { label, attachmentId } = picture as Record<string, unknown>
    const id = typeof label === `string` && typeof attachmentId !== `string` ? uploaded.get(label) : undefined
    if (id === undefined) return picture
    resolved.push([label as string, id])
    return { ...(picture as Card), attachmentId: id }
  })
  return resolved.length === 0 ? card : embedUploads({ ...card, pictures }, resolved)
}

/** Every `](upload:<label>)` embed of the card's texts pointed at the
 *  attachment `resolved` names for the label; any other stays as it is. */
export function embedUploads(card: Card, resolved: ReadonlyArray<readonly [label: string, attachmentId: string]>): Card {
  const next: Card = { ...card }
  // #EXP-2374: EVERY text that may embed `upload:<label>` (plan-card.ts
  // `resolveUpload`): a plan's `plan` AND each page's `text`, a question
  // card's `text`. Only `plan` resolved before, so a sealed paged plan kept
  // its page pictures pending forever.
  const embed = (text: string) =>
    resolved.reduce<string>((out, [label, id]) => out.split(`](upload:${label})`).join(`](/api/attachments/${id})`), text)
  if (card.kind === `plan`) {
    if (typeof card.plan === `string`) next.plan = embed(card.plan)
    if (Array.isArray(card.pages)) {
      next.pages = card.pages.map((page: unknown) =>
        page && typeof page === `object` && !Array.isArray(page) && typeof (page as Card).text === `string`
          ? { ...(page as Card), text: embed((page as Card).text as string) }
          : page
      )
    }
  } else if (typeof card.text === `string`) {
    next.text = embed(card.text)
  }
  return next
}

type Card = Record<string, unknown>

/** True when the card carries a person's answer (`answer`/`answers`) or
 *  says so itself (`answered: true`). */
function cardAnswered(card: Card): boolean {
  return card.answered === true || (card.answer !== undefined && card.answer !== null) || (card.answers !== undefined && card.answers !== null)
}

/** The clear part (allowlisted fields that are set, `answered` only when
 *  true) and the plaintext the sealed part carries: the JSON of the FULL
 *  card (minus a stale `sealed`). */
export function splitCard(card: Card): { clear: Card; plaintext: string } {
  if (typeof card.kind !== `string`) throw new Error(`a card needs a kind`)
  const { sealed: _stale, ...full } = card
  const clear: Card = {}
  for (const field of CARD_CLEAR_FIELDS) {
    if (field === `answered`) {
      if (cardAnswered(full)) clear.answered = true
    } else if (field === `pictures`) {
      const pictures = clearPictures(full.pictures)
      if (pictures) clear.pictures = pictures
    } else if (field === `story` || field === `result`) {
      if (typeof full[field] === `boolean`) clear[field] = full[field]
    } else if (full[field] !== undefined && full[field] !== null) {
      clear[field] = full[field]
    }
  }
  return { clear, plaintext: JSON.stringify(full) }
}

/** `sealCard` with a fixed ephemeral secret: test vectors only. */
export function sealCardWith(ephSecret: Uint8Array, treePublic: string | Uint8Array, epoch: number, card: Card): Card {
  const { clear, plaintext } = splitCard(card)
  const sealed = pushSealWith(ephSecret, publicKeyBytes(treePublic, `tree public key`), utf8.encode(plaintext))
  return { ...clear, sealed: sealedValue(epoch, sealed) }
}

/** `messages.card` sealed to the tree: `{...clear, sealed: "v1:<epoch>:<b64url>"}`. */
export function sealCard(treePublic: string | Uint8Array, epoch: number, card: Card): Card {
  return sealCardWith(randomBytes(32), treePublic, epoch, card)
}

/** `card` = the full card (plain / opened: the sealed card with the clear
 *  fields laid over it, since the server may update those) or, when it did
 *  not open, the clear part alone. */
export type OpenedCard = { status: OpenStatus; epoch: number | null; card: Card }

export function openCard(card: Card, keys: TreeKeys): OpenedCard {
  if (typeof card.sealed !== `string`) {
    if (`sealed` in card) {
      const { sealed: _bad, ...clear } = card
      return { status: `malformed`, epoch: null, card: clear }
    }
    return { status: `plain`, epoch: null, card }
  }
  const { sealed, ...clear } = card
  const opened = openValue(parseSealedValue(sealed as string), keys)
  if (opened.status !== `opened`) return { status: opened.status, epoch: opened.epoch, card: clear }
  let inner: unknown
  try {
    inner = JSON.parse(strictUtf8.decode(opened.bytes!))
  } catch {
    return { status: `refused`, epoch: opened.epoch, card: clear }
  }
  if (!inner || typeof inner !== `object` || Array.isArray(inner) || (inner as Card).kind !== clear.kind) {
    return { status: `refused`, epoch: opened.epoch, card: clear }
  }
  return { status: `opened`, epoch: opened.epoch, card: overlayClear(inner as Card, clear) }
}

/** The opened card: the sealed card with its clear fields laid over it.
 *  The clear `pictures` is a projection (the sealed ones stay whole, and
 *  only take the ids of pictures uploaded after sealing); the clear
 *  `stamps` land on their items (`applyCardStamps`). */
export function overlayClear(inner: Card, clear: Card): Card {
  const { pictures: projected, stamps, ...over } = clear
  return applyCardStamps(resolveClearPictures({ ...inner, ...over }, projected), stamps)
}

// ── stamps on a sealed replies / suggestions card (`cardStamps`, #EXP-1958) ──

/** What a clear stamp may set on an item: flags (true) and ids (strings). */
export const CARD_STAMP_FIELDS = [`sent`, `here`, `dismissed`, `sessionId`, `issueId`] as const
export type CardStampField = (typeof CARD_STAMP_FIELDS)[number]
export type CardStamp = { sent?: true; here?: true; dismissed?: true; sessionId?: string; issueId?: string }

/** The allowed fields of one clear stamp, each of its type (others dropped). */
export function cardStamp(raw: unknown): CardStamp {
  const out: Record<string, unknown> = {}
  if (!raw || typeof raw !== `object` || Array.isArray(raw)) return out
  for (const field of CARD_STAMP_FIELDS) {
    const value = (raw as Record<string, unknown>)[field]
    if (field === `sessionId` || field === `issueId` ? typeof value === `string` : value === true) out[field] = value
  }
  return out as CardStamp
}

/** The server's clear `stamps` laid over the opened card's items (an id no
 *  item carries is ignored); `stamps` itself never reaches the reader. */
export function applyCardStamps(card: Card, stamps: unknown): Card {
  if (!stamps || typeof stamps !== `object` || Array.isArray(stamps) || !Array.isArray(card.items)) return card
  const byId = stamps as Record<string, unknown>
  return {
    ...card,
    items: card.items.map((item: unknown) => {
      const id = (item as { id?: unknown } | null)?.id
      if (typeof id !== `string` || !Object.hasOwn(byId, id)) return item
      return { ...(item as Card), ...cardStamp(byId[id]) }
    }),
  }
}

export type CardItemAction = `reply` | `here` | `start` | `startAll` | `dismiss` | `dismissReplies` | `file`
export type CardItemWire = `server` | `sealed` | `stamp` | `refused`

const SERVER_CALLS: Record<CardItemAction, string> = {
  reply: `sessions.sendReply`,
  here: `sessions.startSuggestion`,
  start: `sessions.startSuggestion`,
  startAll: `sessions.startAllSuggestions`,
  dismiss: `sessions.dismissSuggestion`,
  dismissReplies: `sessions.dismissReplies`,
  file: `sessions.fileSuggestion`,
}

/** Which wire a tap on a replies / suggestions card takes (`tapCases`):
 *  decided by the STORED card (sealed or not) and whether this install
 *  opened it, never by the tree's key alone. */
export function cardItemWire(input: { sealed: boolean; opened: boolean; action: CardItemAction }): {
  wire: CardItemWire
  call: string | null
} {
  if (!input.sealed) return { wire: `server`, call: SERVER_CALLS[input.action] }
  if (!input.opened) return { wire: `refused`, call: null }
  switch (input.action) {
    case `reply`:
    case `here`:
    case `start`:
    case `startAll`:
      return { wire: `sealed`, call: `sessions.send` }
    default:
      return { wire: `stamp`, call: SERVER_CALLS[input.action] }
  }
}

// ── a tree that moved on (fixtures/sealed-content.json `staleTree`) ────────

/** #FEED-248: the server's CONFLICT for a key write (inline `seal` or
 *  `sessionKeys.create`) into a tree that already moved on. A writer that
 *  gets it resolves the tree from the server and re-seals once by itself. */
export const STALE_TREE_REFUSAL: string = placeholderFixture.staleTree.refusal

/** Older servers said `The tree is at epoch N`. */
export function isStaleTreeRefusal(message: string | null | undefined): boolean {
  if (!message) return false
  return message === STALE_TREE_REFUSAL || /^The tree is at epoch \d+$/.test(message)
}

// ── a deduped first send (fixtures/sealed-content.json `dedupedSend`) ──────

/** #EXP-2141: whether a send keeps the new tree's key it carried inline.
 *  `server` = the answered root's current key as the server has it, read only
 *  for a keyed send (`clientMessageId`); null = keyless or no answer. `fetch`
 *  = another send made the tree: drop this key, ask for the tree's. */
export function dedupedSendStep(input: {
  keyed: boolean
  own: { epoch: number; publicKey: string }
  server: { epoch: number; publicKey: string } | null
}): `adopt` | `fetch` {
  const { own, server } = input
  if (!input.keyed || !server) return `adopt`
  return server.epoch === own.epoch && server.publicKey !== own.publicKey ? `fetch` : `adopt`
}

// ── sealed by default (fixtures/sealed-content.json `clearTree`, #EDE-97) ──

/** The failed send's description when a text cannot be sealed (no key holder,
 *  no key within the wait): nothing leaves in clear. */
export const NO_KEY_REFUSAL: string = placeholderFixture.clearTree.noKeyRefusal
/** The server's refusal of a key for a tree an outside MCP client started. */
export const CLEAR_TREE_REFUSAL: string = placeholderFixture.clearTree.clearRefusal
/** How long a writer waits for its key holder / a keyless tree's key. */
export const SEAL_HOLDER_WAIT_MS: number = placeholderFixture.clearTree.holderWaitMs
export const SEAL_KEY_WAIT_MS: number = placeholderFixture.clearTree.keyWaitMs
/** Devices (desktop, CLI) below it never key a tree: the minimum-version floor. */
export const SEALING_DEVICE_MIN_VERSION: string = placeholderFixture.clearTree.deviceMinVersion

export type SendTree = `clear` | `new` | `keyed` | `keyless`
export type SendWire = `plain` | `inline` | `create` | `sealed` | `failed`

/** #EDE-97: what a writer's text goes out as. No silent plaintext: only a
 *  clear tree takes it; everything else seals or fails (the failed-action
 *  toast with `NO_KEY_REFUSAL`). `holder`: `late` = it came up within the
 *  wait; `reader` = this install may key a keyless tree; `keyArrives` = the
 *  device's claim keyed it within the wait. */
export function sendWire(input: {
  tree: SendTree
  holder: `ready` | `late` | `none`
  reader?: boolean
  keyArrives?: boolean
}): SendWire {
  if (input.tree === `clear`) return `plain`
  if (input.holder === `none`) return `failed`
  if (input.tree === `new`) return `inline`
  if (input.tree === `keyed`) return `sealed`
  if (input.reader) return `create`
  return input.keyArrives ? `sealed` : `failed`
}

// ── a keyless tree's key (fixtures/sealed-content.json `clearTree.keylessCases`, #EXP-1960) ──

/** How often a writer tries `sessionKeys.create` on a blip, and the backoff unit. */
export const SEAL_CREATE_ATTEMPTS: number = placeholderFixture.clearTree.createAttempts
export const SEAL_CREATE_RETRY_MS: number = placeholderFixture.clearTree.createRetryMs
/** The server's refusal of a wrap for an install that is not a reader. */
export const WRAP_REFUSAL: string = placeholderFixture.clearTree.wrapRefusal

export type CreateFailure = `clear` | `stale` | `notReader` | `wrapRefused` | `refused` | `transient`
export type RequestKeyAnswer = `keyed` | `clear` | `requested` | `noHost` | `notFound` | `error`
export type KeylessStep = `plain` | `serverKey` | `requestKey` | `retryOwn` | `retry` | `failed` | `sealed` | `wait`

/** tRPC error codes that are an answer, not a blip (a refusal is never retried). */
const REFUSAL_CODES = new Set([`BAD_REQUEST`, `UNAUTHORIZED`, `FORBIDDEN`, `NOT_FOUND`, `CONFLICT`, `PRECONDITION_FAILED`, `PAYLOAD_TOO_LARGE`, `UNPROCESSABLE_CONTENT`, `METHOD_NOT_SUPPORTED`])

/** A failed `sessionKeys.create`, read from its tRPC error code + message
 *  (no code = no answer: a network blip). */
export function createFailure(error: { code?: string | null; message?: string | null }): CreateFailure {
  const { code, message } = error
  if (message === CLEAR_TREE_REFUSAL) return `clear`
  if (isStaleTreeRefusal(message) || code === `CONFLICT`) return `stale`
  if (message === WRAP_REFUSAL) return `wrapRefused`
  if (code === `NOT_FOUND`) return `notReader`
  return code && REFUSAL_CODES.has(code) ? `refused` : `transient`
}

/** #EXP-1960: what a writer does after a failed create (`failure`) or after
 *  asking the tree's device for its key (`answer`). Never a silent wait. */
export function keylessStep(
  input: { failure: CreateFailure; attempt?: number; ownOnly?: boolean } | { answer: RequestKeyAnswer }
): KeylessStep {
  if (`answer` in input) {
    switch (input.answer) {
      case `keyed`:
        return `sealed`
      case `clear`:
        return `plain`
      case `noHost`:
        return `failed`
      default:
        return `wait`
    }
  }
  switch (input.failure) {
    case `clear`:
      return `plain`
    case `stale`:
      return `serverKey`
    case `notReader`:
      return `requestKey`
    case `wrapRefused`:
      return input.ownOnly ? `requestKey` : `retryOwn`
    case `refused`:
      return `failed`
    case `transient`:
      return (input.attempt ?? 1) < SEAL_CREATE_ATTEMPTS ? `retry` : `failed`
  }
}

// ── rotation (fixtures/sealed-content.json `rotation`, #EXP-1951) ───────────

/** What a holder does with the answer of a rotation's `sessionKeys.create`. */
export type RotationAfter = `adopt` | `reread` | `leave` | `retry`

/** The epoch a holder creates for a root that is due (`stepCases`), null =
 *  nothing to rotate here: `flagged` = the root's `seal_rotate_epoch`,
 *  `current` = its `seal_epoch` as this install knows it, `held` = this
 *  install holds the current epoch's secret, `left` = the server refused
 *  this (root, epoch) before. */
export function rotationEpoch(input: { flagged: number | null; current: number | null; held: boolean; left?: boolean }): number | null {
  const { flagged, current } = input
  if (flagged === null || current === null || current !== flagged) return null
  if (!input.held || input.left || current >= SEAL_EPOCH_MAX) return null
  return current + 1
}

/** `answerCases`: `failure` = `createFailure` of the rotation's create, null = created. */
export function rotationAfter(failure: CreateFailure | null): RotationAfter {
  switch (failure) {
    case null:
      return `adopt`
    case `stale`:
      return `reread`
    case `transient`:
      return `retry`
    default:
      return `leave`
  }
}

// ── the locked state (fixtures/sealed-content.json `placeholder`) ───────────

/** Why content stays locked here: `noKey` = waiting for a holder's wrap
 *  (opens by itself later), `unreadable` = it never opens on this install. */
export type LockedReason = `noKey` | `unreadable`

export const SEALED_PLACEHOLDER = placeholderFixture.placeholder as {
  icon: string
  copy: Record<LockedReason, string>
  reasons: Record<Exclude<OpenStatus, `plain` | `opened`>, LockedReason>
}

/** Null when the content opened (or was plaintext). */
export function lockedReason(status: OpenStatus): LockedReason | null {
  return status === `plain` || status === `opened` ? null : SEALED_PLACEHOLDER.reasons[status]
}

/** A message row opened with its tree's keys: `body` / `card` as the
 *  sender wrote them, or, when either stays sealed, `locked` with an empty
 *  body and the card's clear part (its kind and routing flags). */
export function openMessage<M extends { body: string; card: Card | null }>(
  message: M,
  keys: TreeKeys
): M & { locked: LockedReason | null } {
  const body = openBody(message.body, keys)
  const card = message.card ? openCard(message.card, keys) : null
  const reasons = [lockedReason(body.status), card ? lockedReason(card.status) : null]
  const locked = reasons.includes(`noKey`) ? `noKey` : reasons.includes(`unreadable`) ? `unreadable` : null
  return {
    ...message,
    body: locked ? `` : (body.text ?? ``),
    card: card ? card.card : null,
    locked,
  }
}

/** A sealed title opened, else null (callers keep the neutral `title`). */
export function openTitle(sealedTitle: string | null | undefined, keys: TreeKeys): string | null {
  if (!sealedTitle) return null
  const opened = openBody(sealedTitle, keys)
  return opened.status === `opened` || opened.status === `plain` ? opened.text : null
}

// ── attachment lines (#EXP-1683, `attachmentEmbedCases`) ──────────────────

/** A session upload this process made: what its line needs. */
export interface AttachmentUpload {
  filename: string
  contentType: string
}

const INLINE_IMAGE_TYPES: readonly string[] = placeholderFixture.inlineImageTypes

/** `text` with a line per attachment it does not reference yet: the server
 *  never appends to a sealed body, so the writer does before sealing. */
export function withAttachmentEmbeds(
  text: string,
  attachmentIds: readonly string[],
  uploadOf: (id: string) => AttachmentUpload | undefined
): string {
  const lines = [...new Set(attachmentIds)]
    .filter((id) => !text.includes(`/api/attachments/${id}`))
    .map((id) => {
      const upload = uploadOf(id)
      const name = (upload?.filename ?? `image`).replace(/[[\]]/g, ``)
      const image = !upload || INLINE_IMAGE_TYPES.includes(upload.contentType)
      return `${image ? `!` : ``}[${name}](/api/attachments/${id})`
    })
  if (lines.length === 0) return text
  return [text.trimEnd(), ...lines].filter(Boolean).join(`\n\n`)
}
