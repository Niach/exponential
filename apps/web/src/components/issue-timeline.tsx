import { useAppName } from "@/hooks/use-apps"
import { withViaApp } from "@exp/domain-contract/via-app"
import { useEffect, useMemo, useRef, useState } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { useSearch } from "@tanstack/react-router"
import type { CommentAudience } from "@exp/db-schema/domain"
import type {
  Attachment,
  Comment,
  Issue,
  IssueEvent,
  Label,
  Board,
  User,
} from "@/db/schema"
import { Button, LiveDot } from "@exp/ui"
import { trpc } from "@/lib/trpc-client"
import {
  attachmentCollection,
  commentCollection,
  issueEventCollection,
  labelCollection,
  boardCollection,
} from "@/lib/collections"
import { CommentComposer } from "@/components/comment-composer"
import { useComposerDraftKeys } from "@/hooks/use-composer-draft"
import {
  issueMemoryOwner,
  readTabMemory,
  writeTabMemory,
} from "@/lib/work-tab-memory"
import { EventRow } from "@/components/comment-rows/event"
import { foldActivity, type ActivityBarrier } from "@/lib/activity/fold"
import {
  RegularCommentRow,
  type CommentCardProps,
} from "@/components/comment-rows/regular"
import { countNestedComments, nestComments } from "@/lib/comment-replies"
import { TimelineRow } from "@/components/comment-rows/timeline-row"
import { relativeTime } from "@/components/comment-rows/format"
import { displayUserName } from "@/lib/user-display"
import { movedPeople } from "@exp/domain-contract/issue-move"
import { issueActor } from "@exp/domain-contract/agent-settings"
import { useAllAgentRows } from "@/hooks/use-agent-row"
import { getCommentBodyText } from "@/lib/domain"
import type { WidgetSubmission } from "@/hooks/use-widget-submission"
import {
  reporterDisplayName,
  toastReporterReply,
} from "@/components/reporter-reply-copy"

interface IssueTimelineProps {
  issue: Issue
  currentUserId: string
  users: User[]
  /** EXP-568: on phones the composer lives in the floating bottom bar, so the
   *  timeline must not render a second one at the end of the list. */
  hideComposer?: boolean
  /** SLOP-4: the widget submission behind this issue (`useWidgetSubmission`,
   *  fetched once by the detail) — names reporter comments and, when it
   *  carries an email, offers the composer's "Reply to reporter" toggle. */
  submission?: WidgetSubmission | null
}

/** EXP-1241: how long a `?comment=` target keeps its active-fill wash. */
export const COMMENT_FOCUS_MS = 1500

/** EXP-1241: bring the `?comment=<id>` comment into view and wash it with the
 *  active fill, fading out over `COMMENT_FOCUS_MS` (no wash under reduce
 *  motion, just the scroll). The wash is an inset shadow, so the card keeps
 *  its own fill under it. True once the comment was found. */
export function focusComment(root: HTMLElement, commentId: string): boolean {
  const node = root.querySelector<HTMLElement>(
    `[data-comment-id="${commentId.replace(/["\\]/g, ``)}"]`
  )
  if (!node) return false
  const reduced =
    typeof window.matchMedia === `function` &&
    window.matchMedia(`(prefers-reduced-motion: reduce)`).matches
  node.scrollIntoView?.({ block: `center`, behavior: reduced ? `auto` : `smooth` })
  if (!reduced) {
    node.animate?.(
      [
        { boxShadow: `inset 0 0 0 100vmax var(--color-glass-active)` },
        { boxShadow: `inset 0 0 0 100vmax transparent` },
      ],
      { duration: COMMENT_FOCUS_MS, easing: `ease-out` }
    )
  }
  return true
}

