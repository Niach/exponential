// EXP-1459: the web's ONE opening layer for sealed session content
// (fixtures/sealed-content.json; the locked rules = its `placeholder`).
// Every reader of `messages.body` / `messages.card`, the digest and
// `sessions.sealed_title` goes through here before rendering: the adapters
// in lib/session-tree.ts and the digest in hooks/use-session-tree.ts.
//
// Opening costs an X25519 + ChaCha20 per envelope, and lists re-derive on
// every change, so results are memoized per TreeKeys map (KeyHolder swaps a
// root's map whenever a key arrives, which invalidates exactly that root)
// and per envelope string. A body that stays `noKey` asks the holder for its
// root's wrap (batched, rate-limited).
//
// #EXP-2969: a message or card WITH FILES (envelope v2, sealed-file.json)
// opens only in the shared Rust code (sealed-files-wasm.ts), against its
// row: `openMessageWith` is the one reader of them. `openCardCached` stays
// v1's, so what WRITES over a card refuses one with files.

import {
  lockedReason,
  openBody,
  openCard,
  overlayClear,
  type LockedReason,
  type OpenedBody,
  type OpenStatus,
  type TreeKeys,
} from "@exp/domain-contract/sealed-content"
import { isFileEnvelope } from "@exp/domain-contract/sealed-file-lite"
import type { ChatFile } from "@exp/domain-contract/session-tree"
import { currentKeySource } from "./current-key-holder"
import { nameSealedFiles } from "./sealed-files"
import { sealedFilesWasm, type SealedFilesWasm, type WasmKey } from "./sealed-files-wasm"
import type { KeyHolder } from "./key-holder"

type Card = Record<string, unknown>

/** Where the keys come from (the tab's KeyHolder; a fake in tests). */
export type KeySource = Pick<KeyHolder, `userId` | `keysFor` | `request`>

const EMPTY: TreeKeys = new Map()
const MAX_PER_KEYS = 5000

const bodies = new WeakMap<TreeKeys, Map<string, OpenedBody>>()
const cards = new WeakMap<TreeKeys, Map<string, { status: OpenStatus; epoch: number | null; inner: Card | null }>>()

function memo<V>(store: WeakMap<TreeKeys, Map<string, V>>, keys: TreeKeys, key: string, make: () => V): V {
  let map = store.get(keys)
  if (!map) {
    map = new Map()
    store.set(keys, map)
  }
  let value = map.get(key)
  if (value === undefined) {
    if (map.size >= MAX_PER_KEYS) map.clear()
    value = make()
    map.set(key, value)
  }
  return value
}

/** `openBody`, memoized (plaintext is returned without touching a cache). */
export function openBodyCached(body: string, keys: TreeKeys): OpenedBody {
  if (!body.startsWith(`exp-sealed:`)) return { status: `plain`, epoch: null, text: body }
  return memo(bodies, keys, body, () => openBody(body, keys))
}

/** `openCard`, memoized on the sealed value; the clear fields are laid over
 *  the sealed card each time (the server may change them without re-sealing). */
export function openCardCached(card: Card, keys: TreeKeys): { status: OpenStatus; epoch: number | null; card: Card } {
  if (typeof card.sealed !== `string`) return openCard(card, keys)
  const { sealed, ...clear } = card
  const opened = memo(cards, keys, `${String(clear.kind)}\n${sealed}`, () => {
    const result = openCard({ kind: clear.kind, sealed }, keys)
    return { status: result.status, epoch: result.epoch, inner: result.status === `opened` ? result.card : null }
  })
  if (opened.status !== `opened`) return { status: opened.status, epoch: opened.epoch, card: clear }
  // `openCard`'s overlay: the clear `pictures` projection resolves the
  // sealed pictures (without it a show card's pictures never resolve) and
  // the clear `stamps` land on their items (#EXP-1958).
  return { status: `opened`, epoch: opened.epoch, card: overlayClear(opened.inner!, clear) }
}

/** What a row says about a message beside its content: who wrote it (a
 *  message with files opens only for that sender) and the attachments it
 *  still has. Absent = this copy of the message does not carry it. */
export type SealedRowFields = {
  authorKind?: string
  authorId?: string | null
  authorSessionId?: string | null
  attachmentIds?: readonly string[] | null
}

export type OpenedRowFields = { locked: LockedReason | null; files?: readonly ChatFile[]; filesRefused?: true; attachmentIds?: readonly string[] | null }

type Part = { status: OpenStatus | `wrongMessage`; epoch: number | null; filesJson: string | null }
type FilesBody = Part & { text: string | null }
type FilesCard = Part & { card: Card; answerFiles: string[] }

