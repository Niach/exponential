import { useSessionRowsLoad } from "@/lib/session-children"
import { useMemo, useState } from "react"
import { isGroupChatRoot } from "@/lib/group-chat"
import { Link, useNavigate, useParams } from "@tanstack/react-router"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import { Button, conceptIcon, GlassSectionHeader, ListRow, LiveDot } from "@exp/ui"
import type { IconConcept } from "@exp/icons"
import { Empty } from "@/components/empty"
import type { NotificationType } from "@exp/db-schema/domain"
import { notificationTypeValues } from "@exp/db-schema/domain"
import type { Issue, Notification, Board, Team } from "@/db/schema"
import { PAGE_END_CLEARANCE } from "@/components/team/mobile-tab-bar"
import { INBOX_NEEDS_YOU, inboxNeedsYou, inboxRowListed, inboxRowTarget, type AppTarget } from "@exp/domain-contract/inbox-route"
import { appTargetLink } from "@/lib/app-target-link"
import { chatTeamSlug } from "@/lib/chat-teams"
import { planPageFor } from "@exp/domain-contract/plan-page"
import { sessionWaitingCard } from "@exp/domain-contract/chat-row-action"
import { trpc } from "@/lib/trpc-client"
import {
  issueCollection,
  notificationCollection,
  boardCollection,
  sessionCollection,
  teamCollection,
} from "@/lib/collections"
import { useSession } from "@/hooks/use-session"
import { useMemberTeams } from "@/components/home/use-member-teams"
import { useCrossTeamNeedsYou, useOpenNeedsYouIn } from "@/hooks/use-needs-you"
import { useDigestMessages } from "@/hooks/use-session-tree"
import { sessionTarget } from "@/lib/session-back"
import type { SessionRow } from "@/lib/session-tree"
import { cn } from "@/lib/utils"
import { compactRelativeTime as relativeTime } from "@/lib/relative-time"

const Bell = conceptIcon(`nav-notifications`)
const ChevronRight = conceptIcon(`ui-chevron-right`)

// EXP-273: derived from the shared registry rather than hand-listed, so the
// inbox can't drift from the other three clients (it had: `issue_mention`
// drawing the same glyph as `issue_comment`, and `issue_created` on a
// comment-plus mark). `notification_type` values map 1:1 onto
// `notification-<kebab>` concepts, so a new enum value fails the build here
// until the registry gains its concept.
const typeIcon = Object.fromEntries(
  notificationTypeValues.map((type) => [
    type,
    conceptIcon(`notification-${type.replace(/_/g, `-`)}` as never),
  ])
) as Record<NotificationType, typeof Bell>


// EXP-862: the wide popover (#FEED-191) runs at the COMPACT density — 28px rows,
// no avatar circle (the bare glyph leads), one line, the title truncating —
// which is `ListRow density="compact"` since EXP-962. The full page keeps the
// two-line reading row with its circle and stamp: its own layout override,
// because a row whose second line is a stamp must hang its glyph from the TOP
// rather than centre it.
const PAGE_READING_ROW = `items-start px-3 py-2`

function RowGlyph({
  icon: Icon,
  compact,
  tone = `text-muted-foreground`,
}: {
  icon: typeof Bell
  compact: boolean
  tone?: string
}) {
  if (compact) {
    return <Icon className={cn(`size-3.5 shrink-0`, tone)} />
  }
  return (
    <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-muted">
      <Icon className={cn(`h-3.5 w-3.5`, tone)} />
    </div>
  )
}

/** #EXP-2974 (inbox-route.json NEEDS YOU FIRST): the newest waiting questions
 *  and plans, each opening where Needs you opens it; never answered here. */
