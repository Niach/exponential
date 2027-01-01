// #EXP-2969: sealed chat files (fixtures/sealed-file.json is the spec). A
// file is encrypted on the sender's device with a key of its own; the keys
// travel INSIDE the sealed message or card (envelope v2). Pure JS (@noble),
// so it runs in the browser too.

import { chacha20poly1305 } from "@noble/ciphers/chacha.js"
import runtime from "../fixtures-runtime/sealed-file.json" with { type: "json" }
import {
  applyCardStamps,
  b64urlDecode,
  b64urlEncode,
  embedUploads,
  openBody,
  openCard,
  parseSealedValue,
  pushOpen,
  pushSealWith,
  SEAL_EPOCH_MAX,
  SEALED_BODY_PREFIX,
  SEALED_VERSION,
  splitCard,
  type OpenStatus,
  type SealedValue,
  type TreeKeys,
} from "./sealed-content"

export const SEALED_FILE = runtime.format
const { headerBytes: HEADER_BYTES, blockBytes: BLOCK_BYTES, tagBytes: TAG_BYTES, version: VERSION } = SEALED_FILE
const utf8 = new TextEncoder()
const strictUtf8 = new TextDecoder(`utf-8`, { fatal: true })
const MAGIC = utf8.encode(SEALED_FILE.magic)
const V2 = runtime.message.version
const MESSAGE_INFO = utf8.encode(runtime.message.info)
const CARD_INFO = utf8.encode(runtime.message.cardInfo)

function randomBytes(n: number): Uint8Array {
  const out = new Uint8Array(n)
  globalThis.crypto.getRandomValues(out)
  return out
}

const sameBytes = (a: Uint8Array, b: Uint8Array) => a.length === b.length && a.every((byte, i) => byte === b[i])

// ── the file format ─────────────────────────────────────────────────────────

const blockCount = (size: number) => Math.max(1, Math.ceil(size / BLOCK_BYTES))

/** The exact length of a file of `size` bytes once sealed. */
export function sealedFileBytes(size: number): number {
  return HEADER_BYTES + size + TAG_BYTES * blockCount(size)
}

/** Whether `stored` can be a sealed file at all: this format's header and a
 *  length one can have. All the server can check. */
export function looksLikeSealedFile(stored: Uint8Array): boolean {
  if (stored.length < sealedFileBytes(0) || stored.length > sealedFileBytes(runtime.maxFileBytes)) return false
  if (!sameBytes(stored.subarray(0, 4), MAGIC) || stored[4] !== VERSION) return false
  if (new DataView(stored.buffer, stored.byteOffset).getUint32(5) !== BLOCK_BYTES) return false
  const blocks = Math.ceil((stored.length - HEADER_BYTES) / (BLOCK_BYTES + TAG_BYTES))
  return sealedFileBytes(stored.length - HEADER_BYTES - TAG_BYTES * blocks) === stored.length
}

function header(fileId: Uint8Array): Uint8Array {
  const out = new Uint8Array(HEADER_BYTES)
  out.set(MAGIC, 0)
  out[4] = VERSION
  new DataView(out.buffer).setUint32(5, BLOCK_BYTES)
  out.set(fileId, 9)
  return out
}

function nonce(block: number, last: boolean): Uint8Array {
  const out = new Uint8Array(12)
  new DataView(out.buffer).setBigUint64(0, BigInt(block))
  out[11] = last ? 1 : 0
  return out
}

/** `sealFile` with a fixed key and id: test vectors only. */
export function sealFileWith(key: Uint8Array, fileId: Uint8Array, plain: Uint8Array): Uint8Array {
  if (key.length !== 32) throw new Error(`a file key must be 32 bytes`)
  if (fileId.length !== 16) throw new Error(`a file id must be 16 bytes`)
  if (plain.length > runtime.maxFileBytes) throw new Error(`the file is too large`)
  const out = new Uint8Array(sealedFileBytes(plain.length))
  const head = header(fileId)
  out.set(head, 0)
  const blocks = blockCount(plain.length)
  let at = HEADER_BYTES
  for (let block = 0; block < blocks; block++) {
    const part = plain.subarray(block * BLOCK_BYTES, (block + 1) * BLOCK_BYTES)
    const sealed = chacha20poly1305(key, nonce(block, block === blocks - 1), head).encrypt(part)
    out.set(sealed, at)
    at += sealed.length
  }
  return out
}

