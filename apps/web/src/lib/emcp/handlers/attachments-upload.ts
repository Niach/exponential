// EXP-929: the SIGNED half of `exponential_attachments_upload` (contract:
// EXP-988). The inline base64 path stays in the registry unchanged.
//
// Two calls, one tool (no new tool, the context budget):
//
//  1. `mintSignedAttachmentUpload` — the call WITHOUT `dataBase64`. The
//     registry has resolved the issue and checked grant + membership; this
//     function pre-allocates the attachment id and returns a signed upload
//     URL, its expiry and a ready curl line: the shape of
//     `exponential_show`'s picture uploads, so an agent that knows one knows
//     both. The bytes never cross MCP. Nothing is written here: the row is
//     inserted by `/api/attachment-uploads/$token` when the PUT lands, with
//     the real size and the inline path's probes, so an abandoned mint leaves
//     no 0-byte phantom in the issue's Files list (the token simply expires).
//  2. `finalizeSignedAttachmentUpload` — a second call with `attachmentId`
//     ALONE. It checks the row is the caller's, reruns the mint's access
//     checks on the row's issue (`assertAttachmentUploadAccess`), runs
//     `finalizeAttachmentUpload`
//     (lib/attachments/finalize.ts, owner EXP-955: HEADs the stored object and
//     confirms size/type on the row, idempotent) and returns the finished
//     attachment (id + the markdown the inline path would have returned).
//     `exponential_comments_create` keeps taking `attachmentIds`, so a
//     finalized signed upload covers the comment case with no new parameter
//     there; a `commentId` at mint time attaches straight to an existing
//     comment of the caller's instead.
import { and, eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { attachments, comments, type Attachment } from "@/db/schema"
import { finalizeAttachmentUpload } from "@/lib/attachments/finalize"
import { assertTeamMember, getIssueTeamContext } from "@/lib/team-membership"
import {
  assertBoardGranted,
  assertTeamFullyGranted,
  type McpAccess,
} from "@/lib/emcp/scope"
import { mintAttachmentUploadToken } from "@/lib/storage/attachment-upload-token"
import {
  isAcceptedImageContentType,
  isInlineMediaContentType,
} from "@/lib/storage/issue-attachments"

export interface SignedAttachmentUploadInput {
  /** The resolved issue UUID; absent (with boardId) = a LOOSE upload in
   *  `teamId` that `sessions_send({attachmentIds})` claims (EXP-1516). */
  issueId?: string
  teamId: string
  boardId?: string
  /** #FEED-425: a loose upload's session (verified as the caller's). */
  sessionId?: string
  userId: string
  filename: string
  contentType: string
  commentId?: string
  /** The public origin the upload URL is built on (`appBaseUrl()` behind a
   * TLS-terminating proxy, else the request origin — same rule as
   * `exponential_attachments_get`'s downloadUrl). */
  origin: string
}

/** The same {uploadUrl, curl} grant `exponential_show`'s picture uploads return. */
export interface SignedAttachmentUploadResult {
  attachmentId: string
  uploadUrl: string
  /** ISO timestamp. */
  expiresAt: string
  curl: string
}

export interface FinalizedAttachmentResult {
  id: string
  url: string
  filename: string
  contentType: string
  sizeBytes: number
  /** Images embed as `![]()`, inline media as a plain link; other files have
   * no markdown (they live in the issue's Files list). */
  markdown?: string
  width: number | null
  height: number | null
  durationMs: number | null
}

/**
 * The access gate of BOTH calls, on a resolved issue UUID: the issue resolves
 * (a trashed/archived board 404s), the connection's OAuth grant covers its
 * board, and the caller is a member of its team. The mint runs it before
 * signing; the finalize reruns it on the row's issue, so a token confined to
 * another board, or a user who has since left the team, cannot finalize.
 */
export async function assertAttachmentUploadAccess(input: {
  issueId: string
  userId: string
  access: McpAccess
}) {
  const issueCtx = await getIssueTeamContext(input.issueId)
  assertBoardGranted(input.access, issueCtx.boardId, issueCtx.teamId)
  await assertTeamMember(input.userId, issueCtx.teamId)
  return issueCtx
}

/**
 * EXP-1516: the gate of a LOOSE upload (no issue): the grant covers the team
 * as a whole (a write outside any board) and the caller is a member. The
 * same rule `sessions_send` applies to a confined grant.
 */
export async function assertLooseAttachmentUploadAccess(input: {
  teamId: string
  userId: string
  access: McpAccess
}) {
  assertTeamFullyGranted(input.access, input.teamId)
  await assertTeamMember(input.userId, input.teamId)
}

/**
 * FEED-355: the inline path's `dataBase64` as bytes, REFUSED unless it is
 * standard base64 (whitespace and line breaks ignored; `=` padding only at
 * the end, a padded string a multiple of 4 long; unpadded only where the
 * length leaves no doubt). `Buffer.from(_, "base64")` skips any character it
 * does not know, so a payload with a note spliced into it (`… [248 bytes
 * omitted] …`) used to store a silently corrupted file.
 */
export function decodeUploadBase64(dataBase64: string): Uint8Array {
  const data = dataBase64.replace(/\s+/g, ``)
  const bad = data.search(/[^A-Za-z0-9+/=]/)
  if (bad !== -1) {
    throw new Error(
      `dataBase64 is not valid base64: character ${JSON.stringify(data[bad])} at offset ${bad} (only A-Z, a-z, 0-9, +, / and = padding). Nothing was stored; send the file's exact base64.`
    )
  }
  const padded = data.indexOf(`=`)
  if (
    (padded !== -1 && !/^={1,2}$/.test(data.slice(padded))) ||
    (padded !== -1 && data.length % 4 !== 0) ||
    data.length % 4 === 1
  ) {
    throw new Error(
      `dataBase64 is not valid base64: bad padding or length (${data.length} characters). Nothing was stored; send the file's exact base64.`
    )
  }
  return new Uint8Array(Buffer.from(data, `base64`))
}

/** POSIX single-quoting: safe for any filename `sanitizeUploadFilename` lets
 *  through (Unicode, spaces, quotes, `$`). */
function shellQuote(value: string) {
  return `'${value.replace(/'/g, `'\\''`)}'`
}

export async function mintSignedAttachmentUpload(
  input: SignedAttachmentUploadInput
): Promise<SignedAttachmentUploadResult> {
  if (input.commentId !== undefined) {
    if (input.issueId === undefined) {
      throw new Error(`commentId needs issueId: a loose upload is not on an issue.`)
    }
    // The same gate `comments.create({ attachmentIds })` applies when linking
    // after the fact: the comment is on this issue and the caller wrote it.
    const [comment] = await db
      .select({ issueId: comments.issueId, authorId: comments.authorId })
      .from(comments)
      .where(eq(comments.id, input.commentId))
      .limit(1)
    if (!comment || comment.issueId !== input.issueId) {
      throw new Error(`commentId must name a comment on this issue.`)
    }
    if (comment.authorId !== input.userId) {
      throw new Error(
        `Only the comment's author can attach files to it; leave commentId off and pass the finalized attachmentId to exponential_comments_create instead.`
      )
    }
  }

  const attachmentId = crypto.randomUUID()
  const { token, expiresAt } = mintAttachmentUploadToken({
    attachmentId,
    issueId: input.issueId,
    boardId: input.boardId,
    teamId: input.teamId,
    userId: input.userId,
    filename: input.filename,
    contentType: input.contentType,
    commentId: input.commentId,
    sessionId: input.sessionId,
  })
  const uploadUrl = `${input.origin}/api/attachment-uploads/${token}`
  return {
    attachmentId,
    uploadUrl,
    expiresAt: expiresAt.toISOString(),
    // `-T` PUTs the file as the raw body with its Content-Length; the route
    // takes the type from the token, so no header is needed. `--retry`
    // (FEED-75) re-sends on a 503 the store's throttling leaves behind,
    // honouring its Retry-After; nothing lands server-side before success.
    curl: `curl -sS --retry 4 -T ${shellQuote(input.filename)} "${uploadUrl}"`,
  }
}