function InboxNeedsYouSection({
  section,
  compact,
  onOpen,
  onViewAll,
}: {
  section: NonNullable<ReturnType<typeof inboxNeedsYou>>
  compact: boolean
  onOpen: (messageId: string) => void
  onViewAll: () => void
}) {
  const { copy, testIds } = INBOX_NEEDS_YOU
  return (
    <div data-testid={testIds.section} className="mb-2 flex flex-col">
      <GlassSectionHeader
        label={copy.title}
        count={section.count}
        trailing={
          <Button variant="ghost" size="xs" className="-my-1 -mr-2 text-muted-foreground" data-testid={testIds.viewAll} onClick={onViewAll}>
            {copy.viewAll}
            <ChevronRight className="size-3.5" />
          </Button>
        }
      />
      {section.rows.map((row) => (
        <ListRow
          key={row.messageId}
          interactive
          density={compact ? `compact` : `list`}
          className={cn(!compact && PAGE_READING_ROW)}
          data-testid={testIds.row}
          onClick={() => onOpen(row.messageId)}
        >
          <RowGlyph icon={conceptIcon(row.icon as IconConcept)} compact={compact} tone="text-yellow-400" />
          {compact ? (
            <>
              <span className="min-w-0 flex-1 truncate text-sm font-medium">{row.title}</span>
              <span className="max-w-[40%] shrink-0 truncate text-xs text-muted-foreground">{row.label}</span>
            </>
          ) : (
            <div className="min-w-0 flex-1">
              <div className="truncate text-xs text-muted-foreground">{row.label}</div>
              <div className="mt-0.5 truncate text-sm font-medium">{row.title}</div>
            </div>
          )}
          <span className="shrink-0 text-xs text-muted-foreground">{row.age}</span>
          <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
        </ListRow>
      ))}
    </div>
  )
}

type IssueGroup = {
  kind: `issue`
  issue: Issue
  board: Board
  teamSlug: string
  items: Notification[]
  unread: number
}

// SLOP-4: a widget reporter's answer (`reporter_reply`) is ISSUE-scoped like
// `issue_comment`, so it groups under its issue above — the helpdesk's
// per-team Support groups are gone with the helpdesk.

// EXP-801: an agent's message (`agent_message`, issue-less, team-scoped) is
// its own entry (EXP-933: one WITH an issue joins that issue's group and
// opens its Results) — one per row, never bundled: each is a distinct thing
// someone's agent said.
//
// #EXP-1456 (inbox-route.json): an issue-less row naming a session (an
// Assistant's decision, a mention, EXP-980's wall) opens that session; one
// without a session only marks read.
type MessageGroup = {
  kind: `message`
  teamId: string | null
  teamName: string | null
  /** Where a click lands, when the row names a run in a synced team. */
  session: { teamSlug: string; sessionId: string } | null
  /** #EXP-1534: an `agent_signed_out` row opens its device's settings. */
  deviceId: string | null
  /** #VAPP-356: an app's own notification opens the app on its screen. */
  app: AppTarget | null
  items: [Notification]
  unread: number
}

type Group = IssueGroup | MessageGroup

// REV-46: the notifications shape syncs every delivered row, so a long-lived
// account can group into thousands of rows — cap + expand like the board's
// issue list instead of mounting them all.
const GROUP_CAP = 100
const GROUP_CHUNK = 200