/** Seals a file under a NEW key and id. A retry sends these very bytes again
 *  or calls this again; a key never seals two contents. */
export function sealFile(plain: Uint8Array): { key: string; fileId: string; size: number; sealed: Uint8Array } {
  const key = randomBytes(32)
  const fileId = randomBytes(16)
  return { key: b64urlEncode(key), fileId: b64urlEncode(fileId), size: plain.length, sealed: sealFileWith(key, fileId, plain) }
}

/** What the message says about one stored object (a file or its poster). */
export type SealedObject = { attachmentId: string; fileId: string; key: string; size: number }

/** `malformed` = not this format, `unsupported` = a newer version,
 *  `wrongFile` = another file's bytes, `length` = not the listed size,
 *  `refused` = a block did not authenticate. */
export type FileStatus = `opened` | `malformed` | `unsupported` | `wrongFile` | `length` | `refused`

/** The WHOLE file, only after its last block verified; else a status and no bytes. */
export function openFile(
  file: Pick<SealedObject, `fileId` | `key` | `size`>,
  stored: Uint8Array
): { status: `opened`; bytes: Uint8Array } | { status: Exclude<FileStatus, `opened`>; bytes: null } {
  const fail = (status: Exclude<FileStatus, `opened`>) => ({ status, bytes: null }) as const
  const key = b64urlDecode(file.key)
  const fileId = b64urlDecode(file.fileId)
  if (key?.length !== 32 || fileId?.length !== 16) return fail(`malformed`)
  if (stored.length < 5 || !sameBytes(stored.subarray(0, 4), MAGIC)) return fail(`malformed`)
  if (stored[4] !== VERSION) return fail(`unsupported`)
  if (stored.length < HEADER_BYTES) return fail(`malformed`)
  const head = stored.slice(0, HEADER_BYTES)
  if (new DataView(head.buffer).getUint32(5) !== BLOCK_BYTES) return fail(`malformed`)
  if (!sameBytes(head.subarray(9), fileId)) return fail(`wrongFile`)
  if (!validSize(file.size) || stored.length !== sealedFileBytes(file.size)) return fail(`length`)
  const out = new Uint8Array(file.size)
  const blocks = blockCount(file.size)
  for (let block = 0; block < blocks; block++) {
    const from = HEADER_BYTES + block * (BLOCK_BYTES + TAG_BYTES)
    const part = stored.subarray(from, from + BLOCK_BYTES + TAG_BYTES)
    try {
      out.set(chacha20poly1305(key, nonce(block, block === blocks - 1), head).decrypt(part), block * BLOCK_BYTES)
    } catch {
      return fail(`refused`)
    }
  }
  return { status: `opened`, bytes: out }
}

// ── a message or card with files (envelope v2) ─────────────────────────────

