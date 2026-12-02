import { useEffect } from "react"
import { createFileRoute, useNavigate } from "@tanstack/react-router"
import { DESIGN_SYSTEM_PAGES_COPY } from "@exp/domain-contract/design-system-pages"
import { SkeletonRows } from "@exp/ui"
import { DesignSystemPage } from "@/components/design-systems/design-system-page"
import { useDesignSystem } from "@/hooks/use-design-systems"
import { SettingsSectionGuard, useSettingsPage } from "@/routes/t/$teamSlug/settings/-shared"
import { pageTitle, usePageTitle } from "@/lib/page-title"

export const Route = createFileRoute(`/t/$teamSlug/settings/design-systems/$designSystemId`)({
  head: () => ({ meta: [{ title: pageTitle(DESIGN_SYSTEM_PAGES_COPY.title, `Settings`) }] }),
  component: SettingsDesignSystem,
})

// #EXP-2329 (fixtures/design-system-pages.json SPECIMEN PAGE): one system,
// fed the LIVE synced row; deleted out from under it = back to the list.
function SettingsDesignSystem() {
  const { teamSlug, designSystemId } = Route.useParams()
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  const { system, isReady } = useDesignSystem(designSystemId)
  usePageTitle(system ? pageTitle(system.name, `Settings`) : undefined)
  const navigate = useNavigate()
  useEffect(() => {
    if (!isReady || !team || system) return
    void navigate({ to: `/t/$teamSlug/settings/design-systems`, params: { teamSlug }, replace: true })
  }, [isReady, navigate, system, team, teamSlug])
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isMember}>
      {team && system ? <DesignSystemPage system={system} teamId={team.id} teamSlug={teamSlug} /> : <SkeletonRows rowHeight={52} />}
    </SettingsSectionGuard>
  )
}
