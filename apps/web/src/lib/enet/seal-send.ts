// EXP-1459: a person's `sessions.send` / `sessions.answer` sealed before it
// leaves the browser (fixtures/sealed-content.json; wire names: #EXP-1458
// contract addenda 1+2):
//   - `text` = a body envelope to the target's ROOT key;
//   - a root WITHOUT a key: an existing one gets it first
//     (`sessionKeys.create`); a root the send creates (a new chat, the
//     first message to an agent or an app) carries it inline as
//     `seal: {installId, publicKey, epoch: 1, wraps}`, which the server
//     stores in the same transaction;
//   - `name` → `sealedName` (writes `sessions.sealed_title`);
//   - `@email` mentions → clear `mentionUserIds` (the server can no longer
//     read the body); attachments stay the clear `attachmentIds`, their
//     lines go INSIDE the text (#EXP-1683, `withAttachmentEmbeds`);
//   - an answer to a SEALED card = `sealedCard` (the full card with the
//     answer in it, re-sealed) beside the clear `decision` / `fresh`.
// #EDE-97 (sealed-content.json `clearTree`): NO silent plaintext. Only a
// root an outside MCP client started (`clear_tree`) takes plaintext; any
// other text waits for this tab's key holder (`holderWaitMs`) and, for a
// keyless tree this install may not key, for its device's key
// (`keyWaitMs`); a text that still cannot be sealed FAILS with
// `NO_KEY_REFUSAL` (the failed-send toast), nothing leaves in clear.
// #EXP-1960 (`clearTree.keylessCases`): a failed `sessionKeys.create` is
// read (`createFailure` -> `keylessStep`): a blip is retried, a wrap the
// server refuses is retried with this account's installs only, and a tree
// this install may not key asks its DEVICES to key it
// (`sessionKeys.requestKey`) before its key is waited for; the bare wait
// is left only for a real NOT_FOUND (or an older server).
// #EXP-2123 (install-trust.json `keyMaker`): an install that WAITS for
// approval makes no key (it would wrap it for itself only): a keyless tree
// asks its devices like one it may not key, and the first message of a new
// chat fails with `NO_KEY_REFUSAL`.

import type { SessionsSendInput } from "@exp/db-schema/domain"
import {
  createFailure,
  dedupedSendStep,
  isStaleTreeRefusal,
  keylessStep,
  type CreateFailure,
  type RequestKeyAnswer,
  NO_KEY_REFUSAL,
  SEAL_CREATE_ATTEMPTS,
  SEAL_CREATE_RETRY_MS,
  SEAL_HOLDER_WAIT_MS,
  SEAL_KEY_WAIT_MS,
  sealBody,
  sealCard,
  withAttachmentEmbeds,
  type AttachmentUpload,
} from "@exp/domain-contract/sealed-content"
import { isKeyMakerRefusal, keyMakerStep } from "@exp/domain-contract/install-trust"
import { actionFailure, answerSeals, sealedAnswerArg, sealedCallArgs } from "@exp/domain-contract/app-actions"
import { extractIssueRefs } from "@/lib/issue-refs"
import { extractMentionEmails } from "@/lib/mention-refs"
import { answeredCard, type CardAnswerInput } from "@/lib/sessions/card-answer"
import type { KeyHolder, ReaderInstall } from "./key-holder"
import { openCardCached } from "./sealed-open"

type Card = Record<string, unknown>

/** The synced `sessions` columns sealing reads. */
export type SealSessionRow = {
  id: string
  rootId: string | null
  parentId: string | null
  teamId: string
  userId: string
  deviceId: string | null
  agentId?: string | null
  appId?: string | null
  shared: boolean
  sealPublicKey?: string | null
  sealEpoch?: number | null
  /** The conversation root's Teams pick (`sessions.scope_team_ids`). */
  scopeTeamIds?: string[] | null
  /** #EDE-97: an outside MCP client's root: plaintext for life. */
  clearTree?: boolean | null
}

/** An install a tree key may be wrapped for (`installs.mine` / `installs.list`). */
export type InstallRow = ReaderInstall & { userId?: string; deviceId?: string | null; revokedAt?: unknown }