export type SealedFile = SealedObject & {
  name: string
  type: string
  width?: number
  height?: number
  durationMs?: number
  poster?: SealedObject
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

const validSize = (size: unknown): size is number =>
  Number.isInteger(size) && (size as number) >= 0 && (size as number) <= runtime.maxFileBytes

/** Width, height, duration: a whole number by VALUE (`640.0`, `1e3`), else absent. */
const measure = (value: unknown): number | undefined =>
  Number.isInteger(value) && (value as number) >= 1 && (value as number) <= runtime.message.maxMeasure ? (value as number) : undefined

function readObject(raw: unknown): SealedObject | null {
  if (!raw || typeof raw !== `object` || Array.isArray(raw)) return null
  const { attachmentId, fileId, key, size } = raw as Record<string, unknown>
  if (typeof attachmentId !== `string` || !UUID.test(attachmentId)) return null
  if (typeof fileId !== `string` || b64urlDecode(fileId)?.length !== 16) return null
  if (typeof key !== `string` || b64urlDecode(key)?.length !== 32) return null
  if (!validSize(size)) return null
  return { attachmentId, fileId, key, size }
}

/** The `files` of an opened envelope, or null when ANY entry is wrong, there
 *  are none or too many, or two objects share an attachment, an id or a key. */
export function readSealedFiles(raw: unknown): SealedFile[] | null {
  if (!Array.isArray(raw) || raw.length === 0 || raw.length > runtime.message.maxFiles) return null
  const out: SealedFile[] = []
  const seen = new Set<string>()
  for (const item of raw) {
    const object = readObject(item)
    if (!object) return null
    const { name, type, width, height, durationMs, poster: rawPoster } = item as Record<string, unknown>
    if (typeof name !== `string` || [...name].length > runtime.message.maxNameLength || typeof type !== `string`) return null
    const file: SealedFile = { ...object, name, type }
    for (const [field, value] of Object.entries({ width, height, durationMs })) {
      const read = measure(value)
      if (read !== undefined) file[field as `width`] = read
    }
    if (rawPoster !== undefined && rawPoster !== null) {
      const poster = readObject(rawPoster)
      if (!poster) return null
      file.poster = poster
    }
    for (const { attachmentId, fileId, key } of file.poster ? [object, file.poster] : [object]) {
      for (const value of [`a:${attachmentId}`, `f:${fileId}`, `k:${key}`]) {
        if (seen.has(value)) return null
        seen.add(value)
      }
    }
    out.push(file)
  }
  return out
}

/** Every string (keys too) with a half of a surrogate pair as U+FFFD:
 *  `JSON.stringify` writes a half as `\ud83d`, which other readers refuse
 *  (`writtenCases`). */
export function wholeCharacters<T>(value: T): T {
  if (typeof value === `string`) return value.replace(/\p{Surrogate}/gu, `\ufffd`) as T
  if (Array.isArray(value)) return value.map(wholeCharacters) as T
  if (value === null || typeof value !== `object`) return value
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [wholeCharacters(key), wholeCharacters(item)])) as T
}

function sealV2(ephSecret: Uint8Array, treePublic: string, epoch: number, info: Uint8Array, content: { files: SealedFile[] }): string {
  const publicKey = b64urlDecode(treePublic)
  if (publicKey?.length !== 32) throw new Error(`tree public key must be 32 bytes (base64url)`)
  if (!Number.isInteger(epoch) || epoch < 1 || epoch > SEAL_EPOCH_MAX) throw new Error(`epoch must be 1…${SEAL_EPOCH_MAX}`)
  const whole = wholeCharacters(content)
  // What was read, not what was given: an app's own fields never get in.
  const files = readSealedFiles(whole.files)
  if (!files) throw new Error(`the files are not valid`)
  const plaintext = utf8.encode(JSON.stringify({ ...whole, files }))
  return `${V2}:${epoch}:${b64urlEncode(pushSealWith(ephSecret, publicKey, plaintext, info))}`
}

const isV2 = (value: string) => value === V2 || value.startsWith(`${V2}:`)

/** A body (`messages.body`) or a card's `sealed` that is an envelope with files. */
export function isFileEnvelope(value: string): boolean {
  return isV2(value.startsWith(SEALED_BODY_PREFIX) ? value.slice(SEALED_BODY_PREFIX.length) : value)
}

/** `v2:<epoch>:<payload>`; the grammar after the version is v1's. */
export function parseFileEnvelope(value: string): SealedValue {
  const bare = value.startsWith(SEALED_BODY_PREFIX) ? value.slice(SEALED_BODY_PREFIX.length) : value
  return parseSealedValue(isV2(bare) ? `${SEALED_VERSION}${bare.slice(V2.length)}` : bare)
}

type Unopened = Exclude<OpenStatus, `plain` | `opened`>

