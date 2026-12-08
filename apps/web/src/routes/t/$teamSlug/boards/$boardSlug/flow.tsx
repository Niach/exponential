import { useEffect, useMemo, useState } from "react"
import { createFileRoute, useNavigate, useRouter } from "@tanstack/react-router"
import { and, eq, useLiveQuery } from "@tanstack/react-db"
import type { FlowWeek } from "@exp/domain-contract/board-flow"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import { BoardGlyph, conceptIcon, MobileDetailHeader, SkeletonRows, useIsMobile } from "@exp/ui"
import type { Board } from "@/db/schema"
import { BoardNotFound } from "@/components/board-not-found"
import { CiSurface } from "@/components/ci/ci-surface"
import { PageHeading, pageFrameClass } from "@/components/page-frame"
import { PushedTitle } from "@/components/team/mobile-page-header"
import { useTeamBySlug } from "@/hooks/use-team-data"
import { failedAction } from "@/lib/action-error"
import { BOARD_FLOW_COPY, BOARD_FLOW_EVENTS, BOARD_FLOW_WEEK_OPTIONS, boardFlowTree } from "@/lib/board-flow-view"
import { boardCollection } from "@/lib/collections"
import { pageTitle } from "@/lib/page-title"
import { trpc } from "@/lib/trpc-client"

// #EXP-2583 (domain-contract fixtures/board-flow.json): a board's Flow page,
// opened from the board's `…` (sidebar-menus.json `flow`): weekly created,
// closed and open as THE genUI tree (`boardFlowTree`), read from tRPC
// `boards.flow`.

const FlowIcon = conceptIcon(`board-flow`)
const DEFAULT_WEEKS = 12

export const Route = createFileRoute(`/t/$teamSlug/boards/$boardSlug/flow`)({
  head: () => ({ meta: [{ title: pageTitle(BOARD_FLOW_COPY.title) }] }),
  component: BoardFlowPage,
})

function BoardFlowPage() {
  const { boardSlug, teamSlug } = Route.useParams()
  const phone = useIsMobile()
  const navigate = useNavigate()
  const router = useRouter()
  const team = useTeamBySlug(teamSlug)
  const { data: boards, isReady } = useLiveQuery((query) =>
    team
      ? query.from({ boards: boardCollection }).where(({ boards }) => and(eq(boards.teamId, team.id), eq(boards.slug, boardSlug)))
      : undefined
  )
  const board = (boards?.[0] ?? null) as Board | null
  const [weeks, setWeeks] = useState(DEFAULT_WEEKS)
  const [flow, setFlow] = useState<{ boardId: string; weeks: number; rows: FlowWeek[] } | null>(null)

  useEffect(() => {
    if (!board) return
    let live = true
    trpc.boards.flow
      .query({ boardId: board.id, weeks })
      .then((result) => live && setFlow({ boardId: board.id, weeks: result.weeks, rows: result.flow }))
      .catch((error) => live && failedAction(`load`, `the board's flow`, error))
    return () => {
      live = false
    }
  }, [board?.id, weeks])

  const shown = flow && board && flow.boardId === board.id && flow.weeks === weeks ? flow.rows : null
  const tree = useMemo(() => (shown ? boardFlowTree(shown, weeks, phone) : null), [shown, weeks, phone])
  const onAction = (event: SurfaceActionEvent) => {
    if (event.name !== BOARD_FLOW_EVENTS.weeks) return
    const next = Number(event.payload?.value)
    if (BOARD_FLOW_WEEK_OPTIONS.includes(next)) setWeeks(next)
  }

  if (!board) {
    if (team && isReady) return <BoardNotFound boardSlug={boardSlug} teamSlug={teamSlug} />
    return (
      <div className="p-6">
        <SkeletonRows rowHeight={40} />
      </div>
    )
  }

  const boardHref = `/t/$teamSlug/boards/$boardSlug` as const
  return (
    <div className="h-full overflow-y-auto max-md:h-dvh" data-testid="board-flow-page">
      {phone && (
        <div className="sticky top-0 z-20 pt-[env(safe-area-inset-top)]">
          <MobileDetailHeader
            title={
              <PushedTitle glyph={<BoardGlyph board={board} className="size-5" />}>
                {BOARD_FLOW_COPY.title}
                <span className="font-normal text-muted-foreground"> · {board.name}</span>
              </PushedTitle>
            }
            onBack={() =>
              router.history.canGoBack() ? router.history.back() : void navigate({ to: boardHref, params: { teamSlug, boardSlug } })
            }
          />
        </div>
      )}
      <div className={pageFrameClass(true)}>
        {!phone && (
          <PageHeading
            icon={FlowIcon}
            title={BOARD_FLOW_COPY.title}
            meta={<span className="text-sm text-muted-foreground">{board.name}</span>}
          />
        )}
        {tree ? (
          <CiSurface surfaceId={`board-flow-${board.id}`} tree={tree} onAction={onAction} />
        ) : (
          <SkeletonRows rowHeight={40} />
        )}
      </div>
    </div>
  )
}
