import { createFileRoute, redirect } from "@tanstack/react-router"
import { DESIGN_SYSTEM_PAGES_COPY } from "@exp/domain-contract/design-system-pages"
import { DesignSystemRoutePage } from "@/components/design-systems/design-system-page"
import { pageTitle } from "@/lib/page-title"

// #EXP-3001 (fixtures/design-system-pages.json SPECIMEN PAGE): one design
// system, a page of its own like a board, an app or a repository.
export const Route = createFileRoute(`/t/$teamSlug/design-systems/$designSystemId`)({
  head: () => ({ meta: [{ title: pageTitle(DESIGN_SYSTEM_PAGES_COPY.title) }] }),
  beforeLoad: async ({ context, location }) => {
    if (!context.session) throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
  },
  component: DesignSystemRoute,
})

function DesignSystemRoute() {
  const { teamSlug, designSystemId } = Route.useParams()
  return <DesignSystemRoutePage key={designSystemId} teamSlug={teamSlug} designSystemId={designSystemId} />
}