/** The JSON object inside a `v2:<epoch>:<payload>` value. */
function openV2(
  value: string,
  keys: TreeKeys,
  info: Uint8Array
): { status: `opened`; epoch: number; content: Record<string, unknown> } | { status: Unopened; epoch: number | null } {
  const parsed = parseFileEnvelope(value)
  if (parsed.kind !== `sealed`) return { status: parsed.kind, epoch: null }
  const { epoch, sealed } = parsed
  const secret = keys.get(epoch)
  if (!secret) return { status: `noKey`, epoch }
  try {
    const content: unknown = JSON.parse(strictUtf8.decode(pushOpen(secret, sealed, info)))
    if (content && typeof content === `object` && !Array.isArray(content)) {
      return { status: `opened`, epoch, content: content as Record<string, unknown> }
    }
  } catch {
    // Falls through: it did not authenticate or is not JSON.
  }
  return { status: `refused`, epoch }
}

/** `sealMessage` with a fixed ephemeral secret: test vectors only. */
export function sealMessageWith(ephSecret: Uint8Array, treePublic: string, epoch: number, content: SealedMessageContent): string {
  const { rootId, sender, text, files } = content
  return SEALED_BODY_PREFIX + sealV2(ephSecret, treePublic, epoch, MESSAGE_INFO, { rootId, sender, text, files } as SealedMessageContent)
}

export type SealedMessageContent = {
  rootId: string
  /** A person's `messages.author_id`, a session's `sessionSender`. */
  sender: string
  /** Empty when the message is only files. */
  text: string
  files: SealedFile[]
}

/** `messages.body` of a message WITH files; one without keeps `sealBody`. */
export function sealMessage(treePublic: string, epoch: number, content: SealedMessageContent): string {
  return sealMessageWith(randomBytes(32), treePublic, epoch, content)
}

/** What a row's content was sealed for, as this install synced it. */
export type SealedRow = { rootId: string; authorKind: string; authorId: string | null; authorSessionId: string | null }

/** The `sender` of a session's (an agent's) message. */
export const sessionSender = (sessionId: string): string => `${runtime.message.sessionSender}${sessionId}`

/** Whether the row says who wrote it. A deleted account or session leaves no
 *  id to compare; whether a person or a session wrote it is always compared. */
function sentBy(sender: string, row: SealedRow): boolean {
  if (row.authorKind === `agent`) {
    return sender.startsWith(runtime.message.sessionSender) && (row.authorSessionId === null || sender === sessionSender(row.authorSessionId))
  }
  if (row.authorKind !== `user` || sender.startsWith(runtime.message.sessionSender)) return false
  return row.authorId === null || sender === row.authorId
}

/** `wrongMessage` = sealed for another tree or by another sender than the row says. */
export type MessageStatus = OpenStatus | `wrongMessage`

/** `files` null = the message HAS files and they cannot be opened: the text
 *  shows, with `copy.filesRefused`. Empty = it has none. */
export type OpenedMessage =
  | { status: `plain` | `opened`; epoch: number | null; text: string; files: SealedFile[] | null }
  | { status: Exclude<MessageStatus, `plain` | `opened`>; epoch: number | null; text: null; files: null }

/** Opens any body: plaintext, v1 (text only) and v2 (text and files). */
export function openMessage(body: string, row: SealedRow, keys: TreeKeys): OpenedMessage {
  const value = body.startsWith(SEALED_BODY_PREFIX) ? body.slice(SEALED_BODY_PREFIX.length) : null
  if (value === null || !isV2(value)) {
    const opened = openBody(body, keys)
    return opened.text === null ? { ...opened, files: null } : { ...opened, files: [] }
  }
  const opened = openV2(value, keys, MESSAGE_INFO)
  if (opened.status !== `opened`) return { ...opened, text: null, files: null }
  const { epoch, content } = opened
  const { rootId, sender, text } = content
  if (typeof rootId !== `string` || typeof sender !== `string` || typeof text !== `string`) {
    return { status: `refused`, epoch, text: null, files: null }
  }
  if (rootId !== row.rootId || !sentBy(sender, row)) {
    return { status: `wrongMessage`, epoch, text: null, files: null }
  }
  return { status: `opened`, epoch, text, files: readSealedFiles(content.files) }
}

type Card = Record<string, unknown>

