// #EXP-2969: the New composer keeps its files readable until Send, when the
// device uploads each one again, sealed, and sends that. It says so with the
// message (`sessions.send {sealedFrom}`); no other write sets the mark, so
// without it this removes nothing.
//
// A readable copy goes a day later, and only while the sealed file is on a
// message and nothing uses the copy. Three steps, each safe to repeat:
//   1. the sealed file's object is in the storage, at its full length;
//   2. ONE statement checks everything again, marks the row and writes the
//      note a composer still open words "no longer available" from
//      (gone-files.ts). From here no message, card or issue can take it;
//   3. the storage deletes the object and confirms it; only then the row goes.
//
// Bun's S3 client, not @/lib/storage: the server entry reaches this module
// (bun-s3-cleanup.ts).

import { and, eq, isNotNull, isNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { attachments } from "@/db/schema"
import { bunAttachmentObjectProbe } from "@/lib/storage/bun-s3-cleanup"
import { collectAttachmentStorageKeys } from "@/lib/storage/issue-attachments"
import type { Tx } from "@/lib/sessions/tx"

export const REPLACED_UPLOAD_GRACE_MS = 24 * 60 * 60 * 1000

// Bounds one pass; a backlog drains over passes. Taken at random, so rows
// that keep failing never hold up the others.
const MAX_BATCH = 100

export interface StoredObjects {
  head(key: string): Promise<{ sizeBytes: number } | null>
  remove(key: string): Promise<void>
}

/** The sender's own unsent readable uploads, now sent sealed as `by`. A file
 *  that is gone, used elsewhere or not theirs is left alone, silently: the
 *  message goes out all the same. */
export async function noteReplacedUploads(
  tx: Tx,
  args: { files: readonly { id: string; by: string }[]; teamId: string; uploaderId: string }
): Promise<void> {
  for (const { id, by } of args.files) {
    await tx
      .update(attachments)
      .set({ replacedBy: by, replacedAt: sql`now()` })
      .where(
        and(
          eq(attachments.id, id),
          eq(attachments.teamId, args.teamId),
          eq(attachments.uploaderId, args.uploaderId),
          eq(attachments.sealed, false),
          isNull(attachments.issueId),
          isNull(attachments.draftId),
          isNull(attachments.messageId),
          isNull(attachments.commentId),
          isNull(attachments.appId),
          isNull(attachments.sessionId),
          isNull(attachments.removingAt)
        )
      )
  }
}

/** Everything that must hold of a readable copy `a`, sent as `s`. */
const removable = (cutoff: Date) => sql`
  a.replaced_at <= ${cutoff} AND a.removing_at IS NULL AND NOT a.sealed
  AND a.issue_id IS NULL AND a.draft_id IS NULL AND a.message_id IS NULL
  AND a.comment_id IS NULL AND a.app_id IS NULL AND a.session_id IS NULL
  AND s.id = a.replaced_by AND s.sealed AND s.message_id IS NOT NULL
  AND NOT EXISTS (
    SELECT 1 FROM composer_drafts d
    WHERE d.user_id = a.uploader_id AND (strpos(d.state::text, a.id::text) > 0 OR strpos(d.text, a.id::text) > 0)
  )
  AND NOT EXISTS (SELECT 1 FROM teams t WHERE t.id = a.team_id AND t.icon_url = '/api/attachments/' || a.id::text)
  AND NOT EXISTS (SELECT 1 FROM agents ag WHERE ag.team_id = a.team_id AND ag.voice->>'clipId' = a.id::text)
  AND NOT EXISTS (
    SELECT 1 FROM sessions g
    WHERE g.team_id = a.team_id AND g.guide IS NOT NULL
      AND g.guide @> jsonb_build_array(jsonb_build_object('attachmentId', a.id::text))
  )`

/** Returns how many copies are gone, rows and objects. */
export async function removeReplacedUploads(
  now: Date = new Date(),
  objects: StoredObjects | null = bunAttachmentObjectProbe()
): Promise<number> {
  if (!objects) return 0
  const cutoff = new Date(now.getTime() - REPLACED_UPLOAD_GRACE_MS)
  const due = await db.execute(sql`
    SELECT a.id, s.storage_key, s.size_bytes FROM attachments a, attachments s
    WHERE ${removable(cutoff)} ORDER BY random() LIMIT ${MAX_BATCH}
  `)
  const stored: string[] = []
  for (const row of due.rows as Array<{ id: string; storage_key: string; size_bytes: string | number }>) {
    try {
      if ((await objects.head(row.storage_key))?.sizeBytes === Number(row.size_bytes)) stored.push(row.id)
      else console.error(`[replaced-uploads] kept ${row.id}: its sealed file is not in the storage`)
    } catch (error) {
      console.error(`[replaced-uploads] kept ${row.id}: the storage did not answer`, error)
    }
  }
  if (stored.length > 0) {
    await db.execute(sql`
      WITH removing AS (
        UPDATE attachments a SET removing_at = now() FROM attachments s
        WHERE a.id IN (${sql.join(stored.map((id) => sql`${id}::uuid`), sql`, `)}) AND ${removable(cutoff)}
        RETURNING a.id, a.uploader_id
      )
      INSERT INTO gone_uploads (attachment_id, uploader_id)
      SELECT id, uploader_id FROM removing WHERE uploader_id IS NOT NULL
      ON CONFLICT DO NOTHING
    `)
  }
  // Those just marked, and any an earlier pass could not finish.
  const removing = await db
    .select({ id: attachments.id, storageKey: attachments.storageKey, posterStorageKey: attachments.posterStorageKey })
    .from(attachments)
    .where(isNotNull(attachments.removingAt))
    .orderBy(sql`random()`)
    .limit(MAX_BATCH)
  let removed = 0
  for (const row of removing) {
    try {
      for (const key of collectAttachmentStorageKeys([row])) {
        await objects.remove(key)
        if (await objects.head(key)) throw new Error(`the object is still there`)
      }
      await db.delete(attachments).where(and(eq(attachments.id, row.id), isNotNull(attachments.removingAt)))
      removed++
    } catch (error) {
      console.error(`[replaced-uploads] ${row.id} is not removed yet`, error)
    }
  }
  return removed
}
