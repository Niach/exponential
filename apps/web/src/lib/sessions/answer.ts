import { assertTreeHasDevice } from "@/lib/spaces/no-device"
import { TRPCError } from "@trpc/server"
import { and, desc, eq, inArray, isNull, sql } from "drizzle-orm"
import { z } from "zod"
import {
  MESSAGE_BODY_MAX,
  PLAN_CARD_LABEL_MAX,
  planCardAnswersSchema,
  QUESTION_CARD_OPTIONS_MAX,
  answerAttachmentCap,
  SEALED_FILES_MAX_ATTACHMENTS,
  sessionAnswerSchema,
  type MessageCard,
  type SessionAnswerInput,
} from "@exp/db-schema/domain"
import { cardState, sessionAnswerVerdict, withdrawnCard } from "@exp/domain-contract/waiting-cards"
import { db } from "@/db/connection"
import { attachments, messages, sessions, type Session } from "@/db/schema"
import { generateTxId } from "@/lib/trpc"
import { assertCanSteer, loadSessionForUser } from "@/lib/sessions/access"
import { answeredCard } from "@/lib/sessions/card-answer"
import type { Db, Tx } from "@/lib/sessions/tx"
import { closeAskMirrors } from "@/lib/sessions/bus"
import { isVoiceConversation } from "@/lib/sessions/brief"
import { inSession, messageWithSession } from "@/lib/sessions/messages"
import { isFileCard } from "@/lib/sessions/sealed"
import { parseFileEnvelope } from "@exp/domain-contract/sealed-file"
import { claimFilesOnto } from "@/lib/sessions/forward-attachments"
import { isAcceptedImageContentType } from "@/lib/storage/issue-attachments"
import { ANSWER_ATTACHMENT_CAPS, PLAN_CARD_COPY, type AnswerAttachment } from "@exp/domain-contract/plan-card"
import { annotationIssue, type Annotation } from "@exp/domain-contract/annotation"

// EXP-1280/NEW-1: answering a question/plan card. ONE write path for the
// chat card (`sessions.answer`, a person), the device's write-back
// (`sessions.resolveCard`) and a parent's or watcher's answer over the bus
// (`sessions.send({sessionId, answer})`): the answer is stamped IN the card
// with `answered_at`, under an "unanswered" guard, so the FIRST answer wins
// and every later one is CONFLICT. The device delivers the answer text to
// the agent off the messages shape; no person message is posted.
// EXP-1458: a sealed card is answered with `sealedCard` only (the device
// reads its own answers out of it); the server derives no answer text.

const uuid = z.string().uuid()

/** #NEW-79: the refusal when anyone but its member answers a voice card. */
export const VOICE_CARD_OWNER_ONLY = `Only the member whose voice conversation this is can answer its cards`

export const cardAnswerInput = z.object({
  messageId: uuid,
  // #EXP-1561: dismiss instead of answering (waiting-cards.json DISMISS).
  dismissed: z.literal(true).optional(),
  answer: z.string().max(MESSAGE_BODY_MAX).optional(),
  decision: z.enum([`approved`, `rejected`]).optional(),
  fresh: z.boolean().optional(),
  feedback: z.string().max(MESSAGE_BODY_MAX).optional(),
  // EXP-1280: a plan's answers by question id, a question's picked labels;
  // the inline surface's data model at answer time.
  answers: z
    .union([
      planCardAnswersSchema,
      z.array(z.string().max(PLAN_CARD_LABEL_MAX)).max(QUESTION_CARD_OPTIONS_MAX),
    ])
    .optional(),
  surfaceData: z.record(z.string(), z.unknown()).optional(),
  // EXP-1458: a SEALED card's answer (the envelope re-sealed with the
  // answers inside; card-answer.ts `answeredSealedCard`).
  sealedCard: sessionAnswerSchema.shape.sealedCard,
  // #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): the answer's pictures
  // and files, claimed onto the card's message and stamped in the card.
  attachmentIds: z.array(uuid).max(SEALED_FILES_MAX_ATTACHMENTS).optional(),
  // #EXP-2740 (annotation.json): the annotated pictures among them.
  annotations: sessionAnswerSchema.shape.annotations,
}).superRefine(answerAttachmentCap)
export type CardAnswerInput = z.infer<typeof cardAnswerInput>