export type SealDeps = {
  holder: (Pick<KeyHolder, `userId` | `installId` | `newTreeKey` | `keep` | `createTree` | `current` | `keysFor`> & Partial<Pick<KeyHolder, `adoptNewRoot` | `trust` | `makesKeys` | `fetchKey`>>) | undefined
  me: string
  session: (id: string) => SealSessionRow | undefined
  sessions: () => readonly SealSessionRow[]
  /** The devices rows (uuid) of a machine id (`sessions.device_id`). */
  deviceRowIds: (machineId: string) => string[]
  myInstalls: () => Promise<InstallRow[]>
  teamInstalls: (teamId: string) => Promise<InstallRow[]>
  userIdsByEmail: (emails: string[]) => string[]
  /** Issue ids of `#IDENT` refs (unknown ones dropped). #EXP-2079
   *  (agent-settings.json `assistant.chatTeams` (1)): resolved over the CHAT
   *  TEAMS of a session / agent of `teamId` whose root's Teams pick is
   *  `pickedTeamIds`; an identifier found in several = the first team's. */
  issueIdsByIdentifier: (
    teamId: string | undefined,
    identifiers: string[],
    pickedTeamIds?: readonly string[] | null
  ) => string[]
  /** #FEED-248: the server's word on the caller's conversation with an
   *  agent / app (`sessions.sendTarget`): the synced store is a cache. */
  sendTarget: (input: { agentId?: string; appId?: string }) => Promise<ServerTarget>
  /** #EXP-2161: whether an agent is the caller's own Assistant (its
   *  conversation is the one root a member space's install reads). */
  ownAssistantAgent?: (agentId: string) => boolean
  /** The server's current key of a root (`sessionKeys.publicKeys`), if keyed. */
  publicKey: (rootId: string) => Promise<TreePublicKey | undefined>
  /** #EXP-1960: `sessionKeys.requestKey`: the tree's devices key it. */
  requestKey?: (rootId: string) => Promise<RequestKeyResult>
  /** #EDE-97: this tab's key holder once it runs (registering its install
   *  when it has none), within `ms`; undefined = none came. Absent = no wait. */
  awaitHolder?: (ms: number) => Promise<SealDeps[`holder`]>
  /** Test seam: waits between key polls (default: a timer). */
  sleep?: (ms: number) => Promise<void>
  /** Test seam: the key waits (default: the fixture's). */
  waits?: { holderMs: number; keyMs: number; pollMs: number; createRetryMs?: number }
}

/** #EXP-1950: a signed wrap of that epoch for another install (`acceptVouch`). */
export type Vouch = { recipientEndpointId: string; wrapped: string; signature: string; signerEndpointId: string }
export type TreePublicKey = { epoch: number; publicKey: string; vouch?: Vouch | null }
export type RequestKeyResult =
  | { state: `keyed`; epoch: number; publicKey: string }
  | { state: `clear` }
  | { state: `requested` }
  | { state: `noHost` }
export type ServerTarget = {
  rootId: string | null
  epoch: number | null
  publicKey: string | null
  /** #EDE-97: an outside MCP client's conversation (absent on an older server = not). */
  clearTree?: boolean
  /** #EXP-1950: a signed wrap of that epoch vouching for `publicKey`. */
  vouch?: Vouch | null
}

export type SealedSendInput = SessionsSendInput & {
  seal?: { installId: string; publicKey: string; epoch: 1; wraps: Array<{ installId: string; wrapped: string }> }
  sealedName?: string
  mentionUserIds?: string[]
  refIssueIds?: string[]
  /** #EXP-2067 (chat-express.json ACTIONS): a press's `action` card (tRPC
   *  only), sealed beside the body like the composer seals the text. */
  actionCard?: Card
}

export type SealedSend = {
  input: SealedSendInput
  /** Call with the send's result: keeps a tree key the send created. */
  after: (result: { sessionId: string }) => Promise<void>
}

const uploads = new Map<string, AttachmentUpload>()

/** #EXP-1683: a session upload this tab made, for its sealed attachment line. */
export function rememberSessionUpload(id: string, upload: AttachmentUpload): void {
  uploads.set(id, upload)
}

const noop = async (_result: { sessionId: string }) => {}

/** #EDE-97: a text that cannot be sealed: the send fails, nothing leaves. */
export class NoKeyError extends Error {
  constructor() {
    super(NO_KEY_REFUSAL)
    this.name = `NoKeyError`
  }
}

const CLEAR = Symbol(`clear`)

