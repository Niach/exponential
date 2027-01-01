import { TRPCError } from "@trpc/server"
import { and, desc, eq, inArray, isNotNull, isNull, or } from "drizzle-orm"
import { attachments, messages } from "@/db/schema"
import { copyObject, deleteObject } from "@/lib/storage"
import {
  buildAttachmentStorageKey,
  buildAttachmentUrl,
  buildPendingSessionAttachmentStorageKey,
} from "@/lib/storage/issue-attachments"
import { assertWithinStorageLimit } from "@/lib/billing"
import { inSession, pendingInput } from "@/lib/sessions/messages"
import type { Db, Tx } from "@/lib/sessions/tx"

// #EXP-1682: FORWARDING a file a sender can already read (a person's pasted
// screenshot on the message an agent is answering) into another message or
// an issue comment, with no re-upload. The file gets a NEW row and its own
// blob (a server-side copy), so every reclaim path keeps keying on one row
// per object. Sealing (#EXP-1458) seals bodies and cards, never files: the
// bytes, filename and `messages.attachment_ids` of a sealed message are
// already in clear on the server, so a copy exposes nothing new; a sealed
// target body is never touched. #EXP-2969: a file the sender encrypted
// (`attachments.sealed`) is the exception: only the message it was sealed
// for can open it. A sender who can open it names its copy in a new
// envelope and picks the copy's id (`copySealedFiles`).

/** An encrypted file named where only a readable one can go. */
export const SEALED_FILE_REFUSAL = `This file is encrypted and can't be sent on this way. Update Exponential, or download the file and attach it again.`
export const SEALED_FILES_NOT_CLAIMABLE = `Attach the encrypted files you uploaded to this team for this message (each file once)`

/** A message's file the readers may see: same team, owned by a message
 *  (never an issue, draft or app record) that is shared or theirs. */
async function readableMessageFiles(
  tx: Pick<Db, `select`>,
  args: { ids: string[]; teamId: string; readerIds: string[] }
) {
  if (args.ids.length === 0) return []
  return tx
    .select({
      id: attachments.id,
      filename: attachments.filename,
      contentType: attachments.contentType,
      sizeBytes: attachments.sizeBytes,
      storageKey: attachments.storageKey,
      width: attachments.width,
      height: attachments.height,
      durationMs: attachments.durationMs,
      posterStorageKey: attachments.posterStorageKey,
      posterSizeBytes: attachments.posterSizeBytes,
      asFile: attachments.asFile,
      sealed: attachments.sealed,
    })
    .from(attachments)
    .innerJoin(messages, eq(messages.id, attachments.messageId))
    .where(
      and(
        inArray(attachments.id, args.ids),
        eq(attachments.teamId, args.teamId),
        isNull(attachments.issueId),
        isNull(attachments.draftId),
        isNull(attachments.appId),
        or(eq(messages.shared, true), inArray(messages.ownerId, args.readerIds))
      )
    )
}

export const SEALED_COPY_TAKEN = `The id of a copy is already in use: pick a new one`

/**
 * #EXP-2969: copies sealed files the readers may see onto `messageId`, each
 * under the id its sender picked. The row comes first: an id that is taken
 * fails before anything is stored, and the object's name is a new one, so
 * no other file's object is ever written over or cleaned up.
 */
export async function copySealedFiles(
  tx: Tx,
  args: { copies: readonly { from: string; to: string }[]; messageId: string; teamId: string; readerIds: string[] }
): Promise<void> {
  if (args.copies.length === 0) return
  if (new Set(args.copies.map((copy) => copy.to)).size !== args.copies.length) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: SEALED_COPY_TAKEN })
  }
  const rows = await readableMessageFiles(tx, { ...args, ids: [...new Set(args.copies.map((copy) => copy.from))] })
  const byId = new Map(rows.filter((row) => row.sealed).map((row) => [row.id, row]))
  const sources = args.copies.map((copy) => byId.get(copy.from))
  if (sources.some((row) => !row)) throw new TRPCError({ code: `BAD_REQUEST`, message: SEALED_FILES_NOT_CLAIMABLE })
  await assertWithinStorageLimit(args.teamId, sources.reduce((sum, row) => sum + row!.sizeBytes, 0))
  const values = args.copies.map((copy, i) => ({
    id: copy.to,
    teamId: args.teamId,
    uploaderId: args.readerIds[0]!,
    messageId: args.messageId,
    filename: sources[i]!.filename,
    contentType: sources[i]!.contentType,
    sizeBytes: sources[i]!.sizeBytes,
    storageKey: buildPendingSessionAttachmentStorageKey(args.teamId, crypto.randomUUID(), sources[i]!.filename),
    url: buildAttachmentUrl(copy.to),
    sealed: true,
  }))
  const inserted = await tx.insert(attachments).values(values).onConflictDoNothing().returning({ id: attachments.id })
  if (inserted.length !== values.length) throw new TRPCError({ code: `BAD_REQUEST`, message: SEALED_COPY_TAKEN })
  const copied: string[] = []
  try {
    for (const [i, { storageKey }] of values.entries()) {
      await copyObject(sources[i]!.storageKey, storageKey)
      copied.push(storageKey)
    }
  } catch (error) {
    await Promise.all(copied.map((key) => deleteObject(key).catch(() => {})))
    throw error
  }
}

export type ForwardOwner = { kind: `message`; messageId: string } | { kind: `issue`; issueId: string }

