import { chatSessionNames } from "@exp/domain-contract/ask-dock"
import { waitingTarget } from "@exp/domain-contract/waiting-cards"
import { chatMarks, type ChatLead } from "@exp/domain-contract/chats"
import {
  SESSION_SCREEN_COPY,
  SESSION_SCREEN_DETAILS_COPY,
  sessionDetailsRows,
  sessionScreen,
  sessionScreenMenuLabel,
  sessionScreenKind,
  sessionScreenStatus,
  sessionScreenWaiting,
  sessionScreenSubtitle,
  sessionScreenTone,
  type SessionScreenOpen,
  type SessionScreenTab,
} from "@exp/domain-contract/session-screen"
import { useCallback, useEffect, useMemo, useRef, useState, type ComponentProps, type ReactNode } from "react"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import { useNavigate } from "@tanstack/react-router"
import {
  FAB_CLEARANCE_CLASS,
  CardHighlightContext,
  ChatLeadDisc,
  ChatMarks,
  Menu,
  MenuGestureHost,
  SkeletonRows,
  chatLeadPrState,
  useIsMobile,
  type MenuEntry,
  type MenuSessionProps,
  PlanPage,
} from "@exp/ui"
import type { Issue, User } from "@/db/schema"
import { IssueChip as IssueRefChip } from "@/components/issue-chip"
import { IssueRefOutlet, useIssueRefs } from "@/components/issue-ref-provider"
import { useSuggestionActions } from "@/hooks/use-suggestion-actions"
import { IssueDetailView } from "@/components/issue-detail-view"
import { statusColorClass } from "@/components/issue-properties/status-dropdown"
import { PullRequestReview } from "@/components/pull-request-review"
import { ChatGuideMerge, chatGuidePullRequest } from "@/components/chat/chat-guide"
import { useResultsTab } from "@/hooks/use-results-tab"
import { useAnswerMessage } from "@/hooks/use-answer-message"
import { renderChatText } from "@/components/chat/chat-markdown"
import { ChatScreenHeaderMenu, useChatTabMenu } from "@/components/chat/chat-tab-menu"
import { useChatActions } from "@/components/chat/chat-menu"
import { CHAT_HEADER_TONE_CLASS, HEADER_DISC_CLASS } from "@/components/chat/chat-header"
import { SessionScreenFrame } from "@/components/chat/session-screen-frame"
import { FindInChatBar, FindInChatContext, FindInChatHeader, useFindInChat, useFindInChatShortcut } from "@/components/chat/find-in-chat"
import {
  SESSION_ISSUE_MENU,
  SessionDetailsBody,
  SessionIssuesTab,
  SessionResultsTab,
  SessionSessionsTab,
  useSessionTreeRows,
  type SessionIssueEntry,
} from "@/components/chat/session-screen-bodies"
import { useDeviceGlyphs } from "@/hooks/use-device-glyphs"
import { SandboxSessionChip } from "@/components/devices/device-sandbox"
import { DeepLinkContext, useDeepLinkDriver, useDeepLinkHost } from "@/hooks/use-deep-link"
import { InPlaceSession } from "@/components/chat/session-body"
import { CallSessionBody, useCallView } from "@/components/chat/call-session-view"
import { useSessionNav } from "@/hooks/use-session-nav"
import type { ChatSearch } from "@/lib/session-screen-search"
import { useMarkRead, useNewestAgentMessageAt } from "@/hooks/use-mark-read"
import type { MessagePage } from "@/hooks/use-session-tree"
import { useBoardsForTeams, useTeamsUsers } from "@/hooks/use-team-data"
import { useSessionChatTeams, useSessionOwnDevices } from "@/hooks/use-chat-teams"
import { syncedIssueTeamId } from "@/lib/chat-teams"
import { ChatTeamsScope } from "@/components/chat/chat-teams-scope"
import { useSession } from "@/hooks/use-session"
import { useTeamPermissions } from "@/hooks/use-team-permissions"
import { useStatusesForTeams } from "@/hooks/use-team-statuses"
import type { Team } from "@/db/schema"
import { issueCollection } from "@/lib/collections"
import {
  type PullRequestRow,
  type SessionRow,
  type SessionChatView,
  messageTimes,
  sessionWaitingOf,
} from "@/lib/session-tree"
import type { SessionChatRow } from "@exp/domain-contract/session-tree"
import { PLAN_PAGE_COPY, planTabTarget } from "@exp/domain-contract/plan-page"

