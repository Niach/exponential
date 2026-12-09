import { useMemo } from "react"
import { createFileRoute, useNavigate, useRouter } from "@tanstack/react-router"
import { CI_KIND_FILTERS, CI_PAGE_COPY, CI_RUNS_STATUSES, type CiKindFilter, type CiPageInput, type CiRunsFilter, type CiRunsStatus } from "@exp/domain-contract/ci-page"
import { conceptIcon, MobileDetailHeader, SkeletonRows, useIsMobile } from "@exp/ui"
import { CiPageView } from "@/components/ci/ci-page"
import { useMemberTeams } from "@/components/home/use-member-teams"
import { PushedTitle } from "@/components/team/mobile-page-header"
import { PageHeading, pageFrameClass } from "@/components/page-frame"
import { useCiPageRows, useCiRepos } from "@/hooks/use-ci-page"
import { useNow } from "@/hooks/use-now"
import { ciRunCollection } from "@/lib/collections"
import { pageTitle } from "@/lib/page-title"

// #EXP-2172 (ci-page.json): THE CI page, a root page across every member
// team (sidebar-tree.json root `ci`; the phones' More menu). #EXP-2665: one
// runs list like GitHub Actions; a row opens the run page.

const CiIcon = conceptIcon(`nav-ci`)

type CiSearch = { status?: CiRunsStatus; repo?: string; branch?: string; event?: CiKindFilter }

export const Route = createFileRoute(`/_app/ci`)({
  head: () => ({ meta: [{ title: pageTitle(CI_PAGE_COPY.title) }] }),
  // #EXP-2665: the pickers ride the search params (a reload and Back keep
  // them); `all` is no param.
  validateSearch: (search: Record<string, unknown>): CiSearch => ({
    ...(CI_RUNS_STATUSES.includes(search.status as CiRunsStatus) && search.status !== `all` ? { status: search.status as CiRunsStatus } : {}),
    ...(typeof search.repo === `string` && search.repo ? { repo: search.repo } : {}),
    ...(typeof search.branch === `string` && search.branch ? { branch: search.branch } : {}),
    ...(CI_KIND_FILTERS.includes(search.event as CiKindFilter) && search.event !== `all` ? { event: search.event as CiKindFilter } : {}),
  }),
  component: CiRoute,
})

function CiRoute() {
  const { user } = Route.useRouteContext()
  const search = Route.useSearch()
  const navigate = useNavigate()
  const router = useRouter()
  const isMobile = useIsMobile()
  const { byId } = useMemberTeams(user.id)
  const repos = useCiRepos()
  const rows = useCiPageRows(user.id)
  const running = rows.runs.some((run) => run.state === `pending`)
  const now = useNow(running ? 1_000 : 60_000)
  const input = useMemo<CiPageInput>(
    () => ({ ...rows, repos, now: now.toISOString(), utcOffsetMinutes: -now.getTimezoneOffset() }),
    [rows, repos, now]
  )
  const filter: CiRunsFilter = {
    status: search.status ?? `all`,
    repositoryId: search.repo ?? null,
    branch: search.branch ?? null,
    event: search.event ?? `all`,
  }
  const setFilter = (next: CiRunsFilter) =>
    void navigate({
      to: `/ci`,
      search: {
        ...(next.status !== `all` ? { status: next.status } : {}),
        ...(next.repositoryId ? { repo: next.repositoryId } : {}),
        ...(next.branch ? { branch: next.branch } : {}),
        ...(next.event !== `all` ? { event: next.event } : {}),
      },
      replace: true,
    })
  const teamSlugOf = (teamId: string | null | undefined) => (teamId ? (byId.get(teamId)?.slug ?? null) : null)
  const openRun = (runId: string) => {
    const slug = teamSlugOf(ciRunCollection.get(runId)?.teamId)
    if (slug) void navigate({ to: `/t/$teamSlug/ci/$runId`, params: { teamSlug: slug, runId } })
  }
  return (
    <div className="h-full overflow-y-auto max-md:h-dvh">
      {isMobile && (
        <div className="sticky top-0 z-20 pt-[env(safe-area-inset-top)]">
          <MobileDetailHeader
            title={<PushedTitle>{CI_PAGE_COPY.title}</PushedTitle>}
            onBack={() => (router.history.canGoBack() ? router.history.back() : void navigate({ to: `/chats` }))}
          />
        </div>
      )}
      <div className={pageFrameClass()}>
        {/* #EXP-2169: wide pages carry the entity heading (the device page's). */}
        {!isMobile && <PageHeading icon={CiIcon} title={CI_PAGE_COPY.title} />}
        {rows.ready ? (
          <CiPageView input={input} filter={filter} onFilter={setFilter} onOpenRun={openRun} />
        ) : (
          <SkeletonRows />
        )}
      </div>
    </div>
  )
}