/** The card message + its session (steer-gated) + the answered card. */
export async function loadCardForAnswer(
  database: Db,
  userId: string,
  input: CardAnswerInput
) {
  const [message] = await database
    .select(messageWithSession())
    .from(messages)
    .where(eq(messages.id, input.messageId))
    .limit(1)
  if (!message) throw new TRPCError({ code: `NOT_FOUND`, message: `Message not found` })
  const session = await loadSessionForUser(userId, message.sessionId)
  await assertCanSteer(userId, session)
  // #EXP-2161: a dismiss only closes the card, no device needs to act.
  if (!input.dismissed) await assertTreeHasDevice(database, session.id)
  // #NEW-79: a voice conversation's proposal cards approve calls made in
  // its member's name: only that member answers them.
  if (session.userId !== userId && (await isVoiceConversation(session, database))) {
    throw new TRPCError({ code: `FORBIDDEN`, message: VOICE_CARD_OWNER_ONLY })
  }
  const answered = answeredCard(message.card as MessageCard | null, input)
  if (!answered.ok) throw new TRPCError({ code: answered.code, message: answered.message })
  return { message, session, card: answered.card }
}

/**
 * #FEED-298 (needs-you.json DISMISS): a Needs you row may name an `ask`
 * MIRROR (its origin unreadable, or an older digest): a dismiss of it
 * dismisses the origin's waiting card where the viewer may steer the origin
 * (`messageId`, else that session's newest waiting question/plan), else it
 * closes the mirror alone (its conversation's member steers it). Returns
 * the card message to dismiss, or `closed` with the txid of the mirror's
 * close; null = not a mirror (the plain path).
 */
export async function dismissAskMirror(
  database: typeof db,
  userId: string,
  messageId: string
): Promise<{ messageId: string } | { closed: true; txid: number } | null> {
  const [mirror] = await database
    .select(messageWithSession())
    .from(messages)
    .where(eq(messages.id, messageId))
    .limit(1)
  const card = mirror?.card as { kind?: unknown; sessionId?: unknown; messageId?: unknown } | null | undefined
  if (!mirror || card?.kind !== `ask`) return null
  if (mirror.answeredAt) throw new TRPCError({ code: `CONFLICT`, message: `Already answered` })
  const originId = typeof card.sessionId === `string` ? card.sessionId : mirror.authorSessionId
  if (originId) {
    const origin = await loadSessionForUser(userId, originId).catch(() => null)
    const steers = origin ? await assertCanSteer(userId, origin).then(() => true, () => false) : false
    if (origin && steers) {
      const [waiting] = await database
        .select({ id: messages.id })
        .from(messages)
        .where(
          and(
            inSession(origin.id),
            isNull(messages.answeredAt),
            sql`${messages.card}->>'kind' IN ('question', 'plan')`,
            ...(typeof card.messageId === `string` ? [eq(messages.id, card.messageId)] : [])
          )
        )
        .orderBy(desc(messages.createdAt), desc(messages.id))
        .limit(1)
      if (waiting) return { messageId: waiting.id }
    }
  }
  const session = await loadSessionForUser(userId, mirror.sessionId)
  await assertCanSteer(userId, session)
  return database.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    const now = new Date()
    const closed = await tx
      .update(messages)
      .set({ answeredAt: now, updatedAt: now })
      .where(and(eq(messages.id, mirror.id), isNull(messages.answeredAt)))
      .returning({ id: messages.id })
    if (closed.length === 0) throw new TRPCError({ code: `CONFLICT`, message: `Already answered` })
    return { closed: true as const, txid }
  })
}

/** Stamp `card` + `answered_at` while still unanswered; needs-you clears
 *  once nothing else waits on a person. `claimed` = this call stamped it.
 *  `answeredBy` = the PERSON who answered (null = a session or the device):
 *  the clear field the device words the answer's author from (#EXP-2119).
 */
