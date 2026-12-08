// EXP-1459: THE web path for a person's `sessions.send` and
// `sessions.answer`: seal-send.ts over this tab's KeyHolder and the synced
// collections, then the tRPC call. Every composer, menu line and surface
// reply sends through `sendSessionMessage`; every card answer through
// `answerSessionCard`.

import type { SessionsSendInput } from "@exp/db-schema/domain"
import {
  deviceCollection,
  messageCollection,
  sessionCollection,
  userCollection,
} from "@/lib/collections"
import type { CardAnswerInput } from "@/lib/sessions/card-answer"
import { chatTeamIds, issueIdsInTeams } from "@/lib/chat-teams"
import { trpc } from "@/lib/trpc-client"
import { awaitKeyHolder, currentKeyHolder } from "./current-key-holder"
import { SEALED_BODY_PREFIX } from "@exp/domain-contract/sealed-content"
import { NoKeyError, sealAnswerInput, cardInTree, sendSealed, sendSealedAction, type SealDeps, type SealSessionRow } from "./seal-send"
import { openCardCached } from "./sealed-open"
import { ownAssistantAgent } from "./own-assistant"

type TrpcOptions = Parameters<typeof trpc.sessions.send.mutate>[1]

const quiet = { context: { skipErrorToast: true } }

function sealDeps(): SealDeps {
  const holder = currentKeyHolder()
  return {
    holder,
    // The holder belongs to the signed-in account.
    get me() {
      return currentKeyHolder()?.userId ?? holder?.userId ?? ``
    },
    session: (id) => sessionCollection.get(id) as SealSessionRow | undefined,
    sessions: () => [...sessionCollection.values()] as SealSessionRow[],
    deviceRowIds: (machineId) =>
      [...deviceCollection.values()].filter((row) => row.deviceId === machineId).map((row) => row.id),
    myInstalls: () => trpc.installs.mine.query(undefined, quiet),
    teamInstalls: (teamId) => (teamId ? trpc.installs.list.query({ teamId }, quiet) : Promise.resolve([])),
    userIdsByEmail: (emails) => {
      const wanted = new Set(emails)
      return [...userCollection.values()]
        .filter((row) => typeof row.email === `string` && wanted.has(row.email.toLowerCase()))
        .map((row) => row.id)
    },
    // #EXP-2079: over the chat teams (the Assistant's conversation sits in
    // a personal team no issue belongs to).
    issueIdsByIdentifier: (teamId, identifiers, pickedTeamIds) =>
      issueIdsInTeams(chatTeamIds(teamId, pickedTeamIds), identifiers),
    ownAssistantAgent: (agentId) => ownAssistantAgent(agentId, currentKeyHolder()?.userId ?? holder?.userId ?? ``),
    sendTarget: (target) => trpc.sessions.sendTarget.query(target, quiet),
    publicKey: async (rootId) => (await trpc.sessionKeys.publicKeys.query({ rootIds: [rootId] }, quiet))[0],
    requestKey: (rootId) => trpc.sessionKeys.requestKey.mutate({ rootId }, quiet),
    awaitHolder: awaitKeyHolder,
  }
}

/** `sessions.send`, sealed when this browser holds keys; a tree that moved
 *  on behind this tab is re-resolved and re-sealed once (#FEED-248).
 *  `extra` = tRPC-only fields passed beside the sealed input untouched
 *  (#EXP-1958: `cardItem`, a tap on a sealed card). */
export async function sendSessionMessage(
  input: SessionsSendInput,
  options?: TrpcOptions,
  extra?: { cardItem?: { messageId: string; itemId: string }; actionCard?: Record<string, unknown> }
) {
  const deps = sealDeps()
  let attempts = 0
  const { actionCard, ...rest } = extra ?? {}
  return sendSealed(input, deps, (sealed) => {
    // `cardStamps`: a tap hands OPENED text to the writer; what it could
    // not seal (a `clearTree` target) never leaves in clear.
    if (extra?.cardItem && (!sealed.text?.startsWith(SEALED_BODY_PREFIX) || sealed.name)) throw new NoKeyError()
    // A stale tree on the first try is retried, not toasted.
    return trpc.sessions.send.mutate(
      { ...(sealed as SessionsSendInput), ...rest, ...(sealed.actionCard ? { actionCard: sealed.actionCard as never } : {}) },
      attempts++ === 0 ? { ...options, context: { ...options?.context, resealOnStaleTree: true } } : options
    )
  }, actionCard)
}

/** `sessions.answer`; a sealed card's answer is re-sealed inside it. */
export async function answerSessionCard(messageId: string, input: CardAnswerInput, options?: TrpcOptions) {
  const row = messageCollection.get(messageId) as MessageLike | undefined
  const root = row ? (sessionCollection.get(row.rootId) as SealSessionRow | undefined) : undefined
  // #EXP-1561: a dismiss carries no answer to seal (the clear flag says it).
  const payload =
    row && !input.dismissed ? sealAnswerInput(row, root, input, currentKeyHolder(), await standInFor(row, root)) : input
  return trpc.sessions.answer.mutate(
    { messageId, ...payload } as Parameters<typeof trpc.sessions.answer.mutate>[0],
    options as Parameters<typeof trpc.sessions.answer.mutate>[1]
  )
}

type MessageLike = { id: string; card: Record<string, unknown> | null; rootId: string }

/** An escalated origin this install cannot open: its mirror's copy (sealed
 *  to the mirror's tree) and the origin tree's current public key. */
async function standInFor(origin: MessageLike, root: SealSessionRow | undefined) {
  const holder = currentKeyHolder()
  if (!holder || !origin.card || typeof origin.card.sealed !== `string`) return undefined
  if (openCardCached(origin.card, holder.keysFor(origin.rootId)).status === `opened`) return undefined
  for (const value of messageCollection.values()) {
    const mirror = value as MessageLike
    const card = mirror.card
    if (card?.kind !== `ask` || card.messageId !== origin.id || !card.sealedCard) continue
    const opened = openCardCached(card.sealedCard as Record<string, unknown>, holder.keysFor(mirror.rootId))
    if (opened.status !== `opened`) continue
    const key =
      root?.sealPublicKey && root.sealEpoch
        ? { epoch: root.sealEpoch, publicKey: root.sealPublicKey }
        : (await trpc.sessionKeys.publicKeys.query({ rootIds: [origin.rootId] }, quiet))[0]
    return key ? { card: opened.card, key: { epoch: key.epoch, publicKey: key.publicKey } } : undefined
  }
  return undefined
}

/** #VAPP-342: an app's typed session write, sealed like the composer's send
 *  and card answer (`sendSealedAction`) over this tab's key holder; `read`
 *  = the tools/call its answer's card is read with (`exponential_sessions get`). */
export function sealedActionCall(
  name: string,
  args: Record<string, unknown>,
  call: (args: Record<string, unknown>) => Promise<unknown>,
  read: (tool: string, args: Record<string, unknown>) => Promise<unknown>
): Promise<unknown> {
  const findCard = async (sessionId: string, messageId: string | undefined) =>
    cardInTree(await read(`exponential_sessions`, { op: `get`, id: sessionId, messages: 100 }), sessionId, messageId)
  return sendSealedAction(name, args, { ...sealDeps(), findCard }, call)
}
