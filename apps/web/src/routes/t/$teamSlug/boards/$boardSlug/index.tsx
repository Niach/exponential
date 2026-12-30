import { useMemo, useRef, useState } from "react"
import { createFileRoute, useNavigate, useRouter } from "@tanstack/react-router"
import { BoardGlyph, FAB_FOOT_CLASS, MobileDetailHeader, SkeletonRows, useIsMobile } from "@exp/ui"
import { BoardHeaderActions } from "@/components/board-header-actions"
import { BoardChips, type BoardChip } from "@/components/board-chips"
import { DraftsList } from "@/components/drafts-list"
import { MyIssuesView } from "@/components/my-issues-view"
import { useDraftEntriesWithReady } from "@/hooks/use-issue-drafts"
import { useMyIssuesData } from "@/hooks/use-my-issues-data"
import { useSession } from "@/hooks/use-session"
import { BoardNotFound } from "@/components/board-not-found"
import { BulkActionBar } from "@/components/bulk-action-bar"
import { GettingStartedSection } from "@/components/getting-started/getting-started-section"
import { IssueList } from "@/components/issue-list"
import { PAGE_END_CLEARANCE } from "@/components/team/mobile-tab-bar"
import { PushedTitle } from "@/components/team/mobile-page-header"
import { useBoardViewData } from "@/hooks/use-board-view-data"
import { useBulkBarIconOnly } from "@/hooks/use-bulk-bar-fits"
import { useOpenNewDraft } from "@/hooks/use-open-new-draft"
import { useTeamPermissions } from "@/hooks/use-team-permissions"
import { useAgentRows } from "@/hooks/use-agent-row"
import { useIssueSignals } from "@/hooks/use-issue-signals"
import type { StatusRowOption } from "@/lib/team-statuses"
import { pageTitle, usePageTitle } from "@/lib/page-title"

// validateSearch drops anything unrecognised.
type BoardSearch = {
  /** EXP-856: the origin token a detail hands BACK when it returns here
   *  (`lib/detail-origin.ts`). A board is a list screen, so the sidebar keeps
   *  its main menu either way — the param only has to survive the round trip
   *  instead of being dropped on the way in. */
  from?: string
  /** Chat 58cb32df (chats.json `shell.boardChips`): the board's chip — My
   *  issues or (phones) Drafts; absent = All issues. */
  chip?: `mine` | `drafts`
}

export const Route = createFileRoute(
  `/t/$teamSlug/boards/$boardSlug/`
)({
  // EXP-1170: no create keys any more — New issue is a page of its own.
  validateSearch: (search: Record<string, unknown>): BoardSearch => ({
    from:
      typeof search.from === `string` && search.from ? search.from : undefined,
    chip: search.chip === `mine` || search.chip === `drafts` ? search.chip : undefined,
  }),
  component: BoardPage,
})