export async function stampAnsweredCardInTx(
  tx: Tx,
  messageId: string,
  sessionId: string,
  answered: MessageCard,
  answeredBy: string | null,
  files: AnswerFiles | null = null
): Promise<boolean> {
  const now = new Date()
  // #EXP-2324: the answer's files go onto the card's message, named in it.
  const sealed = isFileCard(answered)
  const answerAttachments = files && files.ids.length > 0 ? await claimAnswerAttachments(tx, messageId, files, sealed) : null
  if (sealed) await assertFileAnswer(tx, messageId, answered)
  // #EXP-2740: the annotated pictures, each naming one of those files.
  const answerAnnotations = files?.annotations?.length ? files.annotations : null
  // An encrypted answer names its files inside; the card says nothing of them.
  const withFiles = answerAttachments && !sealed
    ? ({ ...answered, answerAttachments, ...(answerAnnotations ? { answerAnnotations } : {}) } as MessageCard)
    : answered
  const card = answeredBy ? { ...withFiles, answeredBy } : withFiles
  const claimed = await tx
    .update(messages)
    .set({ card, answeredAt: now, updatedAt: now })
    .where(and(eq(messages.id, messageId), isNull(messages.answeredAt)))
    .returning({ id: messages.id })
  if (claimed.length === 0) {
    // The claim above must not outlive a lost race: roll the files back.
    if (answerAttachments) throw new TRPCError({ code: `CONFLICT`, message: `Already answered` })
    return false
  }
  await closeAskMirrors(tx, sessionId, [messageId], now)
  const [{ pending } = { pending: 0 }] = await tx
    .select({ pending: sql<number>`count(*)::int` })
    .from(messages)
    .where(
      and(
        inSession(sessionId),
        isNull(messages.answeredAt),
        sql`${messages.card}->>'kind' IN ('question', 'plan')`
      )
    )
  if (Number(pending) === 0) {
    // NEW-1: a blocked session stays under Needs you whatever waits.
    await tx
      .update(sessions)
      .set({ needsInput: false, updatedAt: now })
      .where(and(eq(sessions.id, sessionId), isNull(sessions.blocked)))
  }
  return true
}

export async function stampAnsweredCard(
  database: typeof db,
  messageId: string,
  sessionId: string,
  card: MessageCard,
  answeredBy: string | null = null,
  files: AnswerFiles | null = null
): Promise<{ claimed: boolean; txid: number }> {
  return database.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    const claimed = await stampAnsweredCardInTx(tx, messageId, sessionId, card, answeredBy, files)
    return { claimed, txid }
  })
}

/**
 * NEW-1: `sessions.send({sessionId, answer})`: answer the target's open
 * card (`messageId`, else its newest unanswered question/plan) inside the
 * send's transaction. CONFLICT once answered (the first answer wins), NOT
 * FOUND with nothing open.
 */
