import { createFileRoute, redirect } from "@tanstack/react-router"
import { repoTab, type RepoTab } from "@exp/domain-contract/repo-page"
import { RepoRouteBody } from "@/components/repo/repo-route-body"
import { pageTitle } from "@/lib/page-title"

// #EXP-1616 (repo-page.json): THE repo page, opened from a Settings ›
// Repositories row (no sidebar entry, Q4). `?tab=` picks the tab
// (`repoTab`: unknown = pulls); `/pulls/<n>` (an eCode PR's url) lands here.
export const Route = createFileRoute(`/t/$teamSlug/repos/$name`)({
  head: ({ params }) => ({ meta: [{ title: pageTitle(params.name) }] }),
  beforeLoad: async ({ context, location }) => {
    if (!context.session) {
      throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
    }
  },
  // #EXP-2742: `?pr=<n>` = a PR link's focus (repo-page.json `repoPrFocus`).
  validateSearch: (search: Record<string, unknown>): { tab?: RepoTab; pr?: number } => {
    const pr = Number(search.pr)
    return {
      ...(typeof search.tab === `string` ? { tab: repoTab(search.tab) } : {}),
      ...(Number.isInteger(pr) && pr > 0 ? { pr } : {}),
    }
  },
  component: RepoRoute,
})

function RepoRoute() {
  const { teamSlug, name } = Route.useParams()
  const { tab, pr } = Route.useSearch()
  return <RepoRouteBody teamSlug={teamSlug} name={name} tab={tab ?? null} code={null} focusPr={pr ?? null} />
}