const pictureId = (picture: unknown): unknown => (picture as { attachmentId?: unknown } | null)?.attachmentId

/** The clear part of a card with files: `splitCard`'s, with `pictures` only on
 *  a result, whose labels a pull request's picture check reads. */
export function clearFileCard(card: Card): Card {
  const { clear } = splitCard(card)
  if (card.kind === `surface` && (card.result ?? card.story) !== false) return clear
  const { pictures: _labels, ...rest } = clear
  return rest
}

/** `sealFileCard` with a fixed ephemeral secret: test vectors only. */
export function sealFileCardWith(
  ephSecret: Uint8Array,
  treePublic: string,
  epoch: number,
  rootId: string,
  card: Card,
  files: SealedFile[],
  answerFiles: string[] = []
): Card {
  const ids = new Set(files.map((file) => file.attachmentId))
  const pictures = Array.isArray(card.pictures) ? card.pictures : []
  if (pictures.some((picture) => !ids.has(pictureId(picture) as string))) throw new Error(`a picture is not among the files`)
  if (answerFiles.some((id) => !ids.has(id))) throw new Error(`an answer's file is not among the files`)
  const content = { rootId, card: JSON.parse(splitCard(card).plaintext) as Card, files, ...(answerFiles.length > 0 ? { answerFiles } : {}) }
  return { ...clearFileCard(card), sealed: sealV2(ephSecret, treePublic, epoch, CARD_INFO, content) }
}

/** `messages.card` of a card or an answer WITH files; one without keeps `sealCard`. */
export function sealFileCard(
  treePublic: string,
  epoch: number,
  rootId: string,
  card: Card,
  files: SealedFile[],
  answerFiles: string[] = []
): Card {
  return sealFileCardWith(randomBytes(32), treePublic, epoch, rootId, card, files, answerFiles)
}

/** `answerFiles` = the attachment ids of `files` that came with the answer;
 *  the others belong to the card itself. */
export type OpenedFileCard = { status: MessageStatus; epoch: number | null; card: Card; files: SealedFile[] | null; answerFiles: string[] }

/** The opened card with what the server alone decides laid over it
 *  (`message.cardOverlay`); no other clear field reaches the reader. Its
 *  pictures are those among the files, and its texts embed those alone. */
function overlayFileCard(inner: Card, clear: Card, files: SealedFile[] | null): Card {
  const { stamps, ...rest } = clear
  const over: Card = {}
  for (const field of runtime.message.cardOverlay) if (rest[field] !== undefined) over[field] = rest[field]
  // The server closes a card; only the sealed card says it was approved.
  if (runtime.message.cardClosings.includes(rest.decision as string)) over.decision = rest.decision
  // Nor that it starts fresh: the server only says that it could not.
  if (rest.fresh === false) over.fresh = false
  const card = applyCardStamps({ ...inner, ...over }, stamps)
  if (!Array.isArray(card.pictures)) return card
  const ids = new Set((files ?? []).map((file) => file.attachmentId))
  const pictures = card.pictures.filter((picture) => ids.has(pictureId(picture) as string)) as Card[]
  const labels = pictures.flatMap(({ label, attachmentId }) => (typeof label === `string` ? [[label, attachmentId as string] as const] : []))
  // Of two with one label the first: no embed of it is left for the second.
  return embedUploads({ ...card, pictures }, labels)
}

function readAnswerFiles(raw: unknown, files: SealedFile[] | null): string[] {
  if (!Array.isArray(raw) || !files) return []
  const named = new Set<unknown>(raw)
  return files.flatMap((file) => (named.has(file.attachmentId) ? [file.attachmentId] : []))
}