export async function answerSessionCardInTx(
  tx: Tx,
  target: Pick<Session, `id` | `rootId` | `agentId` | `userId` | `teamId`>,
  input: SessionAnswerInput,
  callerId: string | null = null,
  personId: string | null = null,
  uploaderIds: string[] = personId ? [personId] : []
): Promise<{ messageId: string }> {
  // #NEW-79: a session never answers a voice conversation's proposal card
  // (an agent would approve its own calls); its member does, in person.
  // #FEED-287: the conversation itself may WITHDRAW (dismiss) its own card.
  // #FEED-298: its member may always dismiss it (their MCP access too).
  const verdict = sessionAnswerVerdict({
    voice: await isVoiceConversation(target, tx),
    own: callerId === target.id,
    member: personId !== null && personId === target.userId,
    dismissed: input.dismissed === true,
  })
  if (verdict === `voiceOwnerOnly`) {
    throw new TRPCError({
      code: `FORBIDDEN`,
      message: `${VOICE_CARD_OWNER_ONLY}; the conversation itself or its member may withdraw a card (answer: {dismissed: true})`,
    })
  }
  const [message] = await tx
    .select({ id: messages.id, card: messages.card, answeredAt: messages.answeredAt })
    .from(messages)
    .where(
      and(
        inSession(target.id),
        sql`${messages.card}->>'kind' IN ('question', 'plan')`,
        ...(input.messageId ? [eq(messages.id, input.messageId)] : [isNull(messages.answeredAt)])
      )
    )
    .orderBy(desc(messages.createdAt), desc(messages.id))
    .limit(1)
    .for(`update`)
  if (!message) {
    throw new TRPCError({ code: `NOT_FOUND`, message: `This session has no open question or plan` })
  }
  if (message.answeredAt) throw new TRPCError({ code: `CONFLICT`, message: `Already answered` })
  const answered = answeredCard(message.card as MessageCard | null, input)
  if (!answered.ok) throw new TRPCError({ code: answered.code, message: answered.message })
  const files = input.attachmentIds?.length
    ? withAnnotations({ ids: input.attachmentIds, teamId: target.teamId, uploaderIds }, input.annotations)
    : withAnnotations(null, input.annotations)
  const claimed = await stampAnsweredCardInTx(tx, message.id, target.id, answered.card, callerId ? null : personId, files)
  if (!claimed) throw new TRPCError({ code: `CONFLICT`, message: `Already answered` })
  return { messageId: message.id }
}

/** #EXP-2324: the files an answer carries: ids (strip order), the card's
 *  team, who may have uploaded them (the answerer; a hosted agent's host). */
export interface AnswerFiles {
  ids: string[]
  teamId: string
  uploaderIds: string[]
  /** #EXP-2740: the annotated pictures among `ids` (annotation.json). */
  annotations?: Annotation[]
}

/** #EXP-2740 (annotation.json WIRE): an answer's annotations ride with its
 *  files; `annotationIssue` refuses them (BAD_REQUEST naming the issue). */
export function withAnnotations(files: AnswerFiles | null, annotations: Annotation[] | undefined): AnswerFiles | null {
  if (!annotations?.length) return files
  const issue = annotationIssue(annotations, files?.ids ?? [])
  if (issue) throw new TRPCError({ code: `BAD_REQUEST`, message: `annotations: ${issue}` })
  return files ? { ...files, annotations } : null
}

/** #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): claims an answer's files
 *  onto the card's message (forwarding readable message files) and names
 *  them for the card: `{id, name, image}` in the given order. Over the
 *  caps = BAD_REQUEST. */
export async function claimAnswerAttachments(
  tx: Tx,
  messageId: string,
  files: AnswerFiles,
  /** The answer is an envelope with files: these are encrypted, named only
   *  in it, and listed on the message like a sent message's. */
  sealed: boolean
): Promise<AnswerAttachment[]> {
  if (files.uploaderIds.length === 0) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `Only a person or a session acting for one attaches files to an answer` })
  }
  const { ids } = await claimFilesOnto(tx, { ids: files.ids, messageId, teamId: files.teamId, uploaderIds: files.uploaderIds, sealed })
  if (sealed) {
    await tx
      .update(messages)
      .set({ attachmentIds: sql`coalesce(${messages.attachmentIds}, '{}') || ${sql.param(ids, messages.attachmentIds)}::uuid[]` })
      .where(eq(messages.id, messageId))
  }
  const rows = await tx
    .select({ id: attachments.id, filename: attachments.filename, contentType: attachments.contentType })
    .from(attachments)
    .where(inArray(attachments.id, ids))
  const byId = new Map(rows.map((row) => [row.id, row]))
  const named = ids.flatMap((id) => {
    const row = byId.get(id)
    return row ? [{ id, name: row.filename, image: isAcceptedImageContentType(row.contentType) }] : []
  })
  if (sealed) return named
  const images = named.filter((entry) => entry.image).length
  if (images > ANSWER_ATTACHMENT_CAPS.images || named.length - images > ANSWER_ATTACHMENT_CAPS.files) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: PLAN_CARD_COPY.answerAttachmentsLimit })
  }
  return named
}

/** #EXP-2969: a NEW envelope with files on this card names an epoch its tree
 *  holds, and the card's message has encrypted files (its own or the
 *  answer's). A dismiss or a withdrawal keeps the stored one. */
