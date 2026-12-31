// EXP-1291: orphan upload reclaim. Conversation files and Guide pictures are
// team-scoped `attachments` rows with no owner column set at upload (issue,
// draft and message all NULL): `sessions.send({attachmentIds})` claims a
// message's (`message_id`), and a Guide entry references a picture by id in
// its root's `sessions.guide`. An upload never sent, a revoked message's or
// a deleted agent's files (both hand them back owner-less first) and a
// picture whose session tree is gone are unreachable, yet their bytes count
// against the team's storage budget with no delete UI.
//
// This sweep deletes owner-less rows once they age past the grace window
// AND no `sessions.guide`, no `teams.icon_url` (#EXP-1645), no agent's
// `voice.clipId` (#EXP-1847) and no uploader's New composer draft
// (#EXP-2696, `composer_drafts.state->'attachmentIds'`: a kept draft keeps
// its files, however old) names them, then
// reclaims their blobs. Mirrors
// board-trash.ts: storage keys come from DELETE ... RETURNING in the
// deleting transaction (the atomic multi-instance claim), the S3 objects go
// after the commit (idempotent).

import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { deleteStorageObjectsViaBun } from "@/lib/storage/bun-s3-cleanup"
import { collectAttachmentStorageKeys } from "@/lib/storage/issue-attachments"
import { purgeSweptImagesInTx, SWEPT_IMAGE_RETENTION_MS } from "@/lib/swept-images"
import { removeReplacedUploads } from "@/lib/replaced-uploads"
import { reportSchedulerRun } from "@/lib/metrics/registry"

type Tx = Parameters<Parameters<(typeof db)[`transaction`]>[0]>[0]

// A week of grace: an upload the composer has not sent yet, or a picture a
// Guide is about to reference, is never reclaimed under its writer.
export const ORPHAN_SESSION_ATTACHMENT_RETENTION_MS = 7 * 24 * 60 * 60 * 1000

/** How long a deleted upload's id is remembered for its uploader. */
export const GONE_UPLOAD_MEMORY_MS = 90 * 24 * 60 * 60 * 1000

const INITIAL_DELAY_MS = 4 * 60 * 1000
const SWEEP_INTERVAL_MS = 30 * 60 * 1000

// Bounds one transaction (and one S3 fan-out); a backlog drains over passes.
const MAX_BATCH = 500

/** The pure reclaim-due rule: owner-less, unreferenced by any Guide, aged
 *  past the window. The sweep's SQL applies the same predicate. */
export function isOrphanSessionAttachmentPurgeDue(
  row: {
    issueId: string | null
    draftId: string | null
    messageId: string | null
    /** VAPP-221: an app's record file is the app-file sweep's. */
    appId?: string | null
    createdAt: Date
  },
  /** A Guide names it, or (#EXP-1645) a team's `icon_url` does, or
   *  (#EXP-2696) its uploader's New composer draft does. */
  referencedByGuide: boolean,
  now: Date = new Date()
): boolean {
  if (row.issueId || row.draftId || row.messageId || row.appId || referencedByGuide) return false
  return row.createdAt.getTime() + ORPHAN_SESSION_ATTACHMENT_RETENTION_MS <= now.getTime()
}

/** The server-side predicate over `attachments a`, shared by the select and
 *  the re-checking delete. The Guide probe is team-scoped (an attachment
 *  and the Guide naming it share the team). */
function orphanCondition(cutoff: Date) {
  return sql`a.issue_id IS NULL AND a.draft_id IS NULL AND a.message_id IS NULL
    AND a.app_id IS NULL AND a.removing_at IS NULL
    AND a.created_at <= ${cutoff}
    AND NOT EXISTS (
      SELECT 1 FROM teams t
      WHERE t.id = a.team_id AND t.icon_url = '/api/attachments/' || a.id::text
    )
    AND NOT EXISTS (
      SELECT 1 FROM agents ag
      WHERE ag.team_id = a.team_id AND ag.voice->>'clipId' = a.id::text
    )
    AND NOT EXISTS (
      SELECT 1 FROM sessions s
      WHERE s.team_id = a.team_id
        AND s.guide IS NOT NULL
        AND s.guide @> jsonb_build_array(jsonb_build_object('attachmentId', a.id::text))
    )
    AND NOT EXISTS (
      SELECT 1 FROM composer_drafts d
      WHERE d.user_id = a.uploader_id
        AND d.state IS NOT NULL
        AND d.state->'attachmentIds' @> jsonb_build_array(a.id::text)
    )`
}

export async function reclaimOrphanSessionAttachmentsInTx(
  tx: Tx,
  cutoff: Date
): Promise<{ storageKeys: string[] }> {
  const deleted = await tx.execute(sql`
    WITH deleted AS (
      DELETE FROM attachments
      WHERE id IN (
        SELECT a.id FROM attachments a WHERE ${orphanCondition(cutoff)} LIMIT ${MAX_BATCH}
      )
        -- Again on the row itself: one sent while this waited for it stays.
        AND issue_id IS NULL AND draft_id IS NULL AND message_id IS NULL AND app_id IS NULL AND removing_at IS NULL
      RETURNING id, uploader_id, storage_key, poster_storage_key
    ),
    -- Whose it was: a composer still open sends without it (lib/sessions/gone-files.ts).
    remembered AS (
      INSERT INTO gone_uploads (attachment_id, uploader_id)
      SELECT id, uploader_id FROM deleted WHERE uploader_id IS NOT NULL
      ON CONFLICT DO NOTHING
    )
    SELECT storage_key, poster_storage_key FROM deleted
  `)
  const rows = (deleted.rows as Array<{ storage_key: string; poster_storage_key: string | null }>).map(
    (row) => ({ storageKey: row.storage_key, posterStorageKey: row.poster_storage_key })
  )
  return { storageKeys: collectAttachmentStorageKeys(rows) }
}