/**
 * Copies each readable message file in `ids` onto `owner` (uploaded by
 * `uploaderId`): `Map(source id → new id)`. Ids that are not readable
 * message files are simply absent (the caller's own rules judge them).
 * A blob copied before a later failure is deleted again.
 */
export async function forwardMessageFiles(
  tx: Tx,
  args: { ids: string[]; teamId: string; readerIds: string[]; uploaderId: string; owner: ForwardOwner }
): Promise<Map<string, string>> {
  const rows = await readableMessageFiles(tx, args)
  const forwarded = new Map<string, string>()
  if (rows.length === 0) return forwarded
  if (rows.some((row) => row.sealed)) throw new TRPCError({ code: `BAD_REQUEST`, message: SEALED_FILE_REFUSAL })
  const bytes = rows.reduce((sum, row) => sum + row.sizeBytes + (row.posterSizeBytes ?? 0), 0)
  await assertWithinStorageLimit(args.teamId, bytes)
  const copied: string[] = []
  try {
    for (const row of rows) {
      const id = crypto.randomUUID()
      const storageKey =
        args.owner.kind === `issue`
          ? buildAttachmentStorageKey(args.owner.issueId, id, row.filename)
          : buildPendingSessionAttachmentStorageKey(args.teamId, id, row.filename)
      await copyObject(row.storageKey, storageKey)
      copied.push(storageKey)
      let posterStorageKey: string | null = null
      if (row.posterStorageKey) {
        posterStorageKey = `${storageKey}.poster`
        await copyObject(row.posterStorageKey, posterStorageKey)
        copied.push(posterStorageKey)
      }
      await tx.insert(attachments).values({
        id,
        teamId: args.teamId,
        uploaderId: args.uploaderId,
        ...(args.owner.kind === `issue` ? { issueId: args.owner.issueId } : { messageId: args.owner.messageId }),
        filename: row.filename,
        contentType: row.contentType,
        sizeBytes: row.sizeBytes,
        storageKey,
        url: buildAttachmentUrl(id),
        width: row.width,
        height: row.height,
        durationMs: row.durationMs,
        posterStorageKey,
        posterSizeBytes: row.posterSizeBytes,
        asFile: row.asFile,
      })
      forwarded.set(row.id, id)
    }
  } catch (error) {
    await Promise.all(copied.map((key) => deleteObject(key).catch(() => {})))
    throw error
  }
  return forwarded
}

/** `forwardAttachments: true`: the files of the newest message delivered
 *  INTO `sessionId` (a person's, or another session's) that carries any:
 *  the message the session is answering. */
export async function answeredMessageFiles(tx: Pick<Db, `select`>, sessionId: string): Promise<string[]> {
  const [row] = await tx
    .select({ attachmentIds: messages.attachmentIds })
    .from(messages)
    .where(and(inSession(sessionId), pendingInput(), isNotNull(messages.attachmentIds)))
    .orderBy(desc(messages.createdAt))
    .limit(1)
  return row?.attachmentIds ?? []
}

/** A plaintext body naming a forwarded file by its SOURCE url names the
 *  copy instead (the viewers and the device resolve the copy). */
export function retargetBody(body: string, forwarded: Map<string, string>): string {
  let next = body
  for (const [from, to] of forwarded) next = next.split(buildAttachmentUrl(from)).join(buildAttachmentUrl(to))
  return next
}

/** Claims `ids` onto the message `messageId` (eager uploads of the sender,
 *  else readable message files FORWARDED under new ids), every id once or
 *  BAD_REQUEST. Returns the final ids in request order and the forwards.
 *  #EXP-2324: an answer's files go onto its CARD's message this way.
 *  `sealed` = the text or answer is an envelope with files: it takes
 *  encrypted files alone, every other one readable files alone. */
export async function claimFilesOnto(
  tx: Tx,
  args: { ids: string[]; messageId: string; teamId: string; uploaderIds: string[]; sealed: boolean }
): Promise<{ ids: string[]; forwarded: Map<string, string> }> {
  const requested = [...new Set(args.ids)]
  if (requested.length === 0) return { ids: [], forwarded: new Map() }
  const claimed = await tx
    .update(attachments)
    // A copy marked as sent sealed (replaced-uploads.ts) is used after all.
    .set({ messageId: args.messageId, replacedBy: null, replacedAt: null })
    .where(
      and(
        inArray(attachments.id, requested),
        eq(attachments.teamId, args.teamId),
        eq(attachments.sealed, args.sealed),
        isNull(attachments.removingAt),
        isNull(attachments.issueId),
        isNull(attachments.draftId),
        isNull(attachments.messageId),
        // VAPP-221: an app's record file is never a message's.
        isNull(attachments.appId),
        inArray(attachments.uploaderId, args.uploaderIds)
      )
    )
    .returning({ id: attachments.id })
  if (args.sealed) {
    if (claimed.length !== requested.length) throw new TRPCError({ code: `BAD_REQUEST`, message: SEALED_FILES_NOT_CLAIMABLE })
    return { ids: requested, forwarded: new Map() }
  }
  const claimedIds = new Set(claimed.map((row) => row.id))
  const forwarded = await forwardMessageFiles(tx, {
    ids: requested.filter((id) => !claimedIds.has(id)),
    teamId: args.teamId,
    readerIds: args.uploaderIds,
    uploaderId: args.uploaderIds[0]!,
    owner: { kind: `message`, messageId: args.messageId },
  })
  if (claimed.length + forwarded.size !== requested.length) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `Attach files you uploaded to this team, or files of messages you can read (each file once)`,
    })
  }
  return { ids: requested.map((id) => forwarded.get(id) ?? id), forwarded }
}
