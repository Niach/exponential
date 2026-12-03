import { createFileRoute } from "@tanstack/react-router"
import { DESIGN_SYSTEM_PAGES_COPY } from "@exp/domain-contract/design-system-pages"
import { DesignSystemsListBand } from "@/components/design-systems/design-systems-list"
import { SettingsSectionGuard, useSettingsPage } from "@/routes/t/$teamSlug/settings/-shared"
import { pageTitle } from "@/lib/page-title"

export const Route = createFileRoute(`/t/$teamSlug/settings/design-systems/`)({
  head: () => ({ meta: [{ title: pageTitle(DESIGN_SYSTEM_PAGES_COPY.title, `Settings`) }] }),
  component: SettingsDesignSystems,
})

// #EXP-2329 (fixtures/design-system-pages.json THE LIST): every member.
function SettingsDesignSystems() {
  const { teamSlug } = Route.useParams()
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isMember}>
      {team && <DesignSystemsListBand teamId={team.id} teamSlug={teamSlug} />}
    </SettingsSectionGuard>
  )
}
