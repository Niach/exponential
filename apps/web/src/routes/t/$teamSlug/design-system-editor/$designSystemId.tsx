import { createFileRoute, redirect } from "@tanstack/react-router"
import { DESIGN_SYSTEM_PAGES_COPY, DESIGN_SYSTEM_EDITOR_TABS } from "@exp/domain-contract/design-system-pages"
import { EmptyState, SkeletonRows } from "@exp/ui"
import { DesignSystemEditor } from "@/components/design-systems/design-system-editor"
import { DesignSystemIcon } from "@/components/design-systems/design-systems-list"
import { useDesignSystem } from "@/hooks/use-design-systems"
import { useSession } from "@/hooks/use-session"
import { useTeamBySlug } from "@/hooks/use-team-data"
import { pageTitle, usePageTitle } from "@/lib/page-title"

// #EXP-2329 (fixtures/design-system-pages.json THE EDITOR): one design
// system's editor, `?tab=<id>` opens that tab (an unknown one the default).

type EditorSearch = { tab?: string }

export const Route = createFileRoute(`/t/$teamSlug/design-system-editor/$designSystemId`)({
  validateSearch: (search: Record<string, unknown>): EditorSearch => {
    const tab = search[DESIGN_SYSTEM_EDITOR_TABS.search]
    return typeof tab === `string` && tab ? { tab } : {}
  },
  head: () => ({ meta: [{ title: pageTitle(DESIGN_SYSTEM_PAGES_COPY.title) }] }),
  beforeLoad: async ({ context, location }) => {
    if (!context.session) throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
  },
  component: DesignSystemEditorPage,
})

function DesignSystemEditorPage() {
  const { teamSlug, designSystemId } = Route.useParams()
  const { tab } = Route.useSearch()
  const { data: session } = useSession()
  const team = useTeamBySlug(teamSlug)
  const { system, isReady } = useDesignSystem(designSystemId)
  usePageTitle(system ? pageTitle(system.name, DESIGN_SYSTEM_PAGES_COPY.title) : undefined)
  if (!team || !system) {
    if (team && isReady) {
      return (
        <div className="flex h-full flex-col items-center justify-center">
          <EmptyState icon={DesignSystemIcon} title="Not found" description="It may still be syncing, or it was deleted." size="page" />
        </div>
      )
    }
    return (
      <div className="p-6">
        <SkeletonRows />
      </div>
    )
  }
  return (
    <DesignSystemEditor
      key={system.id}
      system={system}
      teamId={team.id}
      teamSlug={teamSlug}
      me={session?.user?.id ?? null}
      requestedTab={tab ?? null}
    />
  )
}