async function assertFileAnswer(tx: Tx, messageId: string, answered: MessageCard): Promise<void> {
  const { sealed } = answered as unknown as { sealed: string }
  const [row] = await tx
    .select({ card: messages.card, sealEpoch: sessions.sealEpoch })
    .from(messages)
    .innerJoin(sessions, eq(sessions.id, messages.rootId))
    .where(eq(messages.id, messageId))
    .limit(1)
  if ((row?.card as { sealed?: unknown } | null)?.sealed === sealed) return
  const envelope = parseFileEnvelope(sealed)
  if (envelope.kind !== `sealed` || row?.sealEpoch == null || envelope.epoch > row.sealEpoch) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `The chat's key is at epoch ${row?.sealEpoch ?? 0}` })
  }
  const [file] = await tx
    .select({ id: attachments.id })
    .from(attachments)
    .where(and(eq(attachments.messageId, messageId), eq(attachments.sealed, true)))
    .limit(1)
  if (!file) throw new TRPCError({ code: `BAD_REQUEST`, message: `An encrypted answer with files names them in attachmentIds` })
}

/** #EXP-2324: a person's answer input's files (null = none). */
export function answerFiles(
  input: Pick<CardAnswerInput, `attachmentIds` | `annotations`>,
  session: Pick<Session, `teamId`>,
  userId: string
): AnswerFiles | null {
  const files = input.attachmentIds?.length ? { ids: input.attachmentIds, teamId: session.teamId, uploaderIds: [userId] } : null
  return withAnnotations(files, input.annotations)
}

/**
 * #FEED-344 (waiting-cards.json WITHDRAW): `exponential_show {withdraw}`:
 * the calling session closes ITS OWN still-waiting question/plan card,
 * stamped `withdrawnCard` with `answered_at` (the answer path's guard: the
 * first answer or dismiss wins) AND `consumed_at` (the agent withdrew it,
 * so no device delivers the dismissal back to it). Its mirrors close and
 * its pushes leave every phone (`closeAskMirrors`); Needs you drops it.
 */
export async function withdrawOwnCard(
  database: typeof db,
  args: { sessionId: string; messageId: string; reason?: string | null }
): Promise<{ messageId: string; withdrawn: true; txid: number }> {
  return database.transaction(async (tx) => {
    const [message] = await tx
      .select({ id: messages.id, card: messages.card, answeredAt: messages.answeredAt })
      .from(messages)
      .where(
        and(
          eq(messages.id, args.messageId),
          inSession(args.sessionId),
          eq(messages.authorSessionId, args.sessionId),
          sql`${messages.card}->>'kind' IN ('question', 'plan')`,
          // A tool-posted card only: an engine's relay ask (`questionId`)
          // must be declined by the device, so it never closes unheard.
          sql`${messages.card}->>'questionId' IS NULL`
        )
      )
      .limit(1)
      .for(`update`)
    if (!message?.card) {
      throw new TRPCError({ code: `NOT_FOUND`, message: `No question or plan card of yours has this messageId` })
    }
    if (message.answeredAt || cardState(message.card, null) !== `waiting`) {
      throw new TRPCError({ code: `CONFLICT`, message: `Already answered or dismissed` })
    }
    const card = message.card as MessageCard & { kind: string }
    if (args.reason?.trim() && typeof (card as { sealed?: unknown }).sealed === `string`) {
      throw new TRPCError({ code: `BAD_REQUEST`, message: `This card is end-to-end encrypted: withdraw it without a reason` })
    }
    const txid = await generateTxId(tx)
    const withdrawn = withdrawnCard(card, args.reason) as unknown as MessageCard
    const claimed = await stampAnsweredCardInTx(tx, message.id, args.sessionId, withdrawn, null)
    if (!claimed) throw new TRPCError({ code: `CONFLICT`, message: `Already answered or dismissed` })
    await tx.update(messages).set({ consumedAt: new Date() }).where(eq(messages.id, message.id))
    return { messageId: message.id, withdrawn: true as const, txid }
  })
}