export function finalizedAttachmentResult(
  row: Pick<
    Attachment,
    | `id`
    | `url`
    | `filename`
    | `contentType`
    | `sizeBytes`
    | `width`
    | `height`
    | `durationMs`
  >
): FinalizedAttachmentResult {
  const isImage = isAcceptedImageContentType(row.contentType)
  const isMedia = isInlineMediaContentType(row.contentType)
  return {
    id: row.id,
    url: row.url,
    filename: row.filename,
    contentType: row.contentType,
    sizeBytes: row.sizeBytes,
    // Images embed as `![]()`; video/audio (EXP-824) as a plain link on its
    // own paragraph. Other files are NOT markdown-embeddable — they live in
    // the issue's Files list.
    ...(isImage
      ? { markdown: `![${row.filename}](${row.url})` }
      : isMedia
        ? { markdown: `[${row.filename}](${row.url})` }
        : {}),
    width: row.width,
    height: row.height,
    durationMs: row.durationMs,
  }
}

export async function finalizeSignedAttachmentUpload(input: {
  attachmentId: string
  userId: string
  access: McpAccess
}): Promise<FinalizedAttachmentResult> {
  const [row] = await db
    .select({
      id: attachments.id,
      uploaderId: attachments.uploaderId,
      issueId: attachments.issueId,
      draftId: attachments.draftId,
      teamId: attachments.teamId,
    })
    .from(attachments)
    // An encrypted file came through its own upload, checked and complete.
    .where(and(eq(attachments.id, input.attachmentId), eq(attachments.sealed, false)))
    .limit(1)
  if (!row) {
    throw new Error(
      `No upload has landed for this attachmentId yet. Run the curl line from the first call (the link is good for 10 minutes), then finalize.`
    )
  }
  // Only the uploader finalizes: the row is what the caller's own signed URL
  // wrote, and finalizing is a write (size/type re-confirmed on the row).
  if (row.uploaderId !== input.userId) {
    throw new Error(`This attachment was not uploaded by you.`)
  }
  // A signed upload is on an issue or LOOSE (EXP-1516, no issue and no
  // draft); a draft attachment is not this tool's to finalize.
  if (row.issueId) {
    await assertAttachmentUploadAccess({
      issueId: row.issueId,
      userId: input.userId,
      access: input.access,
    })
  } else if (row.draftId) {
    throw new Error(`This attachment is not on an issue.`)
  } else {
    await assertLooseAttachmentUploadAccess({
      teamId: row.teamId,
      userId: input.userId,
      access: input.access,
    })
  }
  const finalized = await finalizeAttachmentUpload(input.attachmentId)
  return finalizedAttachmentResult(finalized)
}