/** A tRPC error's code (`TRPCClientError.data.code`); none = no answer. */
function errorCode(error: unknown): string | undefined {
  const data = (error as { data?: { code?: unknown } } | null)?.data
  return typeof data?.code === `string` ? data.code : undefined
}

/** The root a send lands in, when it exists already. */
export function targetRoot(input: SessionsSendInput, deps: Pick<SealDeps, `session` | `sessions` | `me`>): SealSessionRow | undefined {
  const rootOf = (id: string | undefined) => {
    const row = id ? deps.session(id) : undefined
    return row ? (deps.session(row.rootId ?? row.id) ?? (row.parentId === null ? row : undefined)) : undefined
  }
  if (input.sessionId) return rootOf(input.sessionId)
  if (input.parentId) return rootOf(input.parentId)
  if (input.agentId || input.appId) {
    // The caller's own conversation with the agent / editor of the app.
    return deps
      .sessions()
      .find(
        (row) =>
          row.parentId === null &&
          row.userId === deps.me &&
          (input.agentId ? row.agentId === input.agentId : row.appId === input.appId)
      )
  }
  return undefined
}

function live(rows: InstallRow[]): InstallRow[] {
  return rows.filter((row) => !row.revokedAt)
}

/** Who a writer wraps a tree key for: the installs it can name as readers
 *  (the server refuses anything else). Holders fill the rest via `pending`. */
async function readersFor(
  root: { teamId: string; userId: string; shared: boolean; deviceId: string | null },
  deps: SealDeps
): Promise<ReaderInstall[]> {
  const out = new Map<string, ReaderInstall>()
  const add = (row: InstallRow) =>
    out.set(row.installId, { installId: row.installId, x25519Public: row.x25519Public, endpointId: row.endpointId ?? null, userId: row.userId ?? null })
  if (root.userId === deps.me || root.shared) for (const row of live(await deps.myInstalls())) add(row)
  // `installs.list` names an install's device by its MACHINE id (the
  // `sessions.device_id`); a devices row uuid is accepted too (#EXP-1960:
  // matching only row uuids never wrapped for a teammate's shared host).
  const deviceIds = root.deviceId ? new Set([root.deviceId, ...deps.deviceRowIds(root.deviceId)]) : new Set<string>()
  if (root.shared || root.deviceId) {
    const team = live(await deps.teamInstalls(root.teamId).catch(() => []))
    for (const row of team) {
      if (root.shared || (row.deviceId && deviceIds.has(row.deviceId))) add(row)
    }
  }
  return [...out.values()]
}

/** `mentionUserIds` for the text's `@email` tokens (none = omitted). */
export function mentionUserIds(text: string | undefined, deps: Pick<SealDeps, `userIdsByEmail`>): string[] | undefined {
  const emails = text ? extractMentionEmails(text) : []
  if (emails.length === 0) return undefined
  const ids = [...new Set(deps.userIdsByEmail(emails))]
  return ids.length > 0 ? ids : undefined
}

/** `refIssueIds` for the text's `#IDENT` refs (none = omitted). */
export function refIssueIds(
  text: string | undefined,
  teamId: string | undefined,
  deps: Pick<SealDeps, `issueIdsByIdentifier`>,
  pickedTeamIds?: readonly string[] | null
): string[] | undefined {
  const identifiers = text ? extractIssueRefs(text) : []
  if (identifiers.length === 0) return undefined
  const ids = [...new Set(deps.issueIdsByIdentifier(teamId, identifiers, pickedTeamIds))]
  return ids.length > 0 ? ids : undefined
}

/** #FEED-248 (sealed-content.json `staleTree`): `fresh` = the store was
 *  wrong once (the server refused the key write): resolve the tree from
 *  the server alone. */
