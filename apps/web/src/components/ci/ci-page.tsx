import { useMemo, useState } from "react"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import { CI_KIND_FILTERS, CI_PAGE_COPY, CI_RUNS_ALL, CI_RUNS_STATUSES, type CiKindFilter, type CiPageInput, type CiRunsFilter, type CiRunsStatus } from "@exp/domain-contract/ci-page"
import pageFixture from "@exp/domain-contract/fixtures-runtime/ci-page.json"
import { conceptIcon, useIsMobile } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { PageHeading } from "@/components/page-frame"
import { CI_PAGE_EVENTS, ciRunsTree } from "@/lib/ci-page-view"

// #EXP-2665 (fixtures/ci-page.json `ciRuns`): THE CI page's body, ONE runs
// list like GitHub Actions under its pickers; the route (`/ci`) owns the
// data and the navigation, the `?dev=ci` specimen the fixture's `scenario`.
// The repo page's CI tab is the same body over one repository.

const CiIcon = conceptIcon(`nav-ci`)

const STATUSES = new Set<string>(CI_RUNS_STATUSES)
const EVENTS = new Set<string>(CI_KIND_FILTERS)

/** The value a Select change carries. */
function valueOf(event: SurfaceActionEvent): string | null {
  const value = event.payload?.value
  return typeof value === `string` ? value : null
}

export function CiPageView({
  input,
  filter,
  repositoryId = null,
  onFilter,
  onOpenRun,
}: {
  input: CiPageInput
  filter: CiRunsFilter
  /** The repo page: its one repository (no repository picker). */
  repositoryId?: string | null
  onFilter: (filter: CiRunsFilter) => void
  onOpenRun: (runId: string) => void
}) {
  const phone = useIsMobile()
  const tree = useMemo(() => ciRunsTree(input, { filter, phone, repositoryId }), [input, filter, phone, repositoryId])
  const onAction = (event: SurfaceActionEvent) => {
    const value = valueOf(event)
    switch (event.name) {
      case CI_PAGE_EVENTS.status:
        if (value && STATUSES.has(value)) onFilter({ ...filter, status: value as CiRunsStatus })
        return
      case CI_PAGE_EVENTS.repository:
        // A branch belongs to its repository: a new repository clears it.
        if (value) onFilter({ ...filter, repositoryId: value === `all` ? null : value, branch: null })
        return
      case CI_PAGE_EVENTS.branch:
        if (value) onFilter({ ...filter, branch: value === `all` ? null : value })
        return
      case CI_PAGE_EVENTS.event:
        if (value && EVENTS.has(value)) onFilter({ ...filter, event: value as CiKindFilter })
        return
      case CI_PAGE_EVENTS.openRun: {
        const run = event.context.run
        if (typeof run === `string`) onOpenRun(run)
      }
    }
  }
  return (
    <div data-testid={pageFixture.testIds.page} className="w-full min-w-0">
      <CiSurface surfaceId={repositoryId ? `ci-runs-${repositoryId}` : `ci-runs`} tree={tree} onAction={onAction} />
    </div>
  )
}

/** DEV-ONLY `?dev=ci`: the page over ci-page.json's `scenario`, no server
 *  (`?dev=ci-queue`: the Merge queue event picked). */
export function CiPageSpecimen({ initialEvent = `all` }: { initialEvent?: CiKindFilter } = {}) {
  const input = pageFixture.scenario as unknown as CiPageInput
  const [filter, setFilter] = useState<CiRunsFilter>({ ...CI_RUNS_ALL, event: initialEvent })
  const phone = useIsMobile()
  return (
    <div className="mx-auto w-full max-w-4xl space-y-6">
      {!phone && <PageHeading icon={CiIcon} title={CI_PAGE_COPY.title} />}
      <CiPageView input={input} filter={filter} onFilter={setFilter} onOpenRun={() => undefined} />
    </div>
  )
}
