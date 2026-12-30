import { useMemo, useState } from "react"
import { createPortal } from "react-dom"
import { useNavigate } from "@tanstack/react-router"
import { SkeletonRows } from "@exp/ui"
import { BulkActionBar } from "@/components/bulk-action-bar"
import { Empty } from "@/components/empty"
import { IssueList } from "@/components/issue-list"
import { PAGE_END_CLEARANCE } from "@/components/team/mobile-tab-bar"
import { useMyIssuesData } from "@/hooks/use-my-issues-data"
import { useSession } from "@/hooks/use-session"
import { useTeamPermissions } from "@/hooks/use-team-permissions"
import { useAgentRows } from "@/hooks/use-agent-row"
import { useIssueSignals } from "@/hooks/use-issue-signals"

// "My Issues": every issue assigned to the signed-in user on ONE board
// (#EXP-1836, chats.json `boardMineCases`), grouped by status like the board
// (masterplan §5a — a fixed built-in view, no saved-filter machinery);
// clicking a row opens the full-page detail route.
//
// Lives as the board's My issues tab (chats.json `shell.boardChips`).
export function MyIssuesView({
  teamSlug,
  boardId,
  bulkActionSlot,
}: {
  teamSlug: string
  boardId: string
  /** The tab row's right-hand cell, where the bulk-action bar renders. */
  bulkActionSlot: HTMLElement | null
}) {
  const navigate = useNavigate()
  const { data: session } = useSession()
  const userId = session?.user?.id

  const {
    issueLabelMap,
    issuesReady,
    labelList,
    boardMap,
    totalIssueCount,
    users,
    userMap,
    visibleGroups,
    issueGraph,
    team,
  } = useMyIssuesData({ userId, teamSlug, boardId })

  const permissions = useTeamPermissions(team)
  // #EXP-1383: the team's agents (agent assignees, the picker's agent rows).
  const agents = useAgentRows(team?.id)
  const signals = useIssueSignals(team, userId)

  // Bulk-selection state lives here so the action bar can render in the
  // header region above the scroll container (EXP-251); IssueList keeps all
  // the selection mechanics.
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set())
  const selectedIssues = useMemo(
    () =>
      visibleGroups
        .flatMap((group) => group.issues)
        .filter((issue) => selectedIds.has(issue.id)),
    [visibleGroups, selectedIds]
  )

  if (!team) {
    // D8 first load: the issue row geometry (IssueList rows, 40px at md+).
    return (
      <div className="p-6">
        <SkeletonRows rowHeight={40} />
      </div>
    )
  }

  return (
    <div className="flex flex-col h-full">
      {/* The bulk bar renders into the page's TAB row (EXP-525) — that row is
          always there, so starting a selection still never reflows the list
          (FEED-12) even though the old fixed-height control row is gone.
          Below md the bar floats itself above the tab bar regardless. */}
      {bulkActionSlot !== null &&
        selectedIssues.length > 0 &&
        createPortal(
          <BulkActionBar
            issues={selectedIssues}
            issueLabelMap={issueLabelMap}
            labels={labelList}
            users={users}
            teamId={team.id}
            onClear={() => setSelectedIds(new Set())}
          />,
          bulkActionSlot
        )}

      <div
        // EXP-698 r5: one clearance for both states — the bulk bar REPLACES
        // the tab bar on phones, so PAGE_END_CLEARANCE's `max()` of the two
        // measured heights already covers a live selection.
        className={`flex-1 overflow-auto ${PAGE_END_CLEARANCE}`}
      >
        {issuesReady && totalIssueCount === 0 ? (
          <Empty id="my-issues" />
        ) : (
          <IssueList
            groups={visibleGroups}
            issueGraph={issueGraph}
            graphTeamId={team?.id}
            signals={signals}
            issueLabelMap={issueLabelMap}
            users={users}
            userMap={userMap}
            agents={agents}
            menuFrom="inbox:my-issues"
            hideAssigneeOnPhone
            onNewIssue={() => {}}
            onIssueClick={(issue) => {
              const board = boardMap.get(issue.boardId)
              if (!board) return
              void navigate({
                to: `/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier`,
                params: {
                  teamSlug,
                  boardSlug: board.slug,
                  issueIdentifier: issue.identifier,
                },
                // EXP-851: the sidebar keeps this list beside the issue.
                search: { from: `inbox:my-issues` },
              })
            }}
            canCreate={false}
            canMutateIssue={permissions.canMutateIssue}
            canModerate={permissions.isModerator}
            bulkTeamId={team.id}
            selectedIds={selectedIds}
            onSelectedIdsChange={setSelectedIds}
            isLoading={!issuesReady}
          />
        )}
      </div>
    </div>
  )
}