export async function sealSendInput(
  input: SessionsSendInput,
  deps: SealDeps,
  options: { fresh?: boolean; actionCard?: Card } = {}
): Promise<SealedSend> {
  const hasText = typeof input.text === `string` && input.text.length > 0
  const actionCard = options.actionCard
  if (!hasText && !input.name && !actionCard) return { input, after: noop }
  const mentions = mentionUserIds(input.text, deps)
  const root = targetRoot(input, deps)
  // The turn's teams: the pick this send carries, else the root's stored one.
  const picked = input.scopeTeamIds !== undefined ? input.scopeTeamIds : (root?.scopeTeamIds ?? null)
  const refs = refIssueIds(input.text, root?.teamId ?? input.teamId, deps, picked)
  const clearMeta = { ...(mentions ? { mentionUserIds: mentions } : {}), ...(refs ? { refIssueIds: refs } : {}) }

  const plain = { input: { ...input, ...clearMeta, ...(actionCard ? { actionCard } : {}) }, after: noop }
  // #EDE-97: an outside MCP client's tree is the one place for plaintext.
  if (root?.clearTree) return plain
  const waits = deps.waits ?? { holderMs: SEAL_HOLDER_WAIT_MS, keyMs: SEAL_KEY_WAIT_MS, pollMs: 1000 }
  const sleep = deps.sleep ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)))
  const holder = deps.holder ?? (await deps.awaitHolder?.(waits.holderMs).catch(() => undefined))
  if (!holder) throw new NoKeyError()
  /** A keyless tree this install may not key: its device's claim keys it. */
  const awaitKey = async (rootId: string) => {
    const deadline = Date.now() + waits.keyMs
    for (;;) {
      const key = await deps.publicKey(rootId).catch(() => undefined)
      if (key) return key
      const left = deadline - Date.now()
      if (left <= 0) throw new NoKeyError()
      await sleep(Math.min(left, waits.pollMs))
    }
  }
  const fresh = options.fresh === true
  // #EXP-2161: a conversation the store has not synced is known by its agent.
  const ownAssistant = !input.sessionId && !input.parentId && !!input.agentId && (deps.ownAssistantAgent?.(input.agentId) ?? false)
  // #FEED-248: the conversation with an agent / app the store does not
  // have (a missed sync, another device started it) may well exist: ask.
  const conversation = !input.sessionId && !input.parentId && !!(input.agentId || input.appId)
  const target =
    conversation && (!root || fresh)
      ? await deps.sendTarget({ agentId: input.agentId, appId: input.appId }).catch(() => undefined)
      : undefined
  // #EDE-97: a clear conversation the store does not know as one yet.
  if (target?.clearTree) return plain
  /** #EXP-1960: a tree this install may not key: its devices are asked
   *  to; their key is waited for, a tree no device hosts fails at once. */
  const askDevice = async (rootId: string) => {
    let answer: RequestKeyAnswer = `error`
    let result: RequestKeyResult | undefined
    try {
      result = deps.requestKey ? await deps.requestKey(rootId) : undefined
      answer = result?.state ?? `error`
    } catch (error) {
      answer = errorCode(error) === `NOT_FOUND` ? `notFound` : `error`
    }
    const step = keylessStep({ answer })
    if (step === `plain`) return CLEAR
    if (step === `failed`) throw new NoKeyError()
    if (step === `sealed` && result?.state === `keyed`) return { epoch: result.epoch, publicKey: result.publicKey }
    return awaitKey(rootId)
  }
  /** #EXP-2123: whether this install makes keys (joined; no trust = as before). */
  const joined = async () => (holder.makesKeys ? holder.makesKeys() : true)
  /** A keyless root this install keys first (`sessionKeys.create`); a
   *  failure takes the fixture's `keylessStep`, never a silent wait. */
  const keyFirst = async (rootId: string, readers: Parameters<typeof readersFor>[0]) => {
    let ownOnly = false
    for (let attempt = 1; ; attempt++) {
      let failure: CreateFailure
      try {
        const wraps = ownOnly ? live(await deps.myInstalls()) : await readersFor(readers, deps)
        // Not among the readers it can name: this install may not key it.
        if (!wraps.some((row) => row.installId === holder.installId)) failure = `notReader`
        // #EXP-2123: an install that waits makes no key: its devices are asked.
        else if (keyMakerStep({ joined: await joined(), write: `firstKey` }) !== `make`) failure = `notReader`
        else return await holder.createTree(rootId, wraps)
      } catch (error) {
        const message = error instanceof Error ? error.message : undefined
        // The server lists this install as waiting: the same step.
        failure = isKeyMakerRefusal(message) ? `notReader` : createFailure({ code: errorCode(error), message })
      }
      switch (keylessStep({ failure, attempt, ownOnly })) {
        case `plain`:
          return CLEAR
        case `serverKey`:
          return (await deps.publicKey(rootId).catch(() => undefined)) ?? askDevice(rootId)
        case `retryOwn`:
          ownOnly = true
          break
        case `retry`:
          await sleep((waits.createRetryMs ?? SEAL_CREATE_RETRY_MS) * attempt)
          break
        case `requestKey`:
          return askDevice(rootId)
        default:
          throw new NoKeyError()
      }
      if (attempt >= SEAL_CREATE_ATTEMPTS + 1) throw new NoKeyError()
    }
  }

  let key: { epoch: number; publicKey: string; vouch?: Vouch | null }
  let after = noop
  /** The existing root the key belongs to (R3 below); none for a new root. */
  let keyRoot: string | undefined
  let seal: SealedSendInput[`seal`]
  if (target?.rootId) {
    const known = target.epoch && target.publicKey ? { epoch: target.epoch, publicKey: target.publicKey } : undefined
    const held =
      known ??
      (await keyFirst(target.rootId, {
        teamId: root?.teamId ?? input.teamId ?? ``,
        userId: deps.me,
        shared: false,
        deviceId: root?.deviceId ?? null,
      }))
    if (held === CLEAR) return plain
    key = known ? { ...held, vouch: target.vouch ?? null } : held
    keyRoot = target.rootId
  } else if (root && !(target && fresh)) {
    const synced = root.sealPublicKey && root.sealEpoch ? { epoch: root.sealEpoch, publicKey: root.sealPublicKey } : undefined
    const known = fresh ? ((await deps.publicKey(root.id).catch(() => undefined)) ?? synced) : synced
    const held = known ?? holder.current(root.id) ?? (await keyFirst(root.id, root))
    if (held === CLEAR) return plain
    key = held
    keyRoot = root.id
  } else if (fresh && (input.sessionId || input.parentId) && !conversation) {
    // A session the store does not have: its key, when it is a keyed root.
    key = await awaitKey((input.sessionId ?? input.parentId)!)
    keyRoot = input.sessionId ?? input.parentId ?? undefined
  } else {
    // A root this send creates: its first key rides inline. #EXP-2123: an
    // install that waits makes none; the send fails, no root is made.
    if (keyMakerStep({ joined: await joined(), write: `newRoot` }) !== `make`) throw new NoKeyError()
    const created = holder.newTreeKey(
      await readersFor({ teamId: input.teamId ?? ``, userId: deps.me, shared: false, deviceId: input.deviceId ?? null }, deps),
      ownAssistant
    )
    key = { epoch: created.epoch, publicKey: created.publicKey }
    seal = { installId: holder.installId, publicKey: created.publicKey, epoch: 1, wraps: created.wraps }
    // tRPC only, beside the MCP-shared input (use-session-outbox.ts).
    const keyed = typeof (input as { clientMessageId?: unknown }).clientMessageId === `string`
    const named = !conversation && !!(input.sessionId || input.parentId)
    after = async (result: { sessionId: string }) => {
      // #EXP-2141 (`dedupedSend`): a keyed send may be answered with the row
      // another send stored, whose key the tree has: this one's would lock it.
      const rootId = deps.session(result.sessionId)?.rootId ?? result.sessionId
      const server = keyed ? ((await deps.publicKey(rootId).catch(() => undefined)) ?? null) : null
      const step = dedupedSendStep({ keyed, own: created, server })
      // A named session was no new root: a key of another epoch is its own.
      if (server && (step === `fetch` || (named && server.epoch !== created.epoch))) {
        await holder.fetchKey?.(rootId, server.epoch)
        return
      }
      await (holder.adoptNewRoot ? holder.adoptNewRoot(result.sessionId, created) : holder.keep(result.sessionId, created.epoch, created.secret))
    }
  }

  // #EXP-1950 R2 + R3 (install-trust.json `sealCases`): only to the key of
  // a held secret of that epoch, or one a pinned install vouched for;
  // release 1 seals an unvouched key and records it, never a refused one.
  const rootOfKey = keyRoot ? (deps.session(keyRoot)?.rootId ?? keyRoot) : undefined
  if (rootOfKey && holder.trust) {
    const secret = holder.keysFor(rootOfKey).get(key.epoch)
    const seals = {
      rootId: rootOfKey,
      epoch: key.epoch,
      publicKey: key.publicKey,
      held: secret ? { secret, record: holder.trust.recordOf(rootOfKey, key.epoch) } : null,
      vouch: key.vouch ?? null,
    }
    const verdict = ownAssistant ? holder.trust.seal(seals, true) : holder.trust.seal(seals)
    if (!verdict.seal) throw new NoKeyError()
  }

  const { name, ...rest } = input
  const sealed: SealedSendInput = {
    ...rest,
    ...(hasText
      ? { text: sealBody(key.publicKey, key.epoch, withAttachmentEmbeds(input.text!, input.attachmentIds ?? [], (id) => uploads.get(id))) }
      : {}),
    ...(name ? { sealedName: sealBody(key.publicKey, key.epoch, name) } : {}),
    ...(actionCard ? { actionCard: sealCard(key.publicKey, key.epoch, actionCard) } : {}),
    ...clearMeta,
    ...(seal ? { seal } : {}),
  }
  return { input: sealed, after }
}

