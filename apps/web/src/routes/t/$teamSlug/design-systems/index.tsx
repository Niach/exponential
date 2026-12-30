import { createFileRoute, redirect } from "@tanstack/react-router"
import { DESIGN_SYSTEM_PAGES_COPY } from "@exp/domain-contract/design-system-pages"
import { DesignSystemsPage } from "@/components/design-systems/design-systems-list"
import { pageTitle } from "@/lib/page-title"

// #EXP-3001 (fixtures/design-system-pages.json THE LIST): a team's design
// systems, a page of its own.
export const Route = createFileRoute(`/t/$teamSlug/design-systems/`)({
  head: () => ({ meta: [{ title: pageTitle(DESIGN_SYSTEM_PAGES_COPY.title) }] }),
  beforeLoad: async ({ context, location }) => {
    if (!context.session) throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
  },
  component: DesignSystemsRoute,
})

function DesignSystemsRoute() {
  const { teamSlug } = Route.useParams()
  return <DesignSystemsPage teamSlug={teamSlug} />
}
