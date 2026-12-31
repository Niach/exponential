import { showActionOrigin } from "@exp/domain-contract/chat-express"
import { postSurfaceAction } from "@/lib/surface-action"
import { useMemo } from "react"
import {
  SESSION_SCREEN_DETAILS_COPY,
  SESSION_SCREEN_TEST_IDS,
  type SessionDetailsRow,
} from "@exp/domain-contract/session-screen"
import {
  FAB_CLEARANCE_CLASS,
  ChatSessionTree,
  conceptIcon,
  EmptyState,
  GlassGroup,
  GlassSectionHeader,
  ListRow,
  menuProps,
  StatusGlyph,
  type ChatTreeRow,
  type StatusGlyphProps,
} from "@exp/ui"
import { ChatResults } from "@/components/chat/chat-results"
import type { ResultsTabState } from "@/hooks/use-results-tab"
import {
  sessionCard,
  sessionTabMarkState,
  toTreeSession,
  treeOrder,
  type PullRequestRow,
  type SessionRow,
  sessionWaitingOf,
} from "@/lib/session-tree"
import { cn } from "@/lib/utils"

// #EXP-1732 (session-screen.json BODIES): the tab bodies every kind shares:
// Issues (THE issue rows led by the `+`), Sessions (THE tree rows of every
// session under the root) and Results (results-tab.json's body). An app's
// editor renders Sessions and Results over its editor session's tree.

const IssuesIcon = conceptIcon(`nav-issues`)
const SessionsIcon = conceptIcon(`session-tree`)
const ChevronIcon = conceptIcon(`ui-chevron-right`)

/** The issues tab's context menu kind (`menuProps`): Unlink rides it. */
export const SESSION_ISSUE_MENU = `chat-issue`

export interface SessionIssueEntry {
  issueId: string
  identifier: string
  title: string | null
  /** null = the issue row is not synced: no glyph (never Backlog). */
  status: StatusGlyphProps | null
  /** A sub-issue (indented under its parent). */
  nested: boolean
}

/** Issues: the `+` (THE Menu: Link an issue ›, New issue), then the tree's
 *  issues, nested ones indented under their parent; a row opens it in place. */
export function SessionIssuesTab({
  issues,
  activeId,
  onOpen,
}: {
  issues: readonly SessionIssueEntry[]
  activeId: string | null
  onOpen: (issueId: string) => void
}) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain" data-testid={SESSION_SCREEN_TEST_IDS.issues}>
      <div className={`mx-auto flex w-full max-w-3xl flex-col gap-1 px-3 pt-3 pb-8 md:px-4 ${FAB_CLEARANCE_CLASS}`}>
        {issues.length === 0 ? (
          <EmptyState icon={IssuesIcon} title="No issues" size="list" />
        ) : (
          issues.map((issue) => (
            <ListRow
              key={issue.issueId}
              interactive
              active={issue.issueId === activeId}
              data-testid="session-issue-row"
              className={cn(`gap-2 text-sm`, issue.nested && `pl-8`)}
              onClick={() => onOpen(issue.issueId)}
              {...menuProps(SESSION_ISSUE_MENU, issue.issueId)}
            >
              {issue.status ? (
                <StatusGlyph {...issue.status} className="size-3.5 shrink-0" />
              ) : (
                <span aria-hidden className="size-3.5 shrink-0" />
              )}
              <span className="shrink-0 font-mono text-xs text-muted-foreground">{issue.identifier}</span>
              <span className="min-w-0 flex-1 truncate">{issue.title ?? ``}</span>
            </ListRow>
          ))
        )}
      </div>
    </div>
  )
}

/** THE tree rows of every session UNDER the root (the root itself never). */
export function useSessionTreeRows(
  rows: readonly SessionRow[],
  titles: ReadonlyMap<string, string>,
  rootId: string | null
): ChatTreeRow[] {
  return useMemo(() => {
    if (!rootId) return []
    const nowIso = new Date().toISOString()
    const byId = new Map(rows.map((row) => [row.id, row]))
    return treeOrder(rows.map(toTreeSession))
      .filter((session) => session.id !== rootId)
      .map((session) => {
        const own = byId.get(session.id)
        // #NEW-49: an idle session reads what it waits on.
        const card = sessionCard(session, titles.get(session.id) ?? ``, nowIso, own ? sessionWaitingOf(own, rows, titles) : null)
        return {
          sessionId: session.id,
          parentId: session.parentId === rootId ? null : session.parentId,
          name: card.name,
          agent: byId.get(session.id)?.cli ?? null,
          markState: sessionTabMarkState(session),
          stateWord: card.kindWord,
          stateTone: card.tone,
        }
      })
  }, [rows, titles, rootId])
}

/** Sessions: THE tree rows (SessionRow small + TreeGuides, markState); a
 *  row opens that session in place. */