// #EXP-1732 (fixtures/session-screen.json): THE session screen for a chat
// (a root session), a team agent's conversation and the Assistant's. The
// frame (`session-screen-frame.tsx`) draws the header (the lead avatar,
// the title over ONE subtitle line, the merge pill, THE `…`) and
// THE genUI Tabs of `sessionScreen().tabs` (Chat · Issues · Sessions
// · Results with their counts); this host builds the bodies:
//
//   chat       the ROOT's own session view (`InPlaceSession`: its raw
//              work + traces, its cards inline, THE Dock, THE composer),
//              for every kind
//   issues     the tree's issues (nested indented), led by the `+`; a row
//              opens that issue IN PLACE (`open=issue&issue=`)
//   sessions   THE tree rows of every session under the root; a row opens
//              that session IN PLACE (`open=session&session=`)
//   results    results-tab.json's body
//   settings   the `…`'s Agent settings (agents, the Assistant): the agent
//              settings body as the opened item (#FEED-239: no gear)
//
// Wide (≥ 768px) = the beside rule (the chat pane : the tab pane); phones =
// one pane. The chat route (`/t/$teamSlug/sessions/$sessionId`) and an
// agent's (`/t/$teamSlug/agents/$agentId`) both render it; the route owns
// the search and how it navigates.

/** waiting-cards.json DEEP LINKS: how long a link waits for a cold load's
 *  messages to sync before its card counts as missing. */
const DEEP_LINK_SYNC_GRACE_MS = 4_000

export { validateChatSearch, type ChatSearch } from "@/lib/session-screen-search"

/** #EXP-1834: THE link menu's rows for the `…`'s `linkIssue` submenu. */
export interface ChatScreenLinkMenu {
  rows: MenuEntry[]
  closeRef: { current: () => void }
}

/** #EXP-1732: an agent's (or the Assistant's) header parts and settings,
 *  the route's. */
export interface ChatScreenAgent {
  name: string
  assistant: boolean
  /** The agent's disc (the Assistant: THE brand mark). */
  avatar: ReactNode
  /** The agent's first enabled trigger's `triggerSummary`, else null. */
  trigger: string | null
  /** Before the `…` (the call button). */
  trailing?: ReactNode
  /** THE session screen menu (the `…`); its settings entry opens the
   *  settings item here (`onSettings`). */
  menu: (
    className: string,
    onSettings: () => void,
    link?: ChatScreenLinkMenu,
    onFind?: () => void,
    /** #EXP-2295: the session details entry opens the details page here. */
    onDetails?: () => void
  ) => ReactNode
  /** Over the body (the voice call card). */
  overlay?: ReactNode
  /** The settings item's body: the agent settings page body. */
  settings: ReactNode
}

/** #EXP-2079 (agent-settings.json `assistant.chatTeams`): THE session screen
 *  under its chat's own scope: every `#` ref, `@` member and link of the
 *  chat reads the chat teams (the Assistant's conversation: its turn's). */
export function ChatScreen(props: ComponentProps<typeof ChatScreenBody>) {
  const chatTeams = useSessionChatTeams(props.root)
  return (
    <ChatTeamsScope chatTeams={chatTeams}>
      <ChatScreenBody {...props} />
    </ChatTeamsScope>
  )
}

