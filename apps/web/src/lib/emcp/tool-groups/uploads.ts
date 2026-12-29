// #EXP-2407: Attachment upload/delete and the vendor bug report. Moved
// verbatim out of tools.ts's registerExponentialTools, which composes the
// groups in registration order.
import { z } from "zod"
import { db } from "@/db/connection"
import { attachments } from "@/db/schema"
import { getAttachmentTeamContext, getIssueTeamContext, getUserTeamIds } from "@/lib/team-membership"
import { resolveIssueReference } from "@/lib/issue-resolver"
import { similarOpenIssues } from "@/lib/issue-embeddings/duplicates"
import { duplicateCommentBody, duplicateRefusal, duplicateVerdict } from "@exp/emcp/duplicates"
import { deleteObject, uploadObject } from "@/lib/storage"
import { buildAttachmentStorageKey, buildAttachmentUrl, canonicalizeContentType, getMaxUploadBytesForContentType, isAcceptedImageContentType, isInlineMediaContentType, maxFileUploadBytes, maxImageUploadBytes, sanitizeUploadFilename } from "@/lib/storage/issue-attachments"
import { getImageDimensions } from "@/lib/storage/image-dimensions"
import { getVideoMetadata, isProbeableVideoContentType } from "@/lib/storage/video-metadata"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { assertWithinStorageLimit } from "@/lib/billing"
import { buildRuntimeConfig } from "@/lib/runtime-config"
import { agentBugReportBoard, createAgentBugReport } from "@/lib/widget/agent-report"
import { err, ok } from "../helpers"
import { assertAttachmentUploadAccess, assertLooseAttachmentUploadAccess, decodeUploadBase64, finalizeSignedAttachmentUpload, mintSignedAttachmentUpload } from "../handlers/attachments-upload"
import { prepareSessionImageBytes, rollbackSessionImage, sessionAttachmentValues } from "@/lib/storage/session-attachment-upload"
import { assertBoardGranted, isTeamFullyGranted } from "../scope"
import { agentBugReportLimiter, caller, resolveIssueId, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerUploadTools(scope: ToolScope) {
  const { server, user, request, access, loadCallerSession } = scope

  // -----------------------------------------------------------------------
  // Attachments upload (base64 payload → S3 → attachments row)
  // -----------------------------------------------------------------------
  // EXP-988/EXP-929: three shapes of ONE tool. `dataBase64` present = the
  // inline path below (unchanged). Absent = a SIGNED upload: the call returns
  // an upload URL + curl line (the guide_write shape) and a later call
  // with `attachmentId` alone finalizes the row. The signed halves live in
  // handlers/attachments-upload.ts; the access checks stay here.
  //
  // EXP-1516: no issueId = a LOOSE upload (issue, draft, message and board
  // NULL), the composer's paste path (lib/storage/
  // session-attachment-upload.ts), so `sessions_send({attachmentIds})` can
  // claim it. Its team is never a parameter: the caller's session's team
  // (X-Exp-Session-Id; an agent's clamped access covers only that one), else
  // the ONE team this connection may write to, else a clear error.
  // #FEED-425: the session goes on the row, so its whole tree may read it.
  async function resolveLooseUploadTarget(): Promise<{ teamId: string; sessionId?: string }> {
    const own = await loadCallerSession()
    if (own) return { teamId: own.teamId, sessionId: own.id }
    const teamIds = (await getUserTeamIds(user.id)).filter((id) =>
      isTeamFullyGranted(access, id)
    )
    if (teamIds.length === 1) return { teamId: teamIds[0]! }
    throw new Error(
      teamIds.length === 0
        ? `No team to upload into: pass issueId.`
        : `Without issueId the file lands in your session's team, and this connection has no session but ${teamIds.length} teams: pass issueId, or upload from a session.`
    )
  }

  server.registerTool(
    `exponential_attachments_upload`,
    {
      description: `Upload a file to an issue (issueId: UUID or identifier), or without issueId a loose file in your session's team for sessions_send attachmentIds. With dataBase64: uploads the bytes now (base64 inflates ~33%). Without it: returns attachmentId, a 10-minute signed uploadUrl and a ready curl line for filename/contentType (+ optional commentId); then call again with attachmentId alone to finalize. Images (png/jpeg/webp/gif/avif, 10 MB) and video/audio (50 MB) return "markdown" to embed; other types (50 MB) land in Files, no markdown, never embed. Storage limits apply.`,
      inputSchema: strictInput({
        issueId: z.string().min(1).optional(),
        filename: z.string().min(1).max(255).optional(),
        contentType: z.string().min(1).max(255).optional(),
        dataBase64: z.string().min(1).optional(),
        alt: z.string().max(500).optional(),
        // EXP-929: the signed path's two extra keys.
        commentId: uuidString.optional(),
        attachmentId: uuidString.optional(),
      }),
    },
    async ({
      issueId: issueIdInput,
      filename: filenameInput,
      contentType: contentTypeInput,
      dataBase64,
      alt,
      commentId,
      // Renamed: the inline path below mints its own `attachmentId`.
      attachmentId: finalizeId,
    }) => {
      try {
        // The finalize call: attachmentId ALONE.
        if (finalizeId !== undefined) {
          if (
            issueIdInput !== undefined ||
            filenameInput !== undefined ||
            contentTypeInput !== undefined ||
            dataBase64 !== undefined ||
            commentId !== undefined
          ) {
            throw new Error(
              `Pass attachmentId alone to finalize a signed upload; the other fields belong to the first call.`
            )
          }
          return ok(
            await finalizeSignedAttachmentUpload({
              attachmentId: finalizeId,
              userId: user.id,
              access,
            })
          )
        }
        if (filenameInput === undefined || contentTypeInput === undefined) {
          throw new Error(
            `filename and contentType are required (with dataBase64 to upload now, without it to get a signed upload URL).`
          )
        }
        // Canonicalized (lowercase essence) so the exact-match inline-image
        // classification behaves identically for every stored row.
        const contentType = canonicalizeContentType(contentTypeInput)
        const isImage = isAcceptedImageContentType(contentType)
        // The zod schema only checks length — strip control chars (CRLF would
        // otherwise poison the read path's Content-Disposition header).
        const filename = sanitizeUploadFilename(
          filenameInput,
          isImage ? `image` : `file`
        )
        if (issueIdInput === undefined) {
          if (commentId !== undefined) {
            throw new Error(
              `commentId needs issueId: a loose upload is not on an issue.`
            )
          }
          const { teamId, sessionId } = await resolveLooseUploadTarget()
          await assertLooseAttachmentUploadAccess({
            teamId,
            userId: user.id,
            access,
          })
          if (dataBase64 === undefined) {
            return ok(
              await mintSignedAttachmentUpload({
                teamId,
                sessionId,
                userId: user.id,
                filename,
                contentType,
                origin: process.env.BETTER_AUTH_URL
                  ? appBaseUrl()
                  : new URL(request.url).origin,
              })
            )
          }
          const looseBody = decodeUploadBase64(dataBase64)
          if (looseBody.byteLength === 0) {
            throw new Error(`Decoded file is empty. Check the base64 payload.`)
          }
          // The paste path's own half: limits, storage budget, key scheme,
          // pixel probe, upload; then its owner-less row.
          const prepared = await prepareSessionImageBytes(
            { filename, contentType, body: looseBody },
            { teamId }
          )
          try {
            await db
              .insert(attachments)
              .values({ ...sessionAttachmentValues(prepared, { teamId }, user.id), sessionId })
          } catch (error) {
            await rollbackSessionImage(prepared.storageKey)
            throw error
          }
          return ok({
            id: prepared.attachmentId,
            url: prepared.url,
            ...(isImage
              ? { markdown: `![${alt ?? ``}](${prepared.url})` }
              : isInlineMediaContentType(contentType)
                ? { markdown: `[${filename}](${prepared.url})` }
                : {}),
            filename: prepared.filename,
            contentType: prepared.contentType,
            sizeBytes: prepared.sizeBytes,
            width: prepared.width,
            height: prepared.height,
            durationMs: null,
          })
        }
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        const issueCtx = await assertAttachmentUploadAccess({
          issueId,
          userId: user.id,
          access,
        })

        // The signed path: no bytes in context, an upload URL instead.
        if (dataBase64 === undefined) {
          const origin = process.env.BETTER_AUTH_URL
            ? appBaseUrl()
            : new URL(request.url).origin
          return ok(
            await mintSignedAttachmentUpload({
              issueId,
              teamId: issueCtx.teamId,
              boardId: issueCtx.boardId,
              userId: user.id,
              filename,
              contentType,
              commentId,
              origin,
            })
          )
        }
        if (commentId !== undefined) {
          throw new Error(
            `commentId is for the signed upload; attach an inline upload to a comment through exponential_comments_create's attachmentIds.`
          )
        }

        const body = decodeUploadBase64(dataBase64)
        if (body.byteLength === 0) {
          throw new Error(`Decoded file is empty. Check the base64 payload.`)
        }
        if (body.byteLength > getMaxUploadBytesForContentType(contentType)) {
          throw new Error(
            isImage
              ? `Images must be ${maxImageUploadBytes / (1024 * 1024)} MB or smaller.`
              : `Files must be ${maxFileUploadBytes / (1024 * 1024)} MB or smaller.`
          )
        }

        await assertWithinStorageLimit(issueCtx.teamId, body.byteLength)

        const attachmentId = crypto.randomUUID()
        const storageKey = buildAttachmentStorageKey(
          issueId,
          attachmentId,
          filename
        )
        const url = buildAttachmentUrl(attachmentId)
        // Inline images and (EXP-824) MP4/MOV media are probed for their
        // size; media also for its duration. A pdf/zip has neither.
        const isMedia = isInlineMediaContentType(contentType)
        const media =
          isMedia && isProbeableVideoContentType(contentType)
            ? getVideoMetadata(body)
            : null
        const dimensions = isImage ? getImageDimensions(body) : media

        await uploadObject({
          body,
          contentLength: body.byteLength,
          contentType,
          key: storageKey,
        })

        try {
          await db.insert(attachments).values({
            id: attachmentId,
            teamId: issueCtx.teamId,
            boardId: issueCtx.boardId,
            issueId,
            uploaderId: user.id,
            filename,
            contentType,
            sizeBytes: body.byteLength,
            storageKey,
            url,
            width: dimensions?.width ?? null,
            height: dimensions?.height ?? null,
            durationMs: media?.durationMs ?? null,
          })
        } catch (error) {
          try {
            await deleteObject(storageKey)
          } catch (deleteError) {
            console.error(
              `Failed to rollback uploaded attachment object`,
              deleteError
            )
          }
          throw error
        }

        return ok({
          id: attachmentId,
          url,
          // Images embed as `![]()`; video/audio (EXP-824) as a plain link
          // on its own paragraph. Other files are NOT markdown-embeddable —
          // they live in the issue's Files list.
          ...(isImage
            ? { markdown: `![${alt ?? ``}](${url})` }
            : isMedia
              ? { markdown: `[${filename}](${url})` }
              : {}),
          filename,
          contentType,
          sizeBytes: body.byteLength,
          width: dimensions?.width ?? null,
          height: dimensions?.height ?? null,
          durationMs: media?.durationMs ?? null,
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_attachments_delete`,
    {
      description: `Permanently delete an issue attachment by id (the {id} in /api/attachments/{id}) and reclaim its bytes. Descriptions/comments embedding it are rewritten to *(deleted image: …)* in the same transaction.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        const attachment = await getAttachmentTeamContext(id)
        assertBoardGranted(access, attachment.boardId, attachment.teamId)
        // Membership, rewrite and blob reclamation all live in the router —
        // the MCP surface must never fork that logic.
        await caller(user, request).attachments.delete({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )

  // EXP-496: vendor bug intake. Registered only where the instance has an
  // in-app feedback widget (cloud — the same gate as the sidebar Feedback
  // button), so self-hosted agents never see the tool. Deliberately NO
  // grant/scope assertion: it writes to the vendor's own feedback board, not
  // to any of the caller's team data.
  const feedbackWidgetKey = buildRuntimeConfig().feedbackWidget?.widgetKey
  if (feedbackWidgetKey) {
    server.registerTool(
      `exponential_report_bug`,
      {
        description: `File a bug report about Exponential itself (the issue tracker — any client, these MCP tools, sync, relays) to the Exponential team. Use it the moment Exponential misbehaves or a tool result misleads you mid-task. Not for issues in the user's own project. similar = the nearest open reports; a likely duplicate is refused (nothing filed) unless force: true or duplicateOf (a report's id: the text becomes a comment there).`,
        inputSchema: strictInput({
          title: z.string().min(1).max(500),
          description: z.string().min(1).max(10_000),
          force: z.boolean().optional(),
          duplicateOf: z.string().min(1).optional(),
        }),
      },
      async ({ title, description, force, duplicateOf }) => {
        try {
          const limit = agentBugReportLimiter.tryTake(user.id)
          if (!limit.ok) {
            return err(
              new Error(
                `Too many bug reports — retry in ${limit.retryAfterSeconds}s`
              )
            )
          }
          // #EXP-2578 (emcp duplicates.json): only a member of the feedback
          // board's team sees its other reports; anyone else files as before.
          const board = await agentBugReportBoard(feedbackWidgetKey, user.id)
          const member = board?.member === true
          const verdict = duplicateVerdict({
            neighbours:
              member && !duplicateOf
                ? await similarOpenIssues({ scope: { boardIds: [board!.boardId] }, title, description })
                : null,
            force: force === true,
            duplicateOf: duplicateOf ?? null,
          })
          if (verdict.action === `refuse`) return err(new Error(duplicateRefusal(verdict.similar ?? [])))
          if (verdict.action === `comment`) {
            if (!member) return err(new Error(`duplicateOf needs a member of Exponential's team; report without it`))
            const canonicalId = await resolveIssueReference(user.id, duplicateOf!)
            if ((await getIssueTeamContext(canonicalId)).teamId !== board!.teamId) {
              return err(new Error(`duplicateOf must be one of Exponential's reports`))
            }
            const commented = await caller(user, request).comments.create({
              issueId: canonicalId,
              body: duplicateCommentBody(title, description),
            })
            return ok({ duplicateOf: canonicalId, commentId: commented.comment.id })
          }
          const similar = verdict.similar
            ? { similar: verdict.similar.map(({ identifier, title, distance }) => ({ identifier, title, distance: Number(distance.toFixed(3)) })) }
            : {}
          const result = await createAgentBugReport({
            widgetKey: feedbackWidgetKey,
            reporter: { email: user.email, name: user.name ?? null },
            title,
            description,
            userAgent: request.headers.get(`user-agent`),
          })
          // NEW-19 (FEED-144): the reporter's way back = the MCP reads that
          // open the issue to its reporter (resolveIssueTarget). The magic
          // link stays out: it is a credential and transcripts persist.
          return ok({
            ...result,
            ...similar,
            next: `Follow up on ${result.identifier}: exponential_issues {op: "get"}, exponential_comments {op: "list"} and exponential_comments_write {op: "create"} show you its reporter conversation and reply to the team.`,
          })
        } catch (e) {
          return err(e)
        }
      }
    )
  }
}