export function SessionSessionsTab({
  rows,
  activeId,
  onOpen,
}: {
  rows: readonly ChatTreeRow[]
  activeId: string | null
  onOpen: (sessionId: string) => void
}) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain" data-testid={SESSION_SCREEN_TEST_IDS.sessions}>
      <div className={`mx-auto w-full max-w-3xl px-3 pt-3 pb-8 md:px-4 ${FAB_CLEARANCE_CLASS}`}>
        {rows.length === 0 ? (
          <EmptyState icon={SessionsIcon} title="No sessions" size="list" />
        ) : (
          <ChatSessionTree rows={rows} activeId={activeId} onOpen={onOpen} />
        )}
      </div>
    </div>
  )
}

/** Results: today's Results body (results-tab.json). */
export function SessionResultsTab({
  teamId,
  teamSlug,
  results,
  pullRequest,
  canMerge,
  review,
  reviewPr,
  file,
  onReview,
  onLook,
}: {
  teamId: string
  teamSlug: string
  results: ResultsTabState
  pullRequest: PullRequestRow | null
  canMerge: boolean
  review: boolean
  reviewPr: string | null
  file: string | null
  onReview: (open: boolean, file?: string | null) => void
  onLook: (pullRequestId: string) => void
}) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain" data-testid="chat-results-scroll">
      <div className={`mx-auto w-full max-w-3xl px-4 pt-6 pb-10 md:px-5 ${FAB_CLEARANCE_CLASS}`}>
        <ChatResults
          tab={results}
          teamSlug={teamSlug}
          pullRequest={pullRequest}
          canMerge={canMerge}
          review={review}
          reviewPr={reviewPr}
          file={file}
          onReview={onReview}
          onLook={onLook}
          onSurfaceAction={
            canMerge
              ? (result, event) => postSurfaceAction({ teamId, sessionId: result.sessionId }, event, showActionOrigin(result.id))
              : undefined
          }
        />
      </div>
    </div>
  )
}

/** #EXP-2295 (session-screen.json DETAILS): THE session details page, a
 *  settings-style page: the Session band (`sessionDetailsRows`: device,
 *  model · effort, account, branch, the pull request) and the Issues band
 *  (THE issue rows of the Issues tab). Read-only. */
export function SessionDetailsBody({
  rows,
  issues,
  onPullRequest,
  onIssue,
}: {
  rows: readonly SessionDetailsRow[]
  issues: readonly SessionIssueEntry[]
  /** The pull request row's press (its review). */
  onPullRequest?: () => void
  onIssue: (issueId: string) => void
}) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain" data-testid={SESSION_SCREEN_TEST_IDS.details}>
      <div className={`mx-auto flex w-full max-w-3xl flex-col gap-6 px-4 pt-4 pb-10 ${FAB_CLEARANCE_CLASS}`}>
        <div>
          <GlassSectionHeader label={SESSION_SCREEN_DETAILS_COPY.section} />
          <GlassGroup>
            {rows.map((row) => {
              const press = row.id === `pullRequest` ? onPullRequest : undefined
              const body = (
                <>
                  <span className="shrink-0 text-muted-foreground">{row.label}</span>
                  <span className={cn(`min-w-0 flex-1 truncate text-right`, row.id === `branch` && `font-mono text-xs`)}>
                    {row.value}
                  </span>
                  {press && <ChevronIcon className="size-4 shrink-0 text-muted-foreground" />}
                </>
              )
              return press ? (
                <button
                  key={row.id}
                  type="button"
                  data-testid={`session-details-${row.id}`}
                  className="flex w-full cursor-pointer items-center gap-3 px-4 py-3 text-left text-sm transition-colors hover:bg-glass-active/50"
                  onClick={press}
                >
                  {body}
                </button>
              ) : (
                <div key={row.id} data-testid={`session-details-${row.id}`} className="flex items-center gap-3 px-4 py-3 text-sm">
                  {body}
                </div>
              )
            })}
          </GlassGroup>
        </div>
        {issues.length > 0 && (
          <div>
            <GlassSectionHeader label={SESSION_SCREEN_DETAILS_COPY.issues} count={issues.length} />
            <div className="flex flex-col gap-1 pt-1">
              {issues.map((issue) => (
                <ListRow
                  key={issue.issueId}
                  interactive
                  data-testid="session-details-issue"
                  className={cn(`gap-2 text-sm`, issue.nested && `pl-8`)}
                  onClick={() => onIssue(issue.issueId)}
                >
                  {issue.status ? (
                    <StatusGlyph {...issue.status} className="size-3.5 shrink-0" />
                  ) : (
                    <span aria-hidden className="size-3.5 shrink-0" />
                  )}
                  <span className="shrink-0 font-mono text-xs text-muted-foreground">{issue.identifier}</span>
                  <span className="min-w-0 flex-1 truncate">{issue.title ?? ``}</span>
                </ListRow>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  )
}
