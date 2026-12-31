// #FEED-425: who reads a LOOSE file (`attachments` row with no issue, draft,
// message or app) over MCP. Nothing deletes one when its session ends (the
// orphan sweep takes it after a week), so an id a child reports stays good.
import { and, eq, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { attachments, sessions } from "@/db/schema"
import { spaceOf } from "@/lib/spaces/context"
import { isTeamFullyGranted, type McpAccess } from "../scope"

/**
 * The loose file, if the caller may read it, else null (the tool's plain
 * "Attachment not found": no existence oracle). Readable by its uploader,
 * and by a session of the tree it was uploaded from: a child hosted on a
 * teammate's machine uploads with that machine's account, so its parent is
 * not the uploader. `caller` = the verified calling session. The connection's
 * grant must cover the file's whole team, as it must to upload one.
 */
export async function loadLooseAttachment(input: {
  id: string
  userId: string
  access: McpAccess
  caller: () => Promise<{ rootId: string } | null>
}) {
  const [row] = await db
    .select({
      teamId: attachments.teamId,
      storageKey: attachments.storageKey,
      contentType: attachments.contentType,
      filename: attachments.filename,
      sizeBytes: attachments.sizeBytes,
      durationMs: attachments.durationMs,
      uploaderId: attachments.uploaderId,
      sealed: attachments.sealed,
      rootId: sessions.rootId,
    })
    .from(attachments)
    .leftJoin(sessions, eq(sessions.id, attachments.sessionId))
    .where(
      and(
        eq(attachments.id, input.id),
        isNull(attachments.issueId),
        isNull(attachments.draftId),
        isNull(attachments.messageId),
        isNull(attachments.appId),
        isNull(attachments.removingAt)
      )
    )
    .limit(1)
  if (!row || !isTeamFullyGranted(input.access, row.teamId)) return null
  const { uploaderId, rootId, ...file } = row
  if (uploaderId === input.userId) return file
  // #EXP-2161: through a member space, the member's own uploads only
  // (`attachmentInSpace`).
  if (!rootId || spaceOf(input.userId)) return null
  return (await input.caller())?.rootId === rootId ? file : null
}