/** After this the id is unknown again, to its uploader too. */
export async function forgetGoneUploadsInTx(tx: Tx, cutoff: Date): Promise<void> {
  await tx.execute(sql`DELETE FROM gone_uploads WHERE gone_at <= ${cutoff}`)
}

/** VAPP-221 (eApps R7, lib/apps/app-files.ts): the app-file reclaim
 *  candidates' SQL: app rows past `cutoff` that no record of their app
 *  (live or trashed) references. One regex pass over the records of the
 *  apps with candidates (never one scan per candidate). */
function unreferencedAppFilesSql(cutoff: Date, limit: number) {
  return sql`
    WITH candidates AS (
      SELECT a.id, a.app_id FROM attachments a
      WHERE a.app_id IS NOT NULL AND a.issue_id IS NULL AND a.draft_id IS NULL AND a.message_id IS NULL
        AND a.created_at <= ${cutoff}
    ),
    referenced AS (
      SELECT DISTINCT r.app_id, (m[1])::uuid AS id
      FROM app_records r,
        LATERAL regexp_matches(r.data::text, '/api/attachments/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})', 'g') AS m
      WHERE r.app_id IN (SELECT DISTINCT app_id FROM candidates)
    )
    SELECT c.id FROM candidates c
    LEFT JOIN referenced x ON x.app_id = c.app_id AND x.id = c.id
    WHERE x.id IS NULL
    LIMIT ${limit}`
}

/** VAPP-221 (eApps R7): an app's record files no record of the app
 *  references any more (a trashed record still does until the trash purge
 *  drops it), aged past the same grace window. */
export async function reclaimUnreferencedAppFilesInTx(
  tx: Tx,
  cutoff: Date
): Promise<{ storageKeys: string[] }> {
  const deleted = await tx.execute(sql`
    DELETE FROM attachments
    WHERE id IN (${unreferencedAppFilesSql(cutoff, MAX_BATCH)})
      AND app_id IS NOT NULL AND issue_id IS NULL AND draft_id IS NULL AND message_id IS NULL
    RETURNING storage_key, poster_storage_key
  `)
  const rows = (deleted.rows as Array<{ storage_key: string; poster_storage_key: string | null }>).map(
    (row) => ({ storageKey: row.storage_key, posterStorageKey: row.poster_storage_key })
  )
  return { storageKeys: collectAttachmentStorageKeys(rows) }
}

// NEW-43: the handoff-blob half of this sweep (EXP-1252/EXP-1349) went with
// `sessions.handoff` (NEW-1 dropped the column, no handoff package exists any
// more); only the orphan-attachment reclaim runs.

export async function runSessionAttachmentSweep(
  now: Date = new Date()
): Promise<{ attachmentsDeleted: number; objectsDeleted: number }> {
  const cutoff = new Date(now.getTime() - ORPHAN_SESSION_ATTACHMENT_RETENTION_MS)
  await removeReplacedUploads(now).catch((error: unknown) => console.error(`[replaced-uploads] pass failed:`, error))
  const { storageKeys } = await db.transaction(async (tx) => {
    const orphans = await reclaimOrphanSessionAttachmentsInTx(tx, cutoff)
    const appFiles = await reclaimUnreferencedAppFilesInTx(tx, cutoff)
    await forgetGoneUploadsInTx(tx, new Date(now.getTime() - GONE_UPLOAD_MEMORY_MS))
    return { storageKeys: [...orphans.storageKeys, ...appFiles.storageKeys] }
  })
  storageKeys.push(
    ...(await db.transaction((tx) =>
      purgeSweptImagesInTx(tx, new Date(now.getTime() - SWEPT_IMAGE_RETENTION_MS))
    )).storageKeys
  )
  if (storageKeys.length === 0) return { attachmentsDeleted: 0, objectsDeleted: 0 }
  // Best-effort, per-key error-swallowed (bun-s3-cleanup.ts: this module
  // must not reach aws-sdk).
  await deleteStorageObjectsViaBun(storageKeys)
  return { attachmentsDeleted: storageKeys.length, objectsDeleted: storageKeys.length }
}

let started = false
let running = false

async function sweep(): Promise<void> {
  if (running) return
  running = true
  const startMs = performance.now()
  try {
    const result = await runSessionAttachmentSweep()
    reportSchedulerRun(`session-attachment-sweep`, {
      ok: true,
      durationMs: performance.now() - startMs,
      detail: `${result.attachmentsDeleted} deleted, ${result.objectsDeleted} objects deleted`,
    })
    if (result.attachmentsDeleted > 0) {
      console.log(
        `[session-attachment-sweep] deleted ${result.attachmentsDeleted} orphan upload(s)`
      )
    }
  } catch (err) {
    reportSchedulerRun(`session-attachment-sweep`, {
      ok: false,
      durationMs: performance.now() - startMs,
      error: String(err),
    })
    console.error(`[session-attachment-sweep] sweep failed:`, err)
  } finally {
    running = false
  }
}

/** Start the in-process reclaim scheduler — once at boot (server-bun.ts). */
export function startSessionAttachmentSweepScheduler(): void {
  if (started) return
  started = true
  setTimeout(() => {
    void sweep()
  }, INITIAL_DELAY_MS)
  setInterval(() => {
    void sweep()
  }, SWEEP_INTERVAL_MS)
}
