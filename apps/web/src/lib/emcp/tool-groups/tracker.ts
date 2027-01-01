// #EXP-2407: The tracker around an issue: attachment reads, labels,
// relations, comment reads + create, activity, status, statuses. Moved
// verbatim out of tools.ts's registerExponentialTools, which composes the
// groups in registration order.
import { z } from "zod"
import { customizableStatusCategoryValues, DEFAULT_ACCENT_COLOR, hexColorSchema } from "@exp/db-schema/domain"
import { TRPCError } from "@trpc/server"
import { and, asc, eq, gte, inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, attachments, comments, issueEvents, issueRelations, issues, issueStatuses, labels, messages } from "@/db/schema"
import { commentAudienceValues, issueRelationTypeValues, issueStatusCategoryDisplayOrder } from "@/lib/domain"
import { getAttachmentTeamContext, getIssueTeamContext, resolveTeamAccess } from "@/lib/team-membership"
import { canonicalizeRelation } from "@/lib/issue-relations"
import { getObject } from "@/lib/storage"
import { isAcceptedImageContentType, SEALED_FILE_NOT_READABLE } from "@/lib/storage/issue-attachments"
import { mintAttachmentToken } from "@/lib/storage/attachment-token"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { activityWire } from "@/lib/activity/wire"
import { noteAgentIssueActivity } from "@/lib/integrations/pr-actor-claims"
import { postReporterReply, validateReporterReplyText } from "@/lib/reporter/reply"
import type { EmcpToolContext } from "@/lib/emcp/request-context"
import { downloadMetaFor } from "@/lib/emcp/files"
import { loadSessionForUser } from "@/lib/sessions/access"
import { err, ok } from "../helpers"
import { inlineImageForContext } from "../inline-image"
import { listIssueAttachments } from "../handlers/attachments-list"
import { loadLooseAttachment } from "../handlers/attachments-loose"
import { listReporterComments } from "../handlers/reporter-view"
import { ALWAYS_LOAD_META } from "../always-load"
import { assertBoardGranted, assertTeamFullyGranted, assertTeamVisible, REPORTER_REPLY_DENIED, reporterReplyAllowed } from "../scope"
import { messageSessionId } from "@/lib/sessions/messages"
import { caller, commentWireColumns, getLabelContext, getStatusContext, isoDateTime, issueStatusEnumSchema, MAX_INLINE_TEXT_BYTES, page, pageInput, READ_ONLY, resolveIssueId, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerTrackerTools(scope: ToolScope) {
  const { server, user, request, access, loadCallerSession, forwardIntoIssue, resolveIssueTarget } = scope

  // -----------------------------------------------------------------------
  // Attachments
  // -----------------------------------------------------------------------

  // EXP-988/EXP-979: the issue's Files list. Access = attachments_get's rule
  // (grant on the issue's board + team membership); the query lives in the
  // handler file. Metadata only — bytes ride exponential_attachments_get.
  server.registerTool(
    `exponential_attachments_list`,
    {
      annotations: READ_ONLY,
      description: `List an issue's attachments (UUID or identifier), newest first: id, filename, contentType, sizeBytes, createdAt and the commentId when a file hangs on a comment. Metadata only; exponential_attachments_get fetches one file's bytes. Paged with limit/offset; total counts every row.`,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        limit: z.number().int().min(1).max(200).default(50),
        offset: z.number().int().min(0).default(0),
      }),
    },
    async ({ issueId: issueIdInput, limit, offset }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        const ctxIssue = await getIssueTeamContext(issueId)
        assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        await resolveTeamAccess(user.id, ctxIssue.teamId)
        return ok(await listIssueAttachments({ issueId, limit, offset }))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_attachments_get`,
    {
      annotations: READ_ONLY,
      description: `Fetch an attachment by id — every content type. Markdown embeds look like ![alt](/api/attachments/{id}); pass that {id}. Always returns metadata plus a short-lived signed downloadUrl: fetch it (curl/wget) into your working directory to read non-image files (xlsx, PDF, CSV, ...) with real tooling. Images additionally come back as inline image content, downscaled when large (the JSON's inline field reports what was sent; downloadUrl always has the original); small text files include their text inline.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }, extra) => {
      try {
        // Issue attachments first; EXP-1291: a conversation message's file
        // (`attachments.message_id`) shares the /api/attachments/{id} url
        // shape, so an agent's fetch of a message embed resolves here too,
        // gated by the message's session visibility.
        const attachment = await getAttachmentTeamContext(id).then(
          (issueAttachment) => {
            assertBoardGranted(
              access,
              issueAttachment.boardId,
              issueAttachment.teamId
            )
            return issueAttachment
          },
          async (error: unknown) => {
            if (!(error instanceof TRPCError && error.code === `NOT_FOUND`)) {
              throw error
            }
            const [messageAttachment] = await db
              .select({
                teamId: attachments.teamId,
                sessionId: messageSessionId(),
                storageKey: attachments.storageKey,
                contentType: attachments.contentType,
                filename: attachments.filename,
                sizeBytes: attachments.sizeBytes,
                durationMs: attachments.durationMs,
                sealed: attachments.sealed,
              })
              .from(attachments)
              .innerJoin(messages, eq(messages.id, attachments.messageId))
              .where(eq(attachments.id, id))
              .limit(1)
            if (!messageAttachment) {
              // #FEED-425: on no message yet = a loose upload, for its
              // uploader and the session tree it came from.
              const loose = await loadLooseAttachment({ id, userId: user.id, access, caller: loadCallerSession })
              if (!loose) throw error
              return loose
            }
            await loadSessionForUser(user.id, messageAttachment.sessionId)
            assertTeamFullyGranted(access, messageAttachment.teamId)
            return messageAttachment
          }
        )
        await resolveTeamAccess(user.id, attachment.teamId)
        // #EXP-2969: no link to bytes only the message's reader can open.
        if (`sealed` in attachment && attachment.sealed) throw new Error(SEALED_FILE_NOT_READABLE)

        // EXP-704: the token is minted only after the grant + membership
        // checks above, bound to this one attachment — the URL is a complete
        // credential the route accepts without a session, so any agent
        // (launcher or external MCP client) can download any content type
        // with no size cap and no base64 in context. The origin is
        // `appBaseUrl()` like every other outbound link: behind a TLS-
        // terminating proxy Bun sees plain HTTP, so the request origin mints
        // an `http://` URL that a plain `curl -o` (no `-L`) saves the
        // redirect body of. Falls back to the request origin only when
        // BETTER_AUTH_URL is unset (the caller reached us on this host, so
        // that URL is reachable too).
        const { token, expiresAt } = mintAttachmentToken(id, user.id)
        const origin = process.env.BETTER_AUTH_URL
          ? appBaseUrl()
          : new URL(request.url).origin
        const payload: Record<string, unknown> = {
          id,
          filename: attachment.filename,
          contentType: attachment.contentType,
          sizeBytes: attachment.sizeBytes,
          downloadUrl: `${origin}/api/attachments/${id}?token=${token}`,
          expiresAt: expiresAt.toISOString(),
        }
        if (`durationMs` in attachment && attachment.durationMs != null) {
          payload.durationMs = attachment.durationMs
        }
        // #NEW-149 (files.json `download`): a client that declared the files
        // extension's `download` (flag on) gets the signed URL as a DownloadTarget.
        const filesMeta = downloadMetaFor(extra as unknown as EmcpToolContext, {
          filename: attachment.filename,
          contentType: attachment.contentType,
          sizeBytes: attachment.sizeBytes,
          downloadUrl: payload.downloadUrl as string,
          expiresAt: expiresAt.toISOString(),
        })
        const withFilesMeta = <T extends object>(result: T) => (filesMeta ? { ...result, _meta: filesMeta } : result)

        const contentType = attachment.contentType
        // EXP-853 review: the inline copy goes through sharp, so classify
        // with the SAME accepted-image set the uploads use — a stored
        // `image/svg+xml` is an `image/` type sharp would hand to librsvg.
        const isImage = isAcceptedImageContentType(contentType)
        const isTextLike =
          contentType.startsWith(`text/`) ||
          contentType === `application/json` ||
          contentType.endsWith(`+json`) ||
          contentType === `application/csv`

        if (isTextLike && attachment.sizeBytes <= MAX_INLINE_TEXT_BYTES) {
          const object = await getObject(attachment.storageKey)
          if (!object?.Body) throw new Error(`Attachment object not found`)
          const bytes = await object.Body.transformToByteArray()
          payload.text = Buffer.from(bytes).toString(`utf8`)
        }

        if (isImage) {
          const object = await getObject(attachment.storageKey)
          if (!object?.Body) throw new Error(`Attachment object not found`)
          const bytes = await object.Body.transformToByteArray()
          // EXP-854: the inline copy is bounded (1280 px / 300 KB WebP) —
          // base64 of a raw 12 MP screenshot is tens of thousands of tokens
          // out of the window the run still needs for its work. The original
          // stays one `downloadUrl` fetch away. A null here means the bytes
          // could not be decoded (or sharp is unavailable): inline the
          // original rather than send no picture at all (EXP-511).
          const inlined = await inlineImageForContext(bytes, contentType)
          const inlineBytes = inlined?.data ?? bytes
          const inlineType = inlined?.mimeType ?? contentType
          payload.inline = {
            mimeType: inlineType,
            width: inlined?.width,
            height: inlined?.height,
            bytes: inlineBytes.byteLength,
            downscaled: inlined?.downscaled ?? false,
          }
          return withFilesMeta({
            content: [
              {
                type: `image` as const,
                data: Buffer.from(inlineBytes).toString(`base64`),
                mimeType: inlineType,
              },
              {
                type: `text` as const,
                text: JSON.stringify(payload, null, 2),
              },
            ],
          })
        }

        return withFilesMeta(ok(payload))
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Labels
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_labels_list`,
    {
      annotations: READ_ONLY,
      description: `List labels for a team.`,
      inputSchema: strictInput({ teamId: uuidString, ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        // Labels are team-level but issue workflows in a granted board
        // need them, so a visible (board-granted) team suffices to read.
        assertTeamVisible(access, teamId)
        await resolveTeamAccess(user.id, teamId)
        const rows = await db
          .select()
          .from(labels)
          .where(eq(labels.teamId, teamId))
          .orderBy(asc(labels.sortOrder), asc(labels.name))
          .limit(limit)
          .offset(offset)
        return ok(rows)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_labels_get`,
    {
      annotations: READ_ONLY,
      description: `Get a label by id (must be in a team the user belongs to).`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        const [label] = await db
          .select()
          .from(labels)
          .where(eq(labels.id, id))
          .limit(1)
        if (!label) return err(new Error(`Label not found`))
        assertTeamVisible(access, label.teamId)
        await resolveTeamAccess(user.id, label.teamId)
        return ok(label)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_labels_create`,
    {
      description: `Create a label in a team.`,
      inputSchema: strictInput({
        teamId: uuidString,
        name: z.string().min(1).max(255),
        color: hexColorSchema.default(DEFAULT_ACCENT_COLOR),
      }),
    },
    async (input) => {
      try {
        // Label mutations touch every board in the team — whole-
        // team grant required.
        assertTeamFullyGranted(access, input.teamId)
        const result = await caller(user, request).labels.create(input)
        return ok(result.label)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_labels_update`,
    {
      description: `Update a label's name or color (by its UUID). Returns the updated label.`,
      inputSchema: strictInput({
        id: uuidString,
        name: z.string().min(1).max(255).optional(),
        color: hexColorSchema.optional(),
      }),
    },
    async ({ id, ...rest }) => {
      try {
        const { teamId } = await getLabelContext(id)
        assertTeamFullyGranted(access, teamId)
        const result = await caller(user, request).labels.update({
          teamId,
          labelId: id,
          ...rest,
        })
        return ok(result.label)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_labels_delete`,
    {
      description: `Delete a label (by its UUID).`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        const { teamId } = await getLabelContext(id)
        assertTeamFullyGranted(access, teamId)
        await caller(user, request).labels.delete({ teamId, labelId: id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Issue ↔ Label
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_issue_labels_add`,
    {
      description: `Attach a label to an issue (UUID or identifier; teams must match).`,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        labelId: uuidString,
      }),
    },
    async ({ issueId: issueIdInput, labelId }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(issueId)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        await caller(user, request).issueLabels.add({ issueId, labelId })
        return ok({ ok: true })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_issue_labels_remove`,
    {
      description: `Detach a label from an issue (UUID or identifier).`,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        labelId: uuidString,
      }),
    },
    async ({ issueId: issueIdInput, labelId }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(issueId)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        await caller(user, request).issueLabels.remove({ issueId, labelId })
        return ok({ ok: true })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Issue ↔ Issue (EXP-736)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_issue_relations_add`,
    {
      description: `Link two issues (UUIDs or identifiers, same team). Stored one way: blocks = issueId blocks relatedIssueId, parent = issueId is the parent, duplicate = issueId duplicates relatedIssueId, related is symmetric. Pass inverse:true to state it the other way round (blocked by / sub-issue of / duplicated by).`,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        relatedIssueId: z.string().min(1),
        type: z.enum(issueRelationTypeValues),
        inverse: z.boolean().optional(),
      }),
    },
    async ({ issueId: issueIdInput, relatedIssueId: relatedInput, type, inverse }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        const relatedIssueId = await resolveIssueId(
          relatedInput,
          user.id,
          access
        )
        if (!access.full) {
          for (const id of [issueId, relatedIssueId]) {
            const ctxIssue = await getIssueTeamContext(id)
            assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
          }
        }
        const result = await caller(user, request).relations.create({
          issueId,
          relatedIssueId,
          type,
          inverse,
        })
        noteAgentIssueActivity(issueId, user.id)
        noteAgentIssueActivity(relatedIssueId, user.id)
        return ok({ ok: true, txId: result.txId })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_issue_relations_remove`,
    {
      description: `Unlink two issues. Name the pair in the direction the link is stored (see exponential_issue_relations_add); exponential_issues_get lists them.`,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        relatedIssueId: z.string().min(1),
        type: z.enum(issueRelationTypeValues),
      }),
    },
    async ({ issueId: issueIdInput, relatedIssueId: relatedInput, type }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        const relatedIssueId = await resolveIssueId(
          relatedInput,
          user.id,
          access
        )
        if (!access.full) {
          // BOTH sides, exactly like _add: unlinking mutates the far issue's
          // graph too, so a token granted only one of the two boards must not
          // reach through the row to the other.
          for (const id of [issueId, relatedIssueId]) {
            const ctxIssue = await getIssueTeamContext(id)
            assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
          }
        }
        const canonical = canonicalizeRelation(issueId, relatedIssueId, type)
        const [row] = await db
          .select({ id: issueRelations.id })
          .from(issueRelations)
          .where(
            and(
              eq(issueRelations.issueId, canonical.issueId),
              eq(issueRelations.relatedIssueId, canonical.relatedIssueId),
              eq(issueRelations.type, canonical.type)
            )
          )
          .limit(1)
        if (!row) {
          throw new TRPCError({
            code: `NOT_FOUND`,
            message: `Relation not found`,
          })
        }
        const result = await caller(user, request).relations.delete({
          id: row.id,
        })
        noteAgentIssueActivity(issueId, user.id)
        noteAgentIssueActivity(relatedIssueId, user.id)
        return ok({ ok: true, id: row.id, txId: result.txId })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Comments
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_comments_list`,
    {
      annotations: READ_ONLY,
      description: `List comments on an issue (oldest first) by UUID or human identifier (e.g. "MET-12"). Rows include their linked attachments. The MCP user must have access to the issue's team.`,
      _meta: ALWAYS_LOAD_META,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        limit: z.number().int().min(1).max(200).default(100),
        offset: z.number().int().min(0).default(0),
      }),
    },
    async ({ issueId: issueIdInput, limit, offset }) => {
      try {
        const target = await resolveIssueTarget(issueIdInput)
        if (target.kind === `reporter`) {
          // NEW-19: the reporter reads their conversation only.
          return ok(
            await listReporterComments(target.reporter, { limit, offset })
          )
        }
        const { issueId } = target
        const rows = await db
          .select(commentWireColumns)
          .from(comments)
          .where(eq(comments.issueId, issueId))
          .orderBy(asc(comments.createdAt))
          .limit(limit)
          .offset(offset)
        const linked =
          rows.length > 0
            ? await db
                .select({
                  id: attachments.id,
                  commentId: attachments.commentId,
                  filename: attachments.filename,
                  contentType: attachments.contentType,
                  sizeBytes: attachments.sizeBytes,
                  url: attachments.url,
                })
                .from(attachments)
                .where(
                  inArray(
                    attachments.commentId,
                    rows.map((row) => row.id)
                  )
                )
            : []
        return ok(
          rows.map((row) => ({
            ...row,
            attachments: linked
              .filter((a) => a.commentId === row.id)
              .map(({ commentId: _commentId, ...rest }) => rest),
          }))
        )
      } catch (e) {
        return err(e)
      }
    }
  )

  // FEED-87: the issue's activity log (the timeline's events, unfolded) as
  // per-field history: who changed what and when, agent runs included.
  server.registerTool(
    `exponential_issues_activity`,
    {
      annotations: READ_ONLY,
      description: `Issue activity history, oldest first: {field, from, to, actorId, actorKind user|agent|automation, sessionId, at} per change (status ids, assignee, label, priority, estimate, title, board, pr, relation). since: ISO, at or after (the last row's at; rows sharing that instant repeat, dedupe by id).`,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        since: isoDateTime.optional(),
        limit: z.number().int().min(1).max(500).default(200),
      }),
    },
    async ({ issueId: issueIdInput, since, limit }) => {
      try {
        const issueId = await resolveIssueId(issueIdInput, user.id, access)
        const ctxIssue = await getIssueTeamContext(issueId)
        assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        await resolveTeamAccess(user.id, ctxIssue.teamId)
        const rows = await db
          .select({
            id: issueEvents.id,
            type: issueEvents.type,
            payload: issueEvents.payload,
            actorUserId: issueEvents.actorUserId,
            actorAgentId: issueEvents.actorAgentId,
            actorAgentName: agents.name,
            viaMcp: issueEvents.viaMcp,
            sessionId: issueEvents.sessionId,
            createdAt: issueEvents.createdAt,
          })
          .from(issueEvents)
          .leftJoin(agents, eq(agents.id, issueEvents.actorAgentId))
          .where(
            and(
              eq(issueEvents.issueId, issueId),
              // At-or-after, never strictly after: one `issues.update` writes
              // its events with ONE `now()`, and `at` is serialized at ms
              // precision, so a strict cut at the last row's instant would
              // drop its siblings. A repeat is deduped by id; a skip is lost.
              since ? gte(issueEvents.createdAt, new Date(since)) : undefined
            )
          )
          .orderBy(asc(issueEvents.createdAt), asc(issueEvents.id))
          .limit(limit)
        return ok(rows.map(activityWire))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_comments_create`,
    {
      description: `Comment on an issue (UUID or identifier, e.g. "MET-12") as the MCP user ("via MCP"); body = plain GFM. parentId (from exponential_comments_list) replies under that comment; replies are one level deep. audience "reporter" (top-level, a widget issue with a reporter email) also emails it; reporterEmailed says whether it went out.`,
      _meta: ALWAYS_LOAD_META,
      inputSchema: strictInput({
        issueId: z.string().min(1),
        body: z.string().trim().min(1).max(10_000).describe(`Plain GFM text`),
        attachmentIds: z.array(uuidString).max(10).optional(),
        parentId: uuidString.optional(),
        audience: z.enum(commentAudienceValues).optional(),
      }),
    },
    async ({ issueId: issueIdInput, body, attachmentIds, parentId, audience }) => {
      try {
        const target = await resolveIssueTarget(issueIdInput)
        // SLOP-4: a reporter reply EMAILS an outside address with text the
        // reporter chose, so it needs a person behind it: never a
        // board-confined OAuth grant or scoped key, never an unattended run.
        // #FEED-382: the member's own rights confined to teams (the
        // Assistant, a team agent) may, on an issue of a team they cover.
        // The reporter's OWN reply (NEW-19) is one too; resolveIssueTarget
        // already takes that fallback only under the full-access rule (NEW-85).
        if (audience === `reporter` || target.kind === `reporter`) {
          const allowed = target.kind === `reporter` ? access.full : reporterReplyAllowed(access, target.ctxIssue.teamId)
          if (!allowed) throw new Error(REPORTER_REPLY_DENIED)
          const own = await loadCallerSession()
          if (own?.unattended) {
            throw new Error(
              `audience "reporter" is refused in an unattended session: a person must send replies to a reporter. Post a team comment instead.`
            )
          }
        }
        if (target.kind === `reporter`) {
          // NEW-19: the reporter answers through the SAME write as the
          // magic-link page (lib/reporter/reply.ts): a top-level reporter
          // comment, no attachments, the per-issue reply bucket.
          if (parentId || attachmentIds?.length || audience === `team`) {
            throw new Error(
              `As the reporter you reply top-level to the team: no parentId, attachmentIds or audience "team".`
            )
          }
          const validated = validateReporterReplyText(body)
          if (!validated.ok) throw new Error(validated.error)
          const { issue } = target.reporter
          const reply = await postReporterReply(target.reporter, validated.text)
          if (!reply.ok) {
            throw new Error(
              `Too many replies — retry in ${reply.retryAfterSeconds}s`
            )
          }
          return ok({
            id: reply.message.id,
            issueId: issue.id,
            issueIdentifier: issue.identifier,
            source: `reporter`,
            audience: `reporter`,
            createdAt: reply.message.createdAt,
          })
        }
        // The member gate above already checked the grant and the team.
        const { issueId } = target
        // #EXP-1682: a message's file (a person's pasted screenshot) is
        // copied onto the issue first, so the comment can carry it.
        const commentAttachmentIds = attachmentIds?.length
          ? await forwardIntoIssue(attachmentIds, issueId, target.ctxIssue.teamId)
          : attachmentIds
        const result = await caller(user, request).comments.create({
          issueId,
          body,
          ...(commentAttachmentIds ? { attachmentIds: commentAttachmentIds } : {}),
          ...(parentId ? { parentId } : {}),
          ...(audience ? { audience } : {}),
        })
        noteAgentIssueActivity(issueId, user.id)
        // EXP-1241: the issue's identifier rides beside the row, so the
        // run's comment card links `<issue>?comment=<id>` (the preview's
        // `issue@` ref reads it as the issue's identifier twin).
        const [issue] = await db
          .select({ identifier: issues.identifier })
          .from(issues)
          .where(eq(issues.id, issueId))
          .limit(1)
        return ok({
          ...result.comment,
          ...(issue?.identifier ? { issueIdentifier: issue.identifier } : {}),
          reporterEmailed: result.reporterEmailed,
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Coding flow (status + pull requests)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_issues_update_status`,
    {
      description: `Set an issue's status (UUID or identifier). Pass status (builtin enum) or statusId (a team status row from exponential_statuses {op: "list"}). Status changes are normally AUTOMATIC — PR open/merge apply the team's configured status automation — so set one directly only when the user explicitly asks.`,
      inputSchema: strictInput({
        id: z.string().min(1),
        status: issueStatusEnumSchema.optional(),
        statusId: uuidString.optional(),
      }),
    },
    async ({ id: idOrIdentifier, status, statusId }) => {
      try {
        if ((status === undefined) === (statusId === undefined)) {
          throw new Error(`Pass exactly one of status or statusId`)
        }
        const id = await resolveIssueId(idOrIdentifier, user.id, access)
        if (!access.full) {
          const ctxIssue = await getIssueTeamContext(id)
          assertBoardGranted(access, ctxIssue.boardId, ctxIssue.teamId)
        }
        const result = await caller(user, request).issues.update({
          id,
          status,
          statusId,
        })
        noteAgentIssueActivity(id, user.id)
        return ok(result.issue)
      } catch (e) {
        return err(e)
      }
    }
  )

  // EXP-660: custom status CRUD (FEED-17). Membership and every invariant
  // (started ≤ 4, locked builtins, unique names, reassign-before-delete) live
  // in the statuses router — these only add the grant check and project.
  server.registerTool(
    `exponential_statuses_create`,
    {
      description: `Create a custom issue status in a category (never duplicate; started allows at most 4 rows per team). Names are unique per team, color is #rrggbb. Team members only; ids via exponential_statuses {op: "list"}.`,
      inputSchema: strictInput({
        teamId: uuidString,
        category: z.enum(customizableStatusCategoryValues),
        name: z.string().min(1).max(255),
        color: hexColorSchema,
      }),
    },
    async (input) => {
      try {
        assertTeamFullyGranted(access, input.teamId)
        const result = await caller(user, request).statuses.create(input)
        return ok(result.status)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_statuses_update`,
    {
      description: `Rename or recolor a custom issue status (by its UUID). Builtin statuses (builtinKey set) are locked and the category is immutable. Team members only. Returns the updated status.`,
      inputSchema: strictInput({
        id: uuidString,
        name: z.string().min(1).max(255).optional(),
        color: hexColorSchema.optional(),
      }),
    },
    async ({ id, ...rest }) => {
      try {
        const { teamId } = await getStatusContext(id)
        assertTeamFullyGranted(access, teamId)
        const result = await caller(user, request).statuses.update({
          teamId,
          statusId: id,
          ...rest,
        })
        return ok(result.status)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_statuses_delete`,
    {
      description: `Delete a custom issue status (by its UUID). Builtins refuse. When issues still use it the call fails with their count until reassignToId names a same-team replacement (not duplicate). Team members only.`,
      inputSchema: strictInput({
        id: uuidString,
        reassignToId: uuidString.optional(),
      }),
    },
    async ({ id, reassignToId }) => {
      try {
        const { teamId } = await getStatusContext(id)
        assertTeamFullyGranted(access, teamId)
        const result = await caller(user, request).statuses.delete({
          teamId,
          statusId: id,
          reassignToId,
        })
        return ok({
          ok: true,
          id,
          reassigned: result.reassigned,
          reassignedToId: result.reassignedToId,
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_statuses_list`,
    {
      annotations: READ_ONLY,
      description: `List a team's issue statuses (id, name, category, color, position, builtinKey). Use id as statusId in exponential_issues_update.`,
      inputSchema: strictInput({ teamId: uuidString, ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        // Team-level read like labels: a visible (board-granted) team
        // suffices, membership is still checked.
        assertTeamVisible(access, teamId)
        await resolveTeamAccess(user.id, teamId)
        const rows = await db
          .select({
            id: issueStatuses.id,
            name: issueStatuses.name,
            category: issueStatuses.category,
            color: issueStatuses.color,
            builtinKey: issueStatuses.builtinKey,
            sortOrder: issueStatuses.sortOrder,
            createdAt: issueStatuses.createdAt,
          })
          .from(issueStatuses)
          .where(eq(issueStatuses.teamId, teamId))
        // Rule 1 of the cross-platform resolution contract
        // (lib/team-statuses.ts): category display order, then sortOrder,
        // createdAt, id.
        const rank = new Map<string, number>(
          issueStatusCategoryDisplayOrder.map((category, index) => [
            category,
            index,
          ])
        )
        rows.sort(
          (a, b) =>
            (rank.get(a.category) ?? 99) - (rank.get(b.category) ?? 99) ||
            a.sortOrder - b.sortOrder ||
            a.createdAt.getTime() - b.createdAt.getTime() ||
            (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
        )
        const positions = new Map<string, number>()
        return ok(
          page(
            rows.map((row) => {
              const position = (positions.get(row.category) ?? 0) + 1
              positions.set(row.category, position)
              return {
                id: row.id,
                name: row.name,
                category: row.category,
                color: row.color,
                position,
                builtinKey: row.builtinKey,
              }
            }),
            limit,
            offset
          )
        )
      } catch (e) {
        return err(e)
      }
    }
  )
}