// The comments (nested replies) + activity events (status/assignee/label/PR), rendered as
// a Linear-style timeline. EXP-900: the events are FOLDED at read time
// (`lib/activity/fold.ts`, mirrored ×4) — a same-actor round trip that changed
// nothing vanishes, a chain collapses to its net change — and the header's
// "Show all" toggle brings the raw rows back (EXP-468).
export function IssueTimeline({
  issue,
  currentUserId,
  users,
  hideComposer = false,
  submission = null,
}: IssueTimelineProps) {
  const { data: comments } = useLiveQuery(
    (query) =>
      query
        .from({ comments: commentCollection })
        .where(({ comments }) => eq(comments.issueId, issue.id))
        .orderBy(({ comments }) => comments.createdAt)
        // Equal timestamps must not reorder between syncs (EXP-668).
        .orderBy(({ comments }) => comments.id)
  )

  const { data: events } = useLiveQuery(
    (query) =>
      query
        .from({ e: issueEventCollection })
        .where(({ e }) => eq(e.issueId, issue.id))
        .orderBy(({ e }) => e.createdAt)
        .orderBy(({ e }) => e.id)
  )

  const { data: labels } = useLiveQuery((query) =>
    query.from({ labels: labelCollection })
  )

  // Board names for board_moved rows (EXP-57).
  const { data: boards } = useLiveQuery((query) =>
    query.from({ boards: boardCollection })
  )

  // Comment attachments (EXP-554): linked rows ride attachments.comment_id,
  // grouped per comment for the strips below each body.
  const { data: issueAttachments } = useLiveQuery(
    (query) =>
      query
        .from({ attachments: attachmentCollection })
        .where(({ attachments }) => eq(attachments.issueId, issue.id))
  )
  const commentAttachmentMap = useMemo(() => {
    const map = new Map<string, Attachment[]>()
    for (const row of (issueAttachments ?? []) as Attachment[]) {
      if (!row.commentId) continue
      const list = map.get(row.commentId) ?? []
      list.push(row)
      map.set(row.commentId, list)
    }
    for (const list of map.values()) {
      list.sort(
        (a, b) =>
          new Date(a.createdAt).getTime() - new Date(b.createdAt).getTime()
      )
    }
    return map
  }, [issueAttachments])

  // EXP-1241: `?comment=<id>` (a run's comment card, a notification) scrolls
  // to that comment once it has synced, once per id.
  const { comment: focusCommentId } = useSearch({ strict: false }) as {
    comment?: string
  }
  const rootRef = useRef<HTMLDivElement | null>(null)
  const focusedRef = useRef<string | null>(null)
  const commentCount = comments?.length ?? 0
  useEffect(() => {
    const root = rootRef.current
    if (!root || !focusCommentId || focusedRef.current === focusCommentId) return
    if (focusComment(root, focusCommentId)) focusedRef.current = focusCommentId
  }, [focusCommentId, commentCount])

  // #EXP-2270 (issue-move.json PEOPLE): someone the team doesn't sync reads
  // by the name their move snapshotted (rows only, never a picker).
  const userMap = useMemo(() => {
    const map = new Map(users.map((u) => [u.id, u]))
    const snapshot = movedPeople(
      ((events ?? []) as IssueEvent[]).map((event) => ({
        type: event.type,
        createdAt: new Date(event.createdAt).toISOString(),
        payload: event.payload,
      }))
    )
    for (const [id, name] of Object.entries(snapshot)) {
      if (!map.has(id)) map.set(id, { id, name } as User)
    }
    return map
  }, [users, events])
  // #EXP-1383: agent actors (events, comments, the creation row) resolve
  // against the synced agents (`issueActor`).
  const agents = useAllAgentRows()
  const labelMap = useMemo(
    () => new Map((labels ?? []).map((l) => [l.id, l as Label])),
    [labels]
  )
  const boardMap = useMemo(
    () => new Map((boards ?? []).map((p) => [p.id, p as Board])),
    [boards]
  )

  const commentTeamId = boardMap.get(issue.boardId)?.teamId
  const [editingCommentId, setEditingCommentId] = useState<string | null>(null)
  // EXP-741: the top-level card whose inline reply composer is open (one at
  // a time, like the edit form).
  // EXP-894: remembered across a work-tab switch, like the drafts.
  const memoryOwner = issueMemoryOwner(issue.id)
  const [replyingToId, setReplyingToIdState] = useState<string | null>(
    () => readTabMemory<string>(memoryOwner, `replyingTo`) ?? null
  )
  const setReplyingToId = (id: string | null) => {
    setReplyingToIdState(id)
    writeTabMemory(memoryOwner, `replyingTo`, id)
  }

  const list = (comments ?? []) as Comment[]
  // EXP-741: replies ride inside their parent's card, so only top-level
  // comments are timeline entries; the header count still counts every row.
  const nested = useMemo(() => nestComments(list), [list])
  // #FEED-219 (composer-draft.json): with no reply open, the thread holding
  // a reply DRAFT opens its reply composer (a reload, another device).
  const draftKeys = useComposerDraftKeys()
  const draftReplyId =
    replyingToId === null
      ? (list.find((comment) => draftKeys.has(`reply:${comment.id}`))?.id ?? null)
      : null
  const openReplyId = replyingToId ?? draftReplyId

  // EXP-468: the fold is the default view; "Show all" is per issue and, like
  // the reply state, survives a work-tab switch.
  const [showAllActivity, setShowAllActivityState] = useState<boolean>(
    () => readTabMemory<boolean>(memoryOwner, `showAllActivity`) ?? false
  )
  const setShowAllActivity = (value: boolean) => {
    setShowAllActivityState(value)
    writeTabMemory(memoryOwner, `showAllActivity`, value)
  }

  // EXP-900: fold the FULL event list (a `created` row by another actor still
  // breaks a run), with every comment — replies included — as a barrier, so a
  // reviewer's "no" between two status moves keeps both of them. `created`
  // rows drop out afterwards (EXP-530: the header already shows creation).
  const { visibleEvents, hiddenCount } = useMemo(() => {
    const rawEvents = (events ?? []) as IssueEvent[]
    const barriers: ActivityBarrier[] = list.map((comment) => ({
      issueId: comment.issueId,
      actorUserId: comment.authorId,
      actorAgentId: comment.authorAgentId,
      createdAt: comment.createdAt,
    }))
    const folded = showAllActivity
      ? rawEvents
      : foldActivity(rawEvents, barriers)
    const visible = folded.filter((e) => e.type !== `created`)
    const rawVisible = rawEvents.filter((e) => e.type !== `created`).length
    return {
      visibleEvents: visible as IssueEvent[],
      hiddenCount: rawVisible - visible.length,
    }
  }, [events, list, showAllActivity])

  type TimelineItem =
    | { kind: `comment`; at: number; comment: Comment }
    | { kind: `event`; at: number; event: IssueEvent }
  const merged = useMemo<TimelineItem[]>(() => {
    const items: TimelineItem[] = [
      ...nested.topLevel.map((c) => ({
        kind: `comment` as const,
        at: new Date(c.createdAt).getTime(),
        comment: c,
      })),
      ...visibleEvents.map((e) => ({
        kind: `event` as const,
        at: new Date(e.createdAt).getTime(),
        event: e,
      })),
    ]
    items.sort((a, b) => a.at - b.at)
    return items
  }, [nested, visibleEvents])
  const activityCount =
    merged.length - nested.topLevel.length + countNestedComments(nested)

  const handleSubmit = async (
    body: string,
    attachmentIds: string[],
    audience: CommentAudience
  ) => {
    const result = await trpc.comments.create.mutate({
      issueId: issue.id,
      body,
      attachmentIds,
      audience,
    })
    toastReporterReply(result.reporterEmailed)
  }

  // EXP-741: a reply is an ordinary comment with `parentId`; the composer
  // under the card closes once the create lands.
  const handleSubmitReply = async (
    parentId: string,
    body: string,
    attachmentIds: string[]
  ) => {
    await trpc.comments.create.mutate({
      issueId: issue.id,
      body,
      attachmentIds,
      parentId,
    })
    setReplyingToId(null)
  }

  const handleEditSave = async (
    comment: Comment,
    nextText: string,
    attachmentIds: string[]
  ) => {
    const currentIds = (commentAttachmentMap.get(comment.id) ?? []).map(
      (row) => row.id
    )
    const unchanged =
      nextText === getCommentBodyText(comment.body) &&
      attachmentIds.length === currentIds.length &&
      attachmentIds.every((id) => currentIds.includes(id))
    if (!unchanged) {
      await trpc.comments.update.mutate({
        id: comment.id,
        body: nextText,
        attachmentIds,
      })
    }
    setEditingCommentId(null)
  }

  const handleDelete = async (commentId: string) => {
    await trpc.comments.delete.mutate({ id: commentId })
  }

  // One comment's card props — the same for a top-level card and for each
  // reply under it (EXP-741), so replies edit and delete like their parent.
  // Author-only, no global-admin bypass (EXP-398): the server refuses the
  // mutation for anyone else, so offering the menu would only ever be a lie.
  // SLOP-4: a reporter comment (no author) edits for nobody and deletes for
  // any member — moderation of a stranger's words.
  const reporterName = submission?.reporterName ?? null
  const reporterEmail = submission?.reporterEmail ?? null
  const cardProps = (comment: Comment): CommentCardProps => {
    const who = issueActor(
      { actorAgentId: comment.authorAgentId, actorUserId: comment.authorId },
      agents
    )
    return {
      author: comment.authorId ? userMap.get(comment.authorId) : undefined,
      authorAgent: who?.kind === `agent` ? who : null,
      comment,
      attachments: commentAttachmentMap.get(comment.id) ?? [],
      canEdit: comment.authorId !== null && comment.authorId === currentUserId,
      canDelete:
        comment.source === `reporter` ||
        (comment.authorId !== null && comment.authorId === currentUserId),
      reporterName,
      reporterEmail,
      editing: editingCommentId === comment.id,
      users,
      onCancelEdit: () => setEditingCommentId(null),
      onDelete: () => void handleDelete(comment.id),
      onEdit: () => setEditingCommentId(comment.id),
      onSaveEdit: (text, attachmentIds) =>
        handleEditSave(comment, text, attachmentIds),
    }
  }

  // Widget- and agent-filed issues have no creator (`creatorId` is NULL by
  // design), so they read as filed by their origin — the wording every client
  // shares. #EXP-1383: an agent session's issue names the AGENT.
  const creator = issueActor(
    { actorAgentId: issue.creatorAgentId, actorUserId: issue.creatorId },
    agents
  )
  const createdWho =
    creator?.kind === `agent`
      ? creator.name
      : issue.source === `widget`
      ? `Feedback widget`
      : issue.source === `agent`
        ? `Agent`
        : displayUserName(
            issue.creatorId ? userMap.get(issue.creatorId) : undefined,
            issue.creatorId
          )
  const createdTime = relativeTime(issue.createdAt)
  // VAPP-229 (via-app.json): an app's tool filed it = `· via <app>`.
  const viaAppName = useAppName(issue.viaAppId)

  // EXP-422 reverses EXP-327: the rule is bounded by the reading column, so
  // the border and the centered body are ONE element (the detail view mounts
  // this inside its `max-w-4xl` column; desktop-app parity).
  return (
    // EXP-1191: the gutter outside the rule, so the rule, the heading and
    // the composer all run edge to edge of the column's content box.
    <div ref={rootRef} className="mx-auto max-w-4xl px-4 md:px-5">
    <div className="border-t border-border py-3">
      <div className="mb-2 flex items-center justify-between gap-2">
        <div className="text-sm font-medium text-foreground">
          Activity {activityCount > 0 ? `(${activityCount})` : ``}
        </div>
        {/* EXP-468: only when the fold actually hid something (or is turned
            off): the toggle never appears on a timeline that folds to itself.
            Copy shared ×4. */}
        {(hiddenCount > 0 || showAllActivity) && (
          <Button
            variant="text"
            size="inline"
            className="font-medium"
            data-testid="activity-show-all"
            aria-pressed={showAllActivity}
            onClick={() => setShowAllActivity(!showAllActivity)}
          >
            {showAllActivity ? `Show less` : `Show all`}
          </Button>
        )}
      </div>
      {/* EXP-417: the issue's own creation, synthesized rather than stored —
          natives already show it, and it is what makes an otherwise empty
          timeline read as a history instead of a void. Never part of the
          "(N)" count, which stays the count of real activity. */}
      <TimelineRow
        lineAbove={false}
        lineBelow={merged.length > 0}
        marker={
          <LiveDot tone="muted" className="size-1.5" />
        }
        markerSize={6}
        markerTop={7}
      >
        <div className="flex min-h-5 items-center text-xs text-muted-foreground">
          <span className="truncate">
            <span className="font-medium text-foreground">{createdWho}</span>
            {` `}{withViaApp(`created the issue${createdTime ? ` · ${createdTime}` : ``}`, viaAppName)}
          </span>
        </div>
      </TimelineRow>
      {merged.map((item, index) => {
        // The rail spans the history: it never starts above the creation row
        // (drawn first, always) and never runs past the last entry into the
        // composer.
        const lineBelow = index < merged.length - 1
        if (item.kind === `event`) {
          return (
            <EventRow
              key={`e-${item.event.id}`}
              event={item.event}
              userMap={userMap}
              labelMap={labelMap}
              boardMap={boardMap}
              agents={agents}
              lineBelow={lineBelow}
            />
          )
        }
        const comment = item.comment
        return (
          <RegularCommentRow
            key={comment.id}
            {...cardProps(comment)}
            lineBelow={lineBelow}
            replies={(nested.repliesByParent.get(comment.id) ?? []).map(
              cardProps
            )}
            replying={openReplyId === comment.id}
            onReply={() => setReplyingToId(comment.id)}
            onCancelReply={() => setReplyingToId(null)}
            onSubmitReply={(text, attachmentIds) =>
              handleSubmitReply(comment.id, text, attachmentIds)
            }
          />
        )
      })}
      {!hideComposer && (
        // EXP-723: the composer needs more air than a feed row does — the rail
        // stops at the last entry, so a 8px gap read as one more entry.
        <div className="mt-3">
          <CommentComposer
            issueId={issue.id}
            users={users}
            onSubmit={handleSubmit}
            draft={
              // The issues shape carries no `team_id`: the board names it.
              commentTeamId
                ? { target: { kind: `comment`, id: issue.id }, teamId: commentTeamId }
                : undefined
            }
            reporter={
              submission?.reporterEmail
                ? { name: reporterDisplayName(submission.reporterName) }
                : null
            }
          />
        </div>
      )}
    </div>
    </div>
  )
}