const fileBodies = new WeakMap<TreeKeys, Map<string, FilesBody>>()
const fileCards = new WeakMap<TreeKeys, Map<string, { json: string } & Part & { answerFiles: string[] }>>()

/** Stands in for a file a card names and its row no longer does: no
 *  attachment has it, so the card says its picture is not there. */
const GONE_ID = `00000000-0000-0000-0000-000000000000`

const wasmKeys = (keys: TreeKeys): WasmKey[] => [...keys].map(([epoch, secret]) => ({ epoch, secret }))
/** A call that throws reads like content that did not open. */
function refusing<T>(call: () => T, refused: T): T {
  try {
    return call()
  } catch {
    return refused
  }
}

function openFilesBody(wasm: SealedFilesWasm, body: string, rootId: string, row: SealedRowFields, keys: TreeKeys): FilesBody {
  const sender = { rootId, authorKind: row.authorKind ?? ``, authorId: row.authorId ?? null, authorSessionId: row.authorSessionId ?? null }
  return memo(fileBodies, keys, `${JSON.stringify(sender)}\n${body}`, () =>
    refusing(() => wasm.openMessage(body, sender, wasmKeys(keys)), { status: `refused`, epoch: null, text: null, filesJson: null })
  )
}

function openFilesCard(wasm: SealedFilesWasm, card: Card, rootId: string, keys: TreeKeys): FilesCard {
  const given = JSON.stringify(card)
  const { json, ...opened } = memo(fileCards, keys, `${rootId}\n${given}`, () => {
    const { cardJson, ...rest } = refusing(() => wasm.openFileCard(given, rootId, wasmKeys(keys)), {
      status: `refused`,
      epoch: null,
      cardJson: `{}`,
      filesJson: null,
      answerFiles: [],
    })
    return { json: cardJson, ...rest }
  })
  const { sealed: _sealed, ...clear } = card
  return { ...opened, card: opened.status === `opened` ? (JSON.parse(json) as Card) : clear }
}

/** An opened card as the chat reads it: its answer's files are the ones the
 *  envelope says came with the answer, and a file that is no longer stored
 *  is nobody's picture. */
function cardWithFiles(opened: FilesCard, files: readonly ChatFile[], known: boolean): Card {
  const byId = new Map(files.map((file) => [file.id, file]))
  const answer = opened.answerFiles.flatMap((id) => {
    const file = byId.get(id)
    return file ? [{ id, name: file.name, image: file.display === `picture` }] : []
  })
  const { answerAttachments: _claimed, ...rest } = opened.card
  const card: Card = answer.length > 0 ? { ...rest, answerAttachments: answer } : rest
  if (typeof card.attachmentId === `string` && !byId.has(card.attachmentId)) delete card.attachmentId
  const gone = known ? files.filter((file) => file.gone) : []
  if (gone.length === 0) return card
  let json = JSON.stringify(card)
  for (const { id } of gone) json = json.replaceAll(id, GONE_ID)
  return JSON.parse(json) as Card
}

/** A message opened with its root's keys (`openMessage`'s rules, the fixture's
 *  `placeholder.messageCases`); a `noKey` asks the holder for the wrap. */
export function openMessageWith<M extends { body: string; card: Card | null } & SealedRowFields>(
  message: M,
  rootId: string,
  source: KeySource | undefined
): M & OpenedRowFields {
  const sealedBody = message.body.startsWith(`exp-sealed:`)
  const sealedCard = !!message.card && `sealed` in message.card
  if (!sealedBody && !sealedCard) return { ...message, locked: null }
  const keys = source?.keysFor(rootId) ?? EMPTY
  const bodyHasFiles = sealedBody && isFileEnvelope(message.body)
  const cardHasFiles = sealedCard && typeof message.card!.sealed === `string` && isFileEnvelope(message.card!.sealed)
  const wasm = bodyHasFiles || cardHasFiles ? sealedFilesWasm() : undefined
  // The code that opens files is still loading: like a key on its way.
  if ((bodyHasFiles || cardHasFiles) && !wasm) {
    const { sealed: _sealed, ...clear } = message.card ?? {}
    return { ...message, body: ``, card: message.card ? clear : null, locked: `noKey` }
  }
  const body = bodyHasFiles ? openFilesBody(wasm!, message.body, rootId, message, keys) : openBodyCached(message.body, keys)
  const fileCard = cardHasFiles ? openFilesCard(wasm!, message.card!, rootId, keys) : null
  const card = fileCard ?? (message.card ? openCardCached(message.card, keys) : null)
  const reasons = [reasonOf(body.status), card ? reasonOf(card.status) : null]
  const locked: LockedReason | null = reasons.includes(`noKey`)
    ? `noKey`
    : reasons.includes(`unreadable`)
      ? `unreadable`
      : null
  if (locked === `noKey`) {
    source?.request(rootId, body.status === `noKey` ? body.epoch : (card?.epoch ?? null))
  }
  const opened = { ...message, body: locked ? `` : (body.text ?? ``), card: card ? card.card : null, locked }
  if (locked || !wasm || !source) return opened
  // Exactly the files inside, never the row's own list.
  const known = message.attachmentIds !== undefined
  const files = (part: Part | null) => (part?.filesJson ? nameSealedFiles(wasm, part.filesJson, message.attachmentIds, source.userId) : [])
  const bodyFiles = bodyHasFiles ? files(body as FilesBody) : []
  const cardFiles = files(fileCard)
  const refused = (bodyHasFiles && (body as FilesBody).filesJson === null) || (fileCard !== null && fileCard.filesJson === null)
  return {
    ...opened,
    card: fileCard ? cardWithFiles(fileCard, cardFiles, known) : opened.card,
    ...(known ? { attachmentIds: [] } : {}),
    ...(known && bodyFiles.length > 0 ? { files: bodyFiles } : {}),
    ...(refused ? { filesRefused: true as const } : {}),
  }
}