/** #FEED-248: `sessions.send` through `sealSendInput`; a refused key write
 *  (the tree moved on behind this writer's store) re-resolves the tree from
 *  the server, re-seals and re-sends ONCE by itself. */
export async function sendSealed<R extends { sessionId: string }>(
  input: SessionsSendInput,
  deps: SealDeps,
  send: (input: SealedSendInput) => Promise<R>,
  actionCard?: Card
): Promise<R> {
  const attempt = async (fresh: boolean) => {
    const sealed = await sealSendInput(input, deps, { fresh, ...(actionCard ? { actionCard } : {}) })
    const result = await send(sealed.input)
    await sealed.after(result).catch(() => {})
    return result
  }
  try {
    return await attempt(false)
  } catch (error) {
    const message = error instanceof Error ? error.message : undefined
    // #EXP-2123: the server refused a new root's key from this install (it waits).
    if (isKeyMakerRefusal(message)) throw new NoKeyError()
    if (!isStaleTreeRefusal(message)) throw error
    return attempt(true)
  }
}

/** #VAPP-342: the card an app's `answer` answers (`id`, its tree's root). */
export type ActionCard = { id: string; card: Card | null; rootId: string }

/** #VAPP-342 (app-actions.json `sealedWrites`): an app's typed
 *  `exponential_sessions_send` sealed like the composer's send and card
 *  answer, then run as its tools/call (`call`: the via-app claim and all).
 *  The `answer` first (`sealActionAnswer`), then the text with the
 *  sealer's `keys` (`sealedCallArgs`). A refused result (`isError`) throws
 *  its sentence, so a tree that moved on is re-sealed once; the result's
 *  `sessionId` keeps a key the send created. */