function BoardPage() {
  const { boardSlug, teamSlug } = Route.useParams()
  const search = Route.useSearch()
  const navigate = useNavigate()
  const router = useRouter()
  const openNewDraft = useOpenNewDraft(teamSlug)
  const isMobile = useIsMobile()

  const {
    issueLabelMap,
    issuesReady,
    labelList,
    board,
    boardReady,
    users,
    userMap,
    visibleGroups,
    issueGraph,
    team,
  } = useBoardViewData({
    boardSlug,
    teamSlug,
  })
  usePageTitle(board ? pageTitle(board.name) : undefined)

  const permissions = useTeamPermissions(team)
  // #EXP-1383: the team's agents (agent assignees, the picker's agent rows).
  const agents = useAgentRows(team?.id)

  // Chat 58cb32df: the board's tabs (All issues · My issues N · Drafts N).
  // #FEED-191: md+ draws them too, without Drafts (its sidebar entry).
  // #EXP-1836: My issues + its count = mine on THIS board.
  const { data: authSession } = useSession()
  const signals = useIssueSignals(team, authSession?.user?.id)
  const mine = useMyIssuesData({
    userId: authSession?.user?.id,
    teamSlug,
    boardId: board?.id ?? ``,
  })
  const drafts = useDraftEntriesWithReady(isMobile ? team?.id : undefined)
  const draftCount = drafts.entries.length
  const requestedChip: BoardChip = !isMobile && search.chip === `drafts` ? `all` : (search.chip ?? `all`)
  // Drafts only while the viewer has one (a cold link waits for the shape).
  const chip: BoardChip =
    requestedChip === `drafts` && drafts.isReady && draftCount === 0 ? `all` : requestedChip
  const setChip = (next: BoardChip) =>
    void navigate({
      to: `/t/$teamSlug/boards/$boardSlug`,
      params: { teamSlug, boardSlug },
      search: { ...search, chip: next === `all` ? undefined : next },
      replace: true,
    })
  const [mineBulkSlot, setMineBulkSlot] = useState<HTMLDivElement | null>(null)

  // Bulk-selection state lives here so the floating action bar can render
  // over the list; IssueList keeps all the selection mechanics.
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set())
  const selectedIssues = useMemo(
    () =>
      visibleGroups
        .flatMap((group) => group.issues)
        .filter((issue) => selectedIds.has(issue.id)),
    [visibleGroups, selectedIds]
  )
  // #EXP-1872: the floating bar drops its labels when it would not fit
  // beside the Assistant FAB.
  const bulkStrip = useRef<HTMLDivElement | null>(null)
  const bulkIconOnly = useBulkBarIconOnly(bulkStrip, selectedIssues.length > 0)

  // EXP-1170: the empty state's pill and a group header's "+" open the New
  // issue page on THIS board, the "+" seeding its group's status.
  const handleNewIssue = (status?: StatusRowOption) => {
    if (!permissions.canCreate || !board) return
    openNewDraft({ boardId: board.id, status })
  }

  if (!board || !team) {
    // `boardReady` implies the team resolved and the boards snapshot landed,
    // so an absent board here is definitive, not a sync gap (REV2-59).
    if (boardReady) {
      return (
        <BoardNotFound
          boardSlug={boardSlug}
          teamSlug={teamSlug}
        />
      )
    }
    // D8 first load: the issue row geometry (IssueList rows, 40px at md+).
    return (
      <div className="p-6">
        <SkeletonRows rowHeight={40} />
      </div>
    )
  }

  const actions = (
    <BoardHeaderActions board={board} teamSlug={teamSlug} owner={permissions.isOwner} onNewIssue={() => handleNewIssue()} />
  )

  // #EXP-2109 (chats.json `shell`): a phone pushes the board (from its team's
  // page) under the detail header, the chips under it.
  const chips = isMobile ? (
    <div className="shrink-0 pt-[env(safe-area-inset-top)]">
      <MobileDetailHeader
        title={<PushedTitle glyph={<BoardGlyph board={board} className="size-5" />}>{board.name}</PushedTitle>}
        onBack={() => (router.history.canGoBack() ? router.history.back() : void navigate({ to: `/t/$teamSlug/team`, params: { teamSlug } }))}
        menu={actions}
        below={
          <BoardChips value={chip} counts={{ mine: mine.totalIssueCount, drafts: draftCount }} onChange={setChip} />
        }
      />
    </div>
  ) : (
    <div className="flex shrink-0 items-start pt-3 pr-4">
      <div className="min-w-0 flex-1">
        <BoardChips value={chip} counts={{ mine: mine.totalIssueCount, drafts: 0 }} onChange={setChip} />
      </div>
      {actions}
    </div>
  )

  if (chip === `mine`) {
    return (
      <div className="relative flex h-full flex-col max-md:h-dvh">
        {chips}
        <div ref={setMineBulkSlot} className="contents" />
        <div className="min-h-0 flex-1 max-md:pt-4">
          <MyIssuesView teamSlug={teamSlug} boardId={board.id} bulkActionSlot={mineBulkSlot} />
        </div>
      </div>
    )
  }

  if (chip === `drafts`) {
    return (
      <div className="relative flex h-full flex-col max-md:h-dvh">
        {chips}
        <div className={`min-h-0 flex-1 overflow-auto max-md:pt-4 ${PAGE_END_CLEARANCE}`}>
          <DraftsList
            teamId={team.id}
            teamSlug={teamSlug}
            from="inbox:drafts"
            className="px-4 py-3"
          />
        </div>
      </div>
    )
  }

  return (
    <div className="relative flex h-full flex-col max-md:h-dvh">
      {chips}
      <div
        // EXP-698 r5: one clearance for both states — the bulk bar REPLACES
        // the tab bar on phones, so PAGE_END_CLEARANCE's `max()` of the two
        // measured heights already covers a live selection; md+ reserves the
        // floating bar's height while a selection lives.
        // The phone header's fade (24px) hangs over the list's first rows.
        className={`flex-1 overflow-auto max-md:pt-4 ${PAGE_END_CLEARANCE} ${
          selectedIssues.length > 0 ? `md:pb-20` : ``
        }`}
      >
        <IssueList
          groups={visibleGroups}
          issueGraph={issueGraph}
          graphTeamId={team?.id}
          signals={signals}
          issueLabelMap={issueLabelMap}
          users={users}
          userMap={userMap}
          agents={agents}
          menuFrom={`board:${boardSlug}`}
          onNewIssue={handleNewIssue}
          onIssueClick={(issue) =>
            void navigate({
              to: `/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier`,
              params: {
                teamSlug,
                boardSlug,
                issueIdentifier: issue.identifier,
              },
              // EXP-851: carry the origin, so the sidebar keeps THIS
              // board's list beside the issue.
              search: { from: `board:${boardSlug}` },
            })
          }
          canCreate={permissions.canCreate}
          canMutateIssue={permissions.canMutateIssue}
          canModerate={permissions.isModerator}
          bulkTeamId={team.id}
          selectedIds={selectedIds}
          onSelectedIdsChange={setSelectedIds}
          isLoading={!issuesReady}
          // Members only — the guidance block is meaningless before the
          // viewer's own member row has synced.
          emptyStateExtra={
            permissions.isMember ? (
              <GettingStartedSection
                team={team}
                teamSlug={teamSlug}
              />
            ) : undefined
          }
        />
      </div>
      {selectedIssues.length > 0 && (
        // The bulk bar FLOATS bottom-centre at every width ×4 (desktop, the
        // natives): md+ over the list's bottom edge (click-through strip),
        // phones in the tab bar's slot (the bar positions itself there).
        // #EXP-1872: THE pinned foot: centred beside the Assistant FAB.
        <div ref={bulkStrip} className={`pointer-events-none absolute inset-x-0 bottom-4 z-10 flex justify-center px-4 ${FAB_FOOT_CLASS}`}>
          <div className="pointer-events-auto">
            <BulkActionBar
              issues={selectedIssues}
              issueLabelMap={issueLabelMap}
              labels={labelList}
              users={users}
              teamId={team.id}
              onClear={() => setSelectedIds(new Set())}
              iconOnly={bulkIconOnly}
            />
          </div>
        </div>
      )}
    </div>
  )
}