// Single Linear-style activity stream: one row per issue group, showing the
// latest notification's sentence (titles are already full human sentences —
// no composition, no actor avatar). Rendered as the "Inbox" tab of the Inbox page
// (EXP-186), whose header owns the tab switcher + "Mark all read".
export function InboxView({
  compact = false,
  from,
  teamId,
  onRowOpen,
}: {
  /** Chat 58cb32df (chats.json `shell`): phones filter the stream to the
   *  ONE active team; absent = every team (md+). */
  teamId?: string
  /** #FEED-191: the wide popover's rows: no reading column, no scroller of its
   *  own, no empty-state illustration. */
  compact?: boolean
  /** The `?from=` token every row hands the detail it opens: where the
   *  phones' Back returns (`lib/detail-origin.ts`). */
  from?: string
  /** A row was pressed (the popover closes). */
  onRowOpen?: () => void
}) {
  // The notifications shape is scoped to the current user, NOT to a
  // team — the stream spans all the user's teams (matching the
  // user-wide sidebar unread badge and "Mark all read").
  const { data: notifications } = useLiveQuery((query) =>
    query
      .from({ n: notificationCollection })
      .orderBy(({ n }) => n.createdAt, `desc`)
      // Equal timestamps must not reorder between syncs (EXP-668).
      .orderBy(({ n }) => n.id)
  )
  // Only the issues the notifications actually reference — subscribing to the
  // whole collection re-fired the grouping memo on every issue change in any
  // of the user's teams (REV-48).
  const notifiedIssueIds = useMemo(() => {
    const ids = new Set<string>()
    for (const n of (notifications ?? []) as Notification[]) {
      if (n.issueId) ids.add(n.issueId)
    }
    return [...ids].sort()
  }, [notifications])
  // #EXP-2744: a notification about a child names a row the page may not
  // hold (its thread, its title): those load on demand.
  const notifiedSessionIds = useMemo(
    () => [...new Set(((notifications ?? []) as Notification[]).map((n) => n.sessionId).filter((id): id is string => Boolean(id)))].sort(),
    [notifications]
  )
  useSessionRowsLoad(notifiedSessionIds)
  const { data: issues } = useLiveQuery(
    (query) =>
      notifiedIssueIds.length > 0
        ? query
            .from({ issues: issueCollection })
            .where(({ issues }) => inArray(issues.id, notifiedIssueIds))
        : undefined
  )
  const { data: boards } = useLiveQuery((query) =>
    query.from({ boards: boardCollection })
  )
  const { data: teams } = useLiveQuery((query) =>
    query.from({ teams: teamCollection })
  )

  const issueMap = useMemo(
    () => new Map((issues ?? []).map((i) => [i.id, i as Issue])),
    [issues]
  )
  const boardMap = useMemo(
    () => new Map((boards ?? []).map((p) => [p.id, p as Board])),
    [boards]
  )
  const teamMap = useMemo(
    () => new Map((teams ?? []).map((w) => [w.id, w as Team])),
    [teams]
  )

  const { teamSlug: routeTeamSlug } = useParams({ strict: false }) as { teamSlug?: string }

  // Group notifications by issue (newest first, tracking unread count).
  // Each group links into its OWN team — linking with the current route's
  // slug would dead-end for issues from other teams.
  const groups = useMemo<Group[]>(() => {
    const byIssue = new Map<string, IssueGroup>()
    const messages: MessageGroup[] = []
    for (const n of (notifications ?? []) as Notification[]) {
      if (!n.issueId) {
        if (n.type === `agent_signed_out`) {
          // #EXP-1534: the viewer's own device, in every team's stream.
          const target = inboxRowTarget(n)
          messages.push({
            kind: `message`,
            teamId: null,
            teamName: null,
            session: null,
            deviceId: target.kind === `device` ? target.deviceId : null,
            app: null,
            items: [n],
            unread: n.readAt ? 0 : 1,
          })
          continue
        }
        if (n.type === `agent_message` || n.type === `session_blocked`) {
          // #EXP-1987 (inbox-route.json `listCases`): a row of a team the
          // viewer does not sync (the Assistant's chat in their personal
          // team) lists in every team's inbox and opens from it.
          if (!inboxRowListed({ type: n.type, teamId: n.teamId ?? null, issueId: null }, teamId ?? null, [...teamMap.keys()])) continue
          const team = n.teamId ? teamMap.get(n.teamId) : undefined
          const rowTarget = inboxRowTarget(n)
          messages.push({
            kind: `message`,
            teamId: team?.id ?? null,
            teamName: team?.name ?? null,
            session: (() => {
              const target = inboxRowTarget(n)
              // #EXP-2079 (agent-settings.json `assistant.chatTeams` (7)):
              // on a team-less page (Home) the row opens through the first
              // chat team of its session.
              const slug =
                team?.slug ?? routeTeamSlug ?? (target.kind === `session` ? chatTeamSlug(target.sessionId) : null)
              return target.kind === `session` && slug
                ? { teamSlug: slug, sessionId: target.sessionId }
                : null
            })(),
            deviceId: null,
            app: rowTarget.kind === `app` ? rowTarget : null,
            items: [n],
            unread: n.readAt ? 0 : 1,
          })
        }
        continue
      }
      const issue = issueMap.get(n.issueId)
      if (!issue) continue
      const board = boardMap.get(issue.boardId)
      if (!board) continue
      if (teamId && board.teamId !== teamId) continue
      const slug = teamMap.get(board.teamId)?.slug
      if (!slug) continue
      let g = byIssue.get(n.issueId)
      if (!g) {
        g = {
          kind: `issue`,
          issue,
          board,
          teamSlug: slug,
          items: [],
          unread: 0,
        }
        byIssue.set(n.issueId, g)
      }
      g.items.push(n)
      if (!n.readAt) g.unread += 1
    }
    const all: Group[] = [...byIssue.values(), ...messages]
    return all.sort(
      (a, b) =>
        new Date(b.items[0].createdAt).getTime() -
        new Date(a.items[0].createdAt).getTime()
    )
  }, [notifications, issueMap, boardMap, teamMap, teamId, routeTeamSlug])

  const [visibleCount, setVisibleCount] = useState(GROUP_CAP)
  const visibleGroups =
    groups.length > visibleCount ? groups.slice(0, visibleCount) : groups
  const hiddenCount = groups.length - visibleGroups.length

  // One mutation per group, not one per row (REV-48): the server-side
  // by-issue clear also catches rows the client hasn't synced yet.
  const navigate = useNavigate()
  const { data: auth } = useSession()
  const viewerId = auth?.user?.id ?? null
  // #EXP-1493 (plan-page.json WAYS IN): a session waiting on a plan opens
  // THE plan page (its conversation's digest holds the waiting card).
  const rowSessionIds = useMemo(
    () => [...new Set(groups.flatMap((g) => (g.kind === `message` && g.session ? [g.session.sessionId] : [])))].sort(),
    [groups]
  )
  const { messages: digest } = useDigestMessages({ sessionIds: rowSessionIds })
  // #EXP-1456: the S-3 rule (lib/session-back.ts): the viewer's own agent
  // conversation opens the agent's page, where its question waits in the
  // dock; anything else opens through the session route, which lands a
  // chat's sessions inside their chat.
  const openSession = (session: { teamSlug: string; sessionId: string }) => {
    // waiting-cards.json DEEP LINKS: a session waiting on a question opens
    // at that card (`?card=`, THE pending deep link).
    const questionId = sessionWaitingCard(session.sessionId, digest)
    const search = { ...(from ? { from } : {}), ...(questionId ? { card: questionId } : {}) }
    const planId = planPageFor(
      session.sessionId,
      digest.map((message) => ({
        ...message,
        authorSessionId: message.authorSessionId ?? null,
        createdAt: new Date(message.createdAt).getTime(),
      }))
    )
    if (planId) {
      void navigate({
        to: `/t/$teamSlug/sessions/$sessionId/plan/$messageId`,
        params: { ...session, messageId: planId },
      })
      return
    }
    const target = sessionTarget(
      session.sessionId,
      (id) => sessionCollection.get(id) as SessionRow | undefined,
      viewerId,
      isGroupChatRoot
    )
    if (target.to === `agent`) {
      void navigate({
        to: `/t/$teamSlug/agents/$agentId`,
        params: { teamSlug: session.teamSlug, agentId: target.agentId },
        search,
      })
      return
    }
    void navigate({ to: `/t/$teamSlug/sessions/$sessionId`, params: session, search })
  }
  // #EXP-2974: THE Needs you list's own rows (never a second read of a card).
  const memberTeams = useMemberTeams(viewerId)
  const waiting = useCrossTeamNeedsYou(memberTeams.teamIds, viewerId)
  const needsYouSection = useMemo(() => inboxNeedsYou(waiting.rows, teamId ?? null), [waiting.rows, teamId])
  const openNeedsYou = useOpenNeedsYouIn(viewerId)
  const openWaiting = (messageId: string) => {
    const row = waiting.rows.find((entry) => entry.messageId === messageId)
    const slug = (row?.teamId ? memberTeams.byId.get(row.teamId)?.slug : undefined) ?? routeTeamSlug ?? memberTeams.teams[0]?.slug
    if (!row || !slug) return
    onRowOpen?.()
    openNeedsYou(row, slug)
  }
  const markGroupRead = async (g: Group) => {
    if (g.unread === 0) return
    if (g.kind === `issue`) {
      await trpc.notifications.markReadByIssue.mutate({ issueId: g.issue.id })
      return
    }
    await Promise.all(
      g.items
        .filter((n) => !n.readAt)
        .map((n) => trpc.notifications.markRead.mutate({ id: n.id }))
    )
  }

  return (
    // EXP-771: the SCROLLER is full width, the reading column lives inside it
    // — so the scrollbar rides the panel's right edge instead of appearing
    // mid-page beside a centred list (the actions.tsx pattern). The Inbox /
    // My Issues segmented control is a shrink-0 sibling ABOVE this view (the
    // route owns it), so it stays put while this list scrolls.
    <div className={compact ? undefined : `h-full overflow-y-auto`}>
      <div
        className={cn(
          `flex w-full flex-col gap-0`,
          !compact && `mx-auto max-w-3xl px-4 py-4`,
          !compact && PAGE_END_CLEARANCE
        )}
      >
        {needsYouSection && (
          <InboxNeedsYouSection
            section={needsYouSection}
            compact={compact}
            onOpen={openWaiting}
            onViewAll={() => {
              onRowOpen?.()
              void navigate({ to: `/needs-you` })
            }}
          />
        )}
        {needsYouSection && groups.length > 0 && (
          <div data-testid={INBOX_NEEDS_YOU.testIds.updates}>
            <GlassSectionHeader label={INBOX_NEEDS_YOU.copy.updates} />
          </div>
        )}
        {groups.length === 0 && needsYouSection ? null : groups.length === 0 ? (
          // EXP-851: the sidebar slot has no room for the disc — the list size.
          <Empty id="inbox" size={compact ? `list` : undefined} />
        ) : (
          visibleGroups.map((g) => {
            const latest = g.items[0]
            if (g.kind === `message`) {
              const MessageIcon = typeIcon[latest.type] ?? Bell
              return (
                <ListRow
                  key={`message:${latest.id}`}
                  interactive
                  density={compact ? `compact` : `list`}
                  className={cn(
                    !compact && PAGE_READING_ROW,
                    g.unread === 0 && `opacity-60`
                  )}
                  data-testid={`inbox-row-${latest.type}`}
                  onClick={() => {
                    void markGroupRead(g)
                    onRowOpen?.()
                    if (g.session) openSession(g.session)
                    const appLink = g.app ? appTargetLink(g.app) : null
                    if (appLink) void navigate(appLink)
                    const slug = routeTeamSlug ?? teams?.[0]?.slug
                    if (g.deviceId && slug) {
                      void navigate({
                        to: `/t/$teamSlug/devices`,
                        params: { teamSlug: slug },
                        search: { device: g.deviceId },
                      })
                    }
                  }}
                >
                  <RowGlyph icon={MessageIcon} compact={compact} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span
                        className={cn(
                          `truncate text-sm`,
                          g.unread > 0 && `font-medium`
                        )}
                      >
                        {latest.title}
                      </span>
                      {g.teamName != null && teamMap.size > 1 && (
                        <span className="truncate text-xs text-muted-foreground">
                          {g.teamName}
                        </span>
                      )}
                      <span
                        className={cn(
                          `ml-auto shrink-0 text-right text-xs text-muted-foreground`,
                          !compact && `w-16`
                        )}
                      >
                        {relativeTime(latest.createdAt)}
                      </span>
                      <span className="w-2 shrink-0" aria-hidden>
                        {g.unread > 0 && (
                          <LiveDot tone="unread" className="block" />
                        )}
                      </span>
                    </div>
                    {!compact && latest.body && (
                      <div className="mt-0.5 truncate text-xs text-muted-foreground">
                        {latest.body}
                      </div>
                    )}
                  </div>
                </ListRow>
              )
            }
            const Icon = typeIcon[latest.type] ?? Bell
            const issueRowBody = (
              <>
                <RowGlyph icon={Icon} compact={compact} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="shrink-0 font-mono text-xs text-muted-foreground">
                      {g.issue.identifier}
                    </span>
                    <span
                      className={cn(
                        `truncate text-sm`,
                        g.unread > 0 && `font-medium`
                      )}
                    >
                      {g.issue.title}
                    </span>
                    <span
                      className={cn(
                        `ml-auto shrink-0 text-right text-xs text-muted-foreground`,
                        !compact && `w-16`
                      )}
                    >
                      {relativeTime(latest.createdAt)}
                    </span>
                    <span className="w-2 shrink-0" aria-hidden>
                      {g.unread > 0 && (
                        <LiveDot tone="unread" className="block" />
                      )}
                    </span>
                  </div>
                  {!compact && (
                    <div className="mt-0.5 truncate text-xs text-muted-foreground">
                      {latest.title}
                    </div>
                  )}
                </div>
              </>
            )
            return (
              <ListRow
                key={g.issue.id}
                asChild
                interactive
                density={compact ? `compact` : `list`}
                className={cn(
                  !compact && PAGE_READING_ROW,
                  g.unread === 0 && `opacity-60`
                )}
                data-testid={`inbox-row-${g.issue.identifier}`}
              >
                <Link
                  to="/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier"
                  params={{
                    teamSlug: g.teamSlug,
                    boardSlug: g.board.slug,
                    issueIdentifier: g.issue.identifier,
                  }}
                  search={from ? { from } : {}}
                  onClick={() => {
                    void markGroupRead(g)
                    onRowOpen?.()
                  }}
                >
                  {issueRowBody}
                </Link>
              </ListRow>
            )
          })
        )}
        {hiddenCount > 0 && (
          <Button
            variant="ghost"
            size="sm"
            className="w-full text-xs text-muted-foreground"
            onClick={() => setVisibleCount((c) => c + GROUP_CHUNK)}
          >
            Show {Math.min(GROUP_CHUNK, hiddenCount)} more ({hiddenCount}{` `}
            hidden)
          </Button>
        )}
      </div>
    </div>
  )
}