export async function sendSealedAction(
  name: string,
  args: Record<string, unknown>,
  deps: SealDeps & { findCard: (sessionId: string, messageId: string | undefined) => Promise<ActionCard | undefined> },
  call: (args: Record<string, unknown>) => Promise<unknown>
): Promise<unknown> {
  const answered = await sealActionAnswer(args, deps)
  const sent = await sendSealed(answered as SessionsSendInput, deps, async (sealed) => {
    const result = await call(sealedCallArgs(answered, sealed as Record<string, unknown>))
    const failure = actionFailure(name, args, result)
    if (failure) throw new Error(failure.description)
    return { sessionId: resultSessionId(result), result }
  })
  return sent.result
}

const LOCKED_ANSWER = `This card is end-to-end encrypted and this browser holds no key for it yet`

/** #VAPP-342: the call with its `answer` to a SEALED card re-sealed inside
 *  the card (`sealedAnswerArg`); a plaintext card's answer as given. A card
 *  this install cannot open, or none found in a keyed tree, throws:
 *  nothing leaves in clear. */
export async function sealActionAnswer(
  args: Record<string, unknown>,
  deps: Pick<SealDeps, `holder` | `session` | `awaitHolder` | `waits`> & { findCard: (sessionId: string, messageId: string | undefined) => Promise<ActionCard | undefined> }
): Promise<Record<string, unknown>> {
  if (!answerSeals(args)) return args
  const answer = args.answer as Record<string, unknown>
  const sessionId = typeof args.sessionId === `string` ? args.sessionId : undefined
  const row = sessionId ? deps.session(sessionId) : undefined
  const root = row ? deps.session(row.rootId ?? row.id) : undefined
  const found = sessionId ? await deps.findCard(sessionId, typeof answer.messageId === `string` ? answer.messageId : undefined) : undefined
  if (!found) {
    if (root?.sealEpoch != null) throw new Error(LOCKED_ANSWER)
    return args
  }
  if (!found.card || typeof found.card.sealed !== `string`) return args
  const holder = deps.holder ?? (await deps.awaitHolder?.(deps.waits?.holderMs ?? SEAL_HOLDER_WAIT_MS).catch(() => undefined))
  const sealed = sealAnswerInput(found, deps.session(found.rootId), answer as CardAnswerInput, holder)
  const sealedCard = `sealedCard` in sealed ? (sealed.sealedCard as Record<string, unknown> | undefined) : undefined
  if (!sealedCard) throw new Error(LOCKED_ANSWER)
  return { ...args, answer: sealedAnswerArg(answer, found.id, sealedCard) }
}