function ChatScreenBody({
  team,
  teamSlug,
  view,
  root,
  rows,
  titles,
  pullRequests,
  messagePage,
  search,
  onNavigate,
  agent,
  tab = false,
}: {
  /** #EXP-2109: the phones' Assistant TAB (no back control of its own). */
  tab?: boolean
  /** The route's search (the chat's or the agent chat's). */
  search: ChatSearch
  /** Navigate the SAME screen to `next` (replace = no history entry). */
  onNavigate: (next: ChatSearch, options?: { replace?: boolean }) => void
  /** An agent conversation's header parts + settings; absent = a chat. */
  agent?: ChatScreenAgent
  team: Team
  teamSlug: string
  view: SessionChatView
  root: SessionRow
  /** Every session of the tree (the Sessions tab, the counts). */
  rows: SessionRow[]
  /** EXP-1341: every tree session's `sessionTitle` (the rows' names). */
  titles: ReadonlyMap<string, string>
  pullRequests: PullRequestRow[]
  /** #EXP-1380: the loaded newest messages (Load earlier pages more). */
  messagePage: MessagePage
}) {
  const navigate = useNavigate()
  const isMobile = useIsMobile()
  const deviceGlyph = useDeviceGlyphs()
  const permissions = useTeamPermissions(team)
  // #EXP-2079: the people, boards and statuses of the CHAT TEAMS (one team
  // for every chat of a synced team; a linked issue reads its OWN team's).
  const chatTeams = useSessionChatTeams(root)
  const { users } = useTeamsUsers(chatTeams.teamIds)
  const { boards } = useBoardsForTeams(chatTeams.teamIds)
  const statusesOf = useStatusesForTeams(chatTeams.teamIds)
  const { data: auth } = useSession()
  const ownDevices = useSessionOwnDevices(root, auth?.user?.id)

  const issueTabs = view.tabs.filter(
    (tab): tab is Extract<SessionChatView[`tabs`][number], { kind: `issue` }> =>
      tab.kind === `issue`
  )
  // EXP-1334: every linked issue, the top-level ones AND their folded
  // sub-issues (a nested one opens in place too).
  const issueIds = issueTabs.flatMap((tab) => [
    tab.issueId,
    ...tab.nested.map((nested) => nested.issueId),
  ])
  const { data: issueRows } = useLiveQuery(
    (query) =>
      issueIds.length > 0
        ? query.from({ issues: issueCollection }).where(({ issues }) => inArray(issues.id, issueIds))
        : undefined
  )
  const issuesById = useMemo(
    () => new Map(((issueRows ?? []) as Issue[]).map((issue) => [issue.id, issue])),
    [issueRows]
  )
  const guidePr = useMemo(() => chatGuidePullRequest(pullRequests), [pullRequests])

  const rowsById = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows])
  const focused = view.focusId ? (rowsById.get(view.focusId) ?? null) : null
  // EXP-1323: opening the chat marks its root read (again whenever a newer
  // agent reply lands anywhere in the tree while it is open); an opened
  // session marks itself (`session-body.tsx`).
  const treeIds = useMemo(() => rows.map((row) => row.id), [rows])
  useMarkRead(root.id, useNewestAgentMessageAt(treeIds))
  // #EXP-1662 (plan-page.json): the chat's plans; a plan row opens one.
  const planRows = useMemo(
    () => view.rows.filter((row): row is Extract<SessionChatRow, { type: `plan` }> => row.type === `plan`),
    [view.rows]
  )

  // RESULTS TAB (results-tab.json): every result of the tree.
  const results = useResultsTab(team.id, root.id)
  const sessionRows = useSessionTreeRows(rows, titles, root.id)

  // ── THE screen (session-screen.json) ──────────────────────────────────────
  const openIssueId =
    search.open === `issue` && search.issue && issueIds.includes(search.issue) ? search.issue : null
  // #EXP-1732: the root's own work IS the Chat tab; `open=session` naming
  // the root is just that.
  const openSessionRow = search.open === `session` && focused && focused.id !== root.id ? focused : null
  // #EXP-1943: an opened CALL session = THE call view (null otherwise).
  const openCall = useCallView(openSessionRow, agent?.name ?? view.title)
  // waiting-cards.json DEEP LINKS / plan-page.json: a plan link waits for
  // its plan's message (paging older ones in) before it draws a plan;
  // only once it is missing does the tab's own target stand in.
  const requestedPlan = search.open === `plan` ? (search.plan ?? null) : null
  const [missingPlan, setMissingPlan] = useState<string | null>(null)
  const planLoaded = requestedPlan !== null && planRows.some((row) => row.id === requestedPlan)
  const planPending = requestedPlan !== null && !planLoaded && missingPlan !== requestedPlan
  const planTakenAt = useMemo(() => Date.now(), [requestedPlan])
  const planRowsRef = useRef(planRows)
  planRowsRef.current = planRows
  const planPageRef = useRef(messagePage)
  planPageRef.current = messagePage
  useDeepLinkDriver(
    planPending && requestedPlan ? { key: requestedPlan, takenAt: planTakenAt } : null,
    () => {
      const found = planRowsRef.current.some((row) => row.id === requestedPlan)
      const page = planPageRef.current
      return { found, laidOut: found, centred: found, paging: !page.ready, more: page.more, mark: page.loaded }
    },
    {
      page: () => planPageRef.current.loadMore(),
      scroll: () => {},
      ring: () => {},
      missing: () => setMissingPlan(requestedPlan),
    }
  )
  const openPlan =
    search.open === `plan` && !planPending
      ? (planRows.find((row) => row.id === search.plan) ??
        planRows.find((row) => row.id === planTabTarget(planRows, null)) ??
        null)
      : null
  const requestedOpen: SessionScreenOpen | null = openIssueId
    ? `issue`
    : openSessionRow
      ? `session`
      : openPlan || planPending
        ? `plan`
        : search.open === `settings` && agent
          ? `settings`
          : search.open === `details`
            ? `details`
            : null
  const kind = sessionScreenKind({ agentId: agent ? root.agentId : null, appId: null, assistant: agent?.assistant ?? false })
  const screen = sessionScreen({
    kind,
    wide: !isMobile,
    requested: search.tab ?? null,
    open: requestedOpen,
    counts: { issues: issueIds.length, sessions: sessionRows.length, results: results.results.length },
  })

  // S-3: the back stack rides along every move; an xref pushes it.
  const keepBack = search.back ? { back: search.back } : {}
  const pickTab = (tab: SessionScreenTab) => onNavigate({ tab, ...keepBack }, { replace: true })
  /** An item opens over the tab (a pushed history entry: Back returns). */
  const openItem = (next: ChatSearch) => onNavigate({ tab: screen.active, ...next, ...keepBack })
  /** The opened item's `‹`: back to the tab it came from. */
  const closeItem = () => onNavigate({ tab: screen.active, ...keepBack }, { replace: true })
  // session-screen.json ACTIVE FOLLOWS THE OPENED ITEM: `sessionScreen`
  // makes Sessions (Issues) active while a session (an issue) is open.
  const openSession = (sessionId: string) => openItem({ open: `session`, session: sessionId })
  const openIssue = (issueId: string) => openItem({ open: `issue`, issue: issueId })
  /** S-3: the session on show (an xref pushes it; `‹` pops back to it). */
  const nav = useSessionNav({
    teamSlug,
    here: openSessionRow?.id ?? root.id,
    back: search.back,
  })
  /** #EXP-1464 (chat-row-action.json `open`): a conversation row's session
   *  of THIS tree opens in place; anything else (a chat the agent started)
   *  on its own route. */
  const openRowSession = (sessionId: string) =>
    sessionId !== root.id && rowsById.has(sessionId) ? openSession(sessionId) : nav.open(sessionId)

  // S-3: an issue's status resolves through the team's statuses (statusId
  // first); an issue row that has not synced draws NO glyph, never Backlog.
  const issueStatus = (issue: Issue | undefined) => {
    if (!issue) return null
    const status = statusesOf(syncedIssueTeamId(issue) ?? ``).resolve(issue)
    return {
      icon: status.icon,
      colorClass: statusColorClass(status),
      colorHex: status.builtinKey ? undefined : status.colorHex,
    }
  }
  const issueEntries: SessionIssueEntry[] = issueTabs.flatMap((entry) =>
    [{ issueId: entry.issueId, identifier: entry.identifier, nested: false }, ...entry.nested.map((n) => ({ ...n, nested: true }))].map(
      (ref) => {
        const issue = issuesById.get(ref.issueId)
        return {
          issueId: ref.issueId,
          identifier: ref.identifier,
          title: issue?.title ?? null,
          status: issueStatus(issue),
          nested: ref.nested,
        }
      }
    )
  )

  // waiting-cards.json DEEP LINKS (#EXP-1562 / #FEED-191): `?card=`, a
  // waiting chip, a Needs you row = ONE pending deep link. This screen
  // finds the card's message first (paging older messages in, one page at
  // a time), opens the session that draws it (the root's: the Chat tab; a
  // child's: in place), then hands the link to that session's view
  // (`DeepLinkContext`), which scrolls it to the centre once laid out and
  // rings it (`hooks/use-deep-link.ts`).
  const deepLinkHost = useDeepLinkHost()
  const [seeking, setSeeking] = useState<{ id: string; takenAt: number; nonce: number; push: boolean } | null>(null)
  const seekNonce = useRef(0)
  const seek = (id: string, push: boolean) => {
    deepLinkHost.drop()
    setSeeking({ id, takenAt: Date.now(), nonce: ++seekNonce.current, push })
  }
  // `?card=` stays in the URL until the card is found (or missing): a
  // remount on the way (the first render mounts twice) seeks it again.
  useEffect(() => {
    if (!search.card) return
    seek(search.card, false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [search.card])
  const searchRef = useRef(search)
  searchRef.current = search
  const dropCardParam = () => {
    const { card, ...rest } = searchRef.current
    if (card) onNavigate(rest, { replace: true })
  }
  const viewRowsRef = useRef(view.rows)
  viewRowsRef.current = view.rows
  const messagePageRef = useRef(messagePage)
  messagePageRef.current = messagePage
  /** The card's message is loaded: open the session that draws it. */
  const handOff = (link: { id: string; takenAt: number; push: boolean }) => {
    setSeeking(null)
    // #EXP-2293 (waiting-cards.json): a WAITING card is the band's: the Chat
    // tab with it the front decision card, unfolded.
    if (bandAsks.some((ask) => ask.id === link.id)) {
      bringToFront(link.id)
      if (isMobile && screen.layout !== `chat`) onNavigate({ tab: `chat`, ...keepBack }, link.push ? undefined : { replace: true })
      else dropCardParam()
      return
    }
    const row = view.rows.find((entry) => entry.id === link.id) as { sessionId?: string } | undefined
    const owner = row?.sessionId && rowsById.has(row.sessionId) ? row.sessionId : root.id
    const navigateOptions = link.push ? undefined : { replace: true }
    if (owner !== root.id) {
      if (openSessionRow?.id !== owner) onNavigate({ tab: screen.active, open: `session`, session: owner, ...keepBack }, navigateOptions)
      else dropCardParam()
    } else if (screen.layout !== `chat`) onNavigate({ tab: `chat`, ...keepBack }, navigateOptions)
    else dropCardParam()
    deepLinkHost.take(link.id, owner, link.takenAt)
  }
  useDeepLinkDriver(
    seeking ? { key: seeking.nonce, takenAt: seeking.takenAt } : null,
    () => {
      const found = seeking ? viewRowsRef.current.some((row) => row.id === seeking.id) : false
      const page = messagePageRef.current
      // A cold load (a fresh `?card=`) reads an empty page before the
      // messages sync: a young link waits for them before it is missing.
      const syncing = !found && !page.more && seeking !== null && Date.now() - seeking.takenAt < DEEP_LINK_SYNC_GRACE_MS
      // Finding the message is this screen's half: the session's view
      // waits for the layout and centres it.
      return { found, laidOut: found, centred: found, paging: !page.ready || syncing, more: page.more, mark: page.loaded }
    },
    {
      page: () => messagePageRef.current.loadMore(),
      scroll: () => {},
      ring: () => {
        if (seeking) handOff(seeking)
      },
      missing: () => {
        setSeeking(null)
        dropCardParam()
      },
    }
  )

  // #EXP-2293 (decision-card.json): every waiting plan and question of the
  // TREE is THE band's over the root's composer (the header chips are gone).
  // A pick: a plan opens the plan page; a question becomes the band's front
  // decision card, unfolded.
  const waitingAsks = useMemo(
    () =>
      view.rows.flatMap((row) =>
        (row.type === `plan` && row.decision === null) || (row.type === `question` && !row.answered)
          ? [{ id: row.id, kind: row.type, sessionId: row.sessionId }]
          : []
      ),
    [view.rows]
  )
  const bandAsks = useMemo(
    () =>
      view.rows.filter(
        (row): row is Extract<SessionChatRow, { type: `plan` | `question` }> =>
          (row.type === `plan` && row.decision === null) || (row.type === `question` && !row.answered && !row.dismissed)
      ),
    [view.rows]
  )
  const askTimes = useMemo(() => messageTimes(messagePage.rows), [messagePage.rows])
  const [frontRequest, setFrontRequest] = useState<{ id: string; nonce: number } | null>(null)
  const bringToFront = (id: string) => setFrontRequest((prev) => ({ id, nonce: (prev?.nonce ?? 0) + 1 }))
  const selectWaiting = (id: string) => {
    const card = waitingAsks.find((entry) => entry.id === id)
    if (!card) return
    const target = waitingTarget(card, root.id)
    if (target.open === `plan`) {
      openItem({ open: `plan`, plan: id })
      return
    }
    bringToFront(id)
    if (isMobile && screen.layout !== `chat`) pickTab(`chat`)
    else if (screen.open !== null) closeItem()
  }

  // EXP-1323 / #EXP-1545: the Chat tab's suggested tasks (Start, Start all,
  // Do it here, Start on… / with…, File, Dismiss), a Live child's Queue in
  // THE Dock, a filed suggestion's issue chip.
  const agentFor = useCallback(
    (sessionId: string) => rowsById.get(sessionId)?.cli ?? root.cli,
    [rowsById, root.cli]
  )
  const suggestions = useSuggestionActions({ teamId: team.id, enabled: permissions.isMember, agentFor, ownDevices })
  const sessionName = useMemo(() => chatSessionNames(view.tabs), [view.tabs])
  const dockChildren = useMemo(
    () =>
      rows
        .filter((row) => row.id !== root.id)
        .map((row) => ({ session: row, name: sessionName(row.id) ?? row.title ?? `` })),
    [rows, root.id, sessionName]
  )
  const treeIssues = useMemo(
    () => [...issuesById.values()].map((issue) => ({ id: issue.id, identifier: issue.identifier, title: issue.title })),
    [issuesById]
  )

  const firstIssue = issueTabs[0] ? issuesById.get(issueTabs[0].issueId) : undefined
  // #EXP-2079 (`assistant.chatTeams` (5)): New issue files into the chat's
  // first issue's board, else the first chat team with a board (that team's
  // flow picks the board); no such team = the page's team (its no-board copy).
  const newIssueTeamId = syncedIssueTeamId(firstIssue) ?? boards[0]?.teamId
  const newIssueTeamSlug = chatTeams.teams.find((row) => row.id === newIssueTeamId)?.slug ?? teamSlug
  const menu = useChatTabMenu({
    rootId: root.id,
    teamSlug: newIssueTeamSlug,
    issueIds,
    newIssueBoardId: firstIssue?.boardId,
    canEdit: permissions.isMember,
  })

  // ── The bodies ─────────────────────────────────────────────────────────────
  // #EXP-1732 (the owner's correction): the Chat tab IS the ROOT's own
  // session view (its raw work + trace rows, its cards inline, THE Dock,
  // THE composer) for every kind; descendants are Sessions rows.
  // #EDE-129 (find-in-chat.json): the `…`'s Search in chat and Ctrl/Cmd+F
  // while the chat shows (an item over it on a phone: not).
  const find = useFindInChat(root.id)
  // #EDE-99: an opened child keeps its own find (a global search pick of a
  // hit said in it opens it with find on the query).
  const itemFind = useFindInChat(openSessionRow?.id ?? ``)
  const chatShown = screen.layout === `beside` || screen.layout === `chat`
  useFindInChatShortcut(find, chatShown)
  const closeFind = find.close
  useEffect(() => {
    if (!chatShown) closeFind()
  }, [chatShown, closeFind])
  const chat = (
    <FindInChatContext.Provider value={find}>
    <InPlaceSession
      key={root.id}
      row={root}
      floating={isMobile}
      origin={view.origin}
      onOpenXref={openRowSession}
      surface={root.agentId ? `agent` : `session`}
      chat={{
        tree: rows,
        issues: treeIssues,
        dockChildren,
        suggestions,
        renderIssueRef: renderFiledIssue,
        bandAsks,
        frontRequest,
        askTimes,
      }}
    />
    </FindInChatContext.Provider>
  )

  /** An approval waits for this PR's changes to be seen: the review pane. */
  const lookAt = (id: string) =>
    onNavigate({ tab: `results`, section: `all`, ...(id === guidePr?.id ? {} : { pr: id }), ...keepBack }, { replace: true })

  // Results is disabled without results, and an agent has none: the review
  // pane then stands over the tab that is up.
  const looked =
    search.tab === `results` && search.section === `all` && screen.active !== `results` && screen.open === null
      ? (search.pr ?? guidePr?.id ?? null)
      : null

  let pane: ReactNode = null
  if (looked) {
    pane = (
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain" data-testid="chat-review-scroll">
        <div className={`mx-auto w-full max-w-3xl px-4 pt-6 pb-10 md:px-5 ${FAB_CLEARANCE_CLASS}`}>
          <PullRequestReview
            key={looked}
            pullRequestId={looked}
            backLabel={SESSION_SCREEN_COPY.tabs[screen.active]}
            selected={search.file ?? null}
            onSelect={(file) => onNavigate({ tab: `results`, section: `all`, pr: looked, file, ...keepBack }, { replace: true })}
            onBack={() => pickTab(screen.active)}
          />
        </div>
      </div>
    )
  } else if (screen.active === `issues`) {
    pane = (
      <SessionIssuesTab issues={issueEntries} activeId={openIssueId} onOpen={openIssue} />
    )
  } else if (screen.active === `sessions`) {
    pane = <SessionSessionsTab rows={sessionRows} activeId={openSessionRow?.id ?? null} onOpen={openSession} />
  } else if (screen.active === `results`) {
    pane = (
      <SessionResultsTab
        teamId={team.id}
        teamSlug={teamSlug}
        results={results}
        pullRequest={guidePr}
        canMerge={permissions.isMember}
        review={search.section === `all`}
        reviewPr={search.pr ?? null}
        file={search.file ?? null}
        onReview={(open, file) =>
          onNavigate(
            {
              tab: `results`,
              ...(open ? { section: `all` as const, ...(search.pr ? { pr: search.pr } : {}) } : {}),
              ...(open && file ? { file } : {}),
              ...keepBack,
            },
            { replace: true }
          )
        }
        onLook={lookAt}
      />
    )
  }

  let item: ReactNode = null
  /** Phones: the pushed item page's title. */
  let itemTitle = ``
  let itemSubtitle: string | null = null
  if (screen.open === `session` && openSessionRow && openCall) {
    // #EXP-1943: a call session opens THE call view.
    itemTitle = openCall.view.title
    itemSubtitle = openCall.view.subtitle
    item = (
      <CallSessionBody
        key={openSessionRow.id}
        view={openCall.view}
        messageTimes={openCall.times}
        agentId={root.agentId ?? null}
        agentName={agent?.name ?? view.title}
        heading={!isMobile}
        // #EXP-2076: a block's action posts into the call session, like any
        // opened session view (an ended one's surfaces are inert).
        actionTarget={openSessionRow.status === `ended` ? null : { teamId: team.id, sessionId: openSessionRow.id }}
      />
    )
  } else if (screen.open === `session` && openSessionRow) {
    itemTitle = titles.get(openSessionRow.id) ?? ``
    item = (
      <FindInChatContext.Provider value={itemFind}>
        <InPlaceSession
          key={openSessionRow.id}
          row={openSessionRow}
          floating={isMobile}
          origin={view.origin}
          onOpenXref={nav.open}
        />
      </FindInChatContext.Provider>
    )
  } else if (screen.open === `plan` && planPending) {
    itemTitle = PLAN_PAGE_COPY.title
    item = (
      <div className="p-6" data-testid="plan-page-pending">
        <SkeletonRows />
      </div>
    )
  } else if (screen.open === `plan` && openPlan) {
    itemTitle = PLAN_PAGE_COPY.title
    item = (
      <ChatPlanBody
        row={openPlan}
        mobile={isMobile}
        canDecide={permissions.isMember}
        // plan-page.json: a decision taken on the plan returns to where it
        // was opened from, where the agent works on.
        onDecided={closeItem}
      />
    )
  } else if (screen.open === `issue` && openIssueId) {
    const issue = issuesById.get(openIssueId)
    const board = issue ? boards.find((row) => row.id === issue.boardId) : undefined
    itemTitle = issue?.identifier ?? ``
    item =
      issue && board ? (
        <div className="min-h-0 flex-1">
          <IssueDetailView
            key={issue.id}
            issue={issue}
            users={users as User[]}
            board={board}
            // An issue opens in its OWN team (#EXP-2079 (6)).
            teamSlug={chatTeams.teams.find((row) => row.id === board.teamId)?.slug ?? teamSlug}
            teamId={board.teamId}
            readOnly={!permissions.canMutateIssue(issue)}
            embedded
          />
        </div>
      ) : (
        <div className="p-6">
          <SkeletonRows />
        </div>
      )
  } else if (screen.open === `settings` && agent) {
    // #EXP-2295: a settings-style page: the agent's name over `Agent settings`.
    itemTitle = agent.name
    itemSubtitle = sessionScreenMenuLabel(kind, `settings`)
    item = (
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain" data-testid="session-settings">
        <div className={`mx-auto w-full max-w-3xl px-4 pt-4 pb-10 ${FAB_CLEARANCE_CLASS}`}>{agent.settings}</div>
      </div>
    )
  }

  if (screen.open === `details`) {
    // #EXP-2295 (session-screen.json DETAILS): THE session details page.
    itemTitle = agent?.name ?? view.title
    itemSubtitle = SESSION_SCREEN_DETAILS_COPY.title
    item = (
      <SessionDetailsBody
        rows={sessionDetailsRows({
          device: deviceGlyph(root.deviceId)?.name ?? null,
          model: root.model,
          effort: root.effort,
          account: root.account,
          branch: root.branch,
          pullRequest: guidePr ? { number: guidePr.number, state: guidePr.state } : null,
        })}
        issues={issueEntries}
        onPullRequest={
          guidePr ? () => onNavigate({ tab: `results`, section: `all`, ...keepBack }, { replace: true }) : undefined
        }
        onIssue={(issueId) => onNavigate({ tab: `issues`, open: `issue`, issue: issueId, ...keepBack })}
      />
    )
  }

  // #FEED-239: the header's `…` = THE session screen menu (a chat: Delete +
  // the Guide PR's rows, EXP-1338; an agent: Compact · New conversation ·
  // Agent settings, the settings opening here as the item).
  const chatActions = useChatActions(teamSlug)
  const headerMenu = (className: string) =>
    agent ? (
      agent.menu(
        className,
        () => openItem({ open: `settings` }),
        { rows: menu.linkRows, closeRef: menu.closeRef },
        chatShown ? find.openBar : undefined,
        () => openItem({ open: `details` })
      )
    ) : (
      <ChatScreenHeaderMenu
        onFind={chatShown ? find.openBar : undefined}
        onDetails={() => openItem({ open: `details` })}
        root={root}
        title={view.title}
        pr={guidePr}
        canClosePr={permissions.isMember}
        isOwner={permissions.isOwner}
        actions={chatActions}
        linkIssue={menu.linkRows}
        closeRef={menu.closeRef}
        className={className}
      />
    )

  // #FEED-257 (session-screen.json): needs input = something to open.
  const statusSessions = (rows.some((row) => row.id === root.id) ? rows : [root, ...rows]).map((row) => ({
    id: row.id,
    status: row.status,
    busy: row.busy,
    needsInput: row.needsInput,
    blocked: row.blocked?.kind ?? null,
    // #FEED-263: a wall names its device; a device back is no wall.
    resumed: Boolean(row.blocked?.resumeSince),
    device: deviceGlyph(row.deviceId)?.name ?? null,
    root: row.id === root.id,
  }))
  const waiting = sessionScreenWaiting(statusSessions, waitingAsks)
  const openWaiting = () => {
    if (!waiting) return
    if (waiting.open === `session`) openSession(waiting.id)
    else if (waiting.open === `chat`) pickTab(`chat`)
    else selectWaiting(waiting.id)
  }
  const needsYou = waiting !== null
  const lead: ChatLead = needsYou
    ? `needs_you`
    : rows.some((row) => row.busy)
      ? `working`
      : (chatLeadPrState(pullRequests) ?? `waiting`)
  const avatar = agent ? agent.avatar : <ChatLeadDisc lead={lead} agent={root.cli ?? null} className={HEADER_DISC_CLASS} />
  // session-screen.json STATUS WORD: THE tree's word, never dropped.
  // #NEW-49: an idle tree reads what its root waits on.
  const status = sessionScreenStatus(statusSessions, waitingAsks, sessionWaitingOf(root, rows, titles))
  const subtitle = sessionScreenSubtitle({
    status,
    device: deviceGlyph(root.deviceId)?.name ?? null,
    trigger: agent?.trigger ?? null,
  })

  const issueMenus = {
    [SESSION_ISSUE_MENU]: ({ target, open, onOpenChange }: MenuSessionProps) => {
      const entry = issueEntries.find((row) => row.issueId === target.id)
      if (!entry) return null
      const entries = menu.entries({ id: entry.issueId, identifier: entry.identifier }, () => onOpenChange(false))
      if (entries.length === 0) return null
      return (
        <Menu
          mode="pointer"
          anchor={target.anchor}
          open={open}
          onOpenChange={onOpenChange}
          returnFocus={target.origin}
          aria-label={entry.identifier}
          title={entry.identifier}
          contentClassName="w-64"
          entries={entries}
        />
      )
    },
  }

  return (
    // EXP-1347: an issue pill of one of this chat's issues opens it in place.
    <IssueRefOutlet issueIds={issueIds} onOpen={openIssue}>
      <MenuGestureHost menus={issueMenus}>
          <DeepLinkContext.Provider value={deepLinkHost}>
          <CardHighlightContext.Provider value={deepLinkHost.highlight}>
          <SessionScreenFrame
            screen={looked ? { ...screen, layout: `tab` } : screen}
            testId="chat-page"
            avatar={avatar}
            title={agent?.name ?? view.title}
            titleTrailing={
              <>
                <ChatMarks marks={chatMarks(root)} />
                {/* #EXP-2231: a sandboxed root says so, with its device. */}
                {root.sandboxed && <SandboxSessionChip device={deviceGlyph(root.deviceId)?.name ?? null} />}
              </>
            }
            subtitle={subtitle}
            subtitleClass={CHAT_HEADER_TONE_CLASS[sessionScreenTone(status)]}
            onSubtitlePress={waiting ? openWaiting : null}
            trailing={
              <>
                {/* S-3: the Merge pill sits in the header on every width. */}
                <ChatGuideMerge pr={guidePr} canMerge={permissions.isMember} onLook={lookAt} />
                {agent?.trailing}
              </>
            }
            menu={headerMenu}
            onBack={nav.pop ?? (tab ? undefined : () => void navigate({ to: `/chats` }))}
            onPop={nav.pop}
            onTab={pickTab}
            chat={chat}
            pane={pane}
            item={item}
            onCloseItem={closeItem}
            itemTitle={itemTitle}
            itemSubtitle={itemSubtitle}
            overlay={agent?.overlay}
            find={{ open: find.open, wide: <FindInChatBar find={find} />, compact: <FindInChatHeader find={find} /> }}
            itemFind={
              screen.open === `session` && openSessionRow
                ? { open: itemFind.open, wide: <FindInChatBar find={itemFind} />, compact: <FindInChatHeader find={itemFind} /> }
                : undefined
            }
          />
          </CardHighlightContext.Provider>
          </DeepLinkContext.Provider>
      </MenuGestureHost>
      {chatActions.dialog}
    </IssueRefOutlet>
  )
}

/** #EXP-1662: an opened plan's body (plan-page.json). */
function ChatPlanBody({
  row,
  mobile,
  canDecide,
  onDecided,
}: {
  row: Extract<SessionChatRow, { type: `plan` }>
  mobile: boolean
  canDecide: boolean
  onDecided: () => void
}) {
  const { answer, pending } = useAnswerMessage()
  return (
    <PlanPage
      key={row.id}
      className="min-h-0 flex-1"
      row={row}
      mobile={mobile}
      renderText={renderChatText}
      busy={pending.has(row.id)}
      onDecide={
        canDecide
          ? (input) =>
              void answer(row.id, input).then((answered) => {
                if (answered) onDecided()
              })
          : undefined
      }
    />
  )
}

/** EXP-1323: a filed suggestion's issue = THE issue chip once it resolves
 *  (same team, synced), else its identifier. */
const renderFiledIssue = (_issueId: string, identifier: string | null) =>
  identifier ? <FiledIssueRef identifier={identifier} /> : null

function FiledIssueRef({ identifier }: { identifier: string }) {
  const issueRefs = useIssueRefs()
  const resolved = issueRefs?.resolve(identifier) ?? null
  if (!resolved) return <>{identifier}</>
  return <IssueRefChip issue={resolved} onClick={() => issueRefs?.open(resolved.identifier)} />
}