/** `wrongMessage` (another chat's or another sender's) = it does not open. */
const reasonOf = (status: OpenStatus | `wrongMessage`): LockedReason | null => (status === `wrongMessage` ? `unreadable` : lockedReason(status))

/** A root's sealed title opened, else null (keep the neutral `title`). */
export function openTitleWith(
  sealedTitle: string | null | undefined,
  rootId: string,
  source: KeySource | undefined
): string | null {
  if (!sealedTitle) return null
  const opened = openBodyCached(sealedTitle, source?.keysFor(rootId) ?? EMPTY)
  if (opened.status === `noKey`) source?.request(rootId, opened.epoch)
  return opened.status === `opened` || opened.status === `plain` ? opened.text : null
}

/** The digest's messages of `sessionId` opened with its ROOT's keys (a
 *  session row not synced yet = itself as the root). */
export function openDigestMessages<M extends { body: string; card: Card | null } & SealedRowFields>(
  sessionId: string,
  messages: M[],
  rootOf: (sessionId: string) => string,
  source: KeySource | undefined = currentKeySource()
): Array<M & OpenedRowFields> {
  if (messages.length === 0) return []
  const rootId = rootOf(sessionId)
  return messages.map((message) => openMessageWith(message, rootId, source))
}

/** #EXP-1399 × EXP-1459: an escalated card's ORIGIN lives in another tree;
 *  when this install cannot open it there, the mirror's `card.sealedCard`
 *  (the same card sealed to the MIRROR's tree, contract addendum 3) stands
 *  in for it. `rootOf` = the mirror message's root. */
export function resolveSealedMirrors<M extends { id: string; card: Card | null; locked?: LockedReason | null; attachmentIds?: readonly string[] | null }>(
  messages: M[],
  rootOf: (message: M) => string,
  source: KeySource | undefined
): M[] {
  const lockedOrigins = new Map<string, M>()
  for (const message of messages) if (message.locked && message.card) lockedOrigins.set(message.id, message)
  if (lockedOrigins.size === 0 || !source) return messages
  // The copy asks for no key of its own.
  const quiet: KeySource = { userId: source.userId, keysFor: (rootId) => source.keysFor(rootId), request: () => {} }
  const standIns = new Map<string, Pick<OpenedRowFields, `filesRefused` | `attachmentIds`> & { card: Card | null }>()
  for (const message of messages) {
    const card = message.card
    if (card?.kind !== `ask` || typeof card.messageId !== `string` || !lockedOrigins.has(card.messageId)) continue
    const copy = card.sealedCard
    if (!copy || typeof copy !== `object` || Array.isArray(copy)) continue
    // The copy names the origin's files, which the origin's row still lists.
    const { attachmentIds } = lockedOrigins.get(card.messageId)!
    const opened = openMessageWith({ body: ``, card: copy as Card, ...(attachmentIds === undefined ? {} : { attachmentIds }) }, rootOf(message), quiet)
    if (opened.locked || !(`sealed` in copy)) continue
    const { card: standIn, filesRefused } = opened
    standIns.set(card.messageId, { card: standIn, ...(filesRefused ? { filesRefused } : {}), ...(opened.attachmentIds ? { attachmentIds: opened.attachmentIds } : {}) })
  }
  if (standIns.size === 0) return messages
  return messages.map((message) => {
    const standIn = standIns.get(message.id)
    return standIn ? { ...message, ...standIn, locked: null } : message
  })
}