/** #VAPP-342: the card a call answers out of an `exponential_sessions get`
 *  result: `messageId`, else `sessionId`'s newest unanswered question or
 *  plan card (the gateway's `find_card`). */
export function cardInTree(result: unknown, sessionId: string, messageId: string | undefined): ActionCard | undefined {
  const tree = resultJson(result) as { root?: { id?: unknown }; messages?: unknown } | undefined
  const rootId = typeof tree?.root?.id === `string` ? tree.root.id : undefined
  const messages = Array.isArray(tree?.messages) ? (tree.messages as Record<string, unknown>[]) : []
  if (!rootId) return undefined
  for (const m of [...messages].reverse()) {
    if (!m || typeof m !== `object` || typeof m.id !== `string`) continue
    const card = m.card && typeof m.card === `object` ? (m.card as Card) : null
    const pick = messageId
      ? m.id === messageId
      : m.sessionId === sessionId && (m.answeredAt === null || m.answeredAt === undefined) && (card?.kind === `question` || card?.kind === `plan`)
    if (pick) return { id: m.id, card, rootId }
  }
  return undefined
}

function resultJson(result: unknown): unknown {
  const content = (result as { content?: unknown } | null)?.content
  for (const item of Array.isArray(content) ? content : []) {
    if (!item || typeof item !== `object` || typeof (item as { text?: unknown }).text !== `string`) continue
    try {
      return JSON.parse((item as { text: string }).text)
    } catch {
      // A sentence, not JSON.
    }
  }
  return undefined
}

/** A tools/call result's `sessionId` (its JSON text), else ``. */
function resultSessionId(result: unknown): string {
  const id = (resultJson(result) as { sessionId?: unknown } | undefined)?.sessionId
  return typeof id === `string` ? id : ``
}

/** `sessions.answer`'s input: a SEALED card's answer re-sealed inside the
 *  full card (`sealedCard`), else the plaintext answer as before.
 *  `standIn` = an escalated origin this install cannot open: its mirror's
 *  opened copy, re-sealed to the ORIGIN tree's current key. */
export function sealAnswerInput(
  message: { card: Card | null; rootId: string },
  root: SealSessionRow | undefined,
  input: CardAnswerInput,
  holder: Pick<KeyHolder, `keysFor` | `current`> | undefined,
  standIn?: { card: Card; key: { epoch: number; publicKey: string } }
): CardAnswerInput | { decision?: `approved` | `rejected`; fresh?: boolean; sealedCard: Card; attachmentIds?: string[] } {
  if (!message.card || typeof message.card.sealed !== `string`) return input
  const locked = new Error(`This card is end-to-end encrypted and this browser holds no key for it yet`)
  const opened = holder ? openCardCached(message.card, holder.keysFor(message.rootId)) : null
  const full = opened?.status === `opened` ? opened.card : standIn?.card
  if (!full) throw locked
  const answered = answeredCard(full as never, input)
  if (!answered.ok) throw new Error(answered.message)
  const key =
    root?.sealPublicKey && root.sealEpoch
      ? { epoch: root.sealEpoch, publicKey: root.sealPublicKey }
      : (holder?.current(message.rootId) ?? standIn?.key)
  if (!key) throw locked
  // #EXP-2740: the annotations are content: sealed inside the card, never clear.
  const inner = input.annotations?.length ? { ...(answered.card as Card), answerAnnotations: input.annotations } : answered.card
  const sealedCard = sealCard(key.publicKey, key.epoch, inner as Card)
  return {
    ...(input.decision ? { decision: input.decision } : {}),
    ...(input.fresh !== undefined ? { fresh: input.fresh } : {}),
    // #EXP-2324: the files ride in clear beside it (the server names them).
    ...(input.attachmentIds?.length ? { attachmentIds: input.attachmentIds } : {}),
    sealedCard,
  }
}