/** As `openCard`, for v1 and v2; `files` as in `OpenedMessage`. */
export function openFileCard(
  card: Card,
  row: Pick<SealedRow, `rootId`>,
  keys: TreeKeys
): OpenedFileCard {
  if (typeof card.sealed !== `string` || !isV2(card.sealed)) {
    const opened = openCard(card, keys)
    return { ...opened, files: opened.status === `plain` || opened.status === `opened` ? [] : null, answerFiles: [] }
  }
  const { sealed, ...clear } = card
  const opened = openV2(sealed as string, keys, CARD_INFO)
  if (opened.status !== `opened`) return { ...opened, card: clear, files: null, answerFiles: [] }
  const { epoch, content } = opened
  const { rootId, card: inner } = content
  if (typeof rootId !== `string` || !inner || typeof inner !== `object` || Array.isArray(inner) || (inner as Card).kind !== clear.kind) {
    return { status: `refused`, epoch, card: clear, files: null, answerFiles: [] }
  }
  if (rootId !== row.rootId) return { status: `wrongMessage`, epoch, card: clear, files: null, answerFiles: [] }
  const files = readSealedFiles(content.files)
  return {
    status: `opened`,
    epoch,
    card: overlayFileCard(inner as Card, clear, files),
    files,
    answerFiles: readAnswerFiles(content.answerFiles, files),
  }
}

/** What a message shows for each of its files; `gone` = the row no longer
 *  names its attachment. An attachment only the row names is not shown. */
export function shownFiles(files: SealedFile[], attachmentIds: readonly string[] | null): Array<{ file: SealedFile; gone: boolean }> {
  const stored = new Set(attachmentIds ?? [])
  return files.map((file) => ({ file, gone: !stored.has(file.attachmentId) }))
}

/** The sender may drop its keys and originals: the message or card it got BACK
 *  opens and holds exactly the files it sealed, each still named by the row. */
export function senderMayForget(sent: SealedFile[], returned: OpenedMessage | OpenedFileCard, attachmentIds: readonly string[] | null): boolean {
  if (returned.status !== `opened` || !returned.files || returned.files.length !== sent.length) return false
  const same = (a: SealedObject | undefined, b: SealedObject | undefined) =>
    a?.attachmentId === b?.attachmentId && a?.fileId === b?.fileId && a?.key === b?.key && a?.size === b?.size
  return shownFiles(returned.files, attachmentIds).every(
    ({ file, gone }, i) => !gone && same(file, sent[i]) && same(file.poster, sent[i]!.poster)
  )
}

// ── showing an opened file ──────────────────────────────────────────────────

export type FileDisplay = `picture` | `video` | `audio` | `download`

/** The listed type is the sender's claim: only an exact match is shown in
 *  place, under that type; everything else is a download as
 *  `application/octet-stream`. */
export function fileDisplay(type: string): { display: FileDisplay; type: string } {
  for (const display of [`picture`, `video`, `audio`] as const) {
    if (runtime.displayTypes[display].includes(type)) return { display, type }
  }
  return { display: `download`, type: runtime.downloadType }
}

const encodedBytes = (text: string) => utf8.encode(text).length

/** The first code points of `text` that fit in `max` UTF-8 bytes. */
function cutBytes(text: string, max: number): string {
  let out = ``
  let used = 0
  for (const char of text) {
    used += encodedBytes(char)
    if (used > max) break
    out += char
  }
  return out
}

const HIDDEN = /[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069\ufeff]/g
const RESERVED = /^(con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³])$/i

/** A sender's file name as it is SHOWN and as a device writes it (`nameCases`). */
export function cleanFileName(name: string): string {
  const { maxBytes, maxExtensionBytes, fallback } = runtime.fileName
  const trimmed = (text: string) => text.replace(/^ +/, ``).replace(/[ .]+$/, ``)
  let clean = trimmed(name.split(/[/\\]/).pop()!.replace(HIDDEN, ``).replace(/[:*?"<>|]/g, `_`))
  if (!clean) return fallback
  if (RESERVED.test(clean.split(`.`)[0]!.replace(/ +$/, ``))) clean = `_${clean}`
  if (encodedBytes(clean) <= maxBytes) return clean
  const dot = clean.lastIndexOf(`.`)
  const extension = dot > 0 && encodedBytes(clean.slice(dot)) <= maxExtensionBytes ? clean.slice(dot) : ``
  return trimmed(cutBytes(clean.slice(0, clean.length - extension.length), maxBytes - encodedBytes(extension)) + extension)
}
