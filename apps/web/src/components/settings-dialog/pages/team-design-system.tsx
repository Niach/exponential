import { useEffect } from "react"
import { useNavigate } from "@tanstack/react-router"
import { SkeletonRows } from "@exp/ui"
import { DesignSystemPage } from "@/components/design-systems/design-system-page"
import { useDesignSystem } from "@/hooks/use-design-systems"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// #EXP-2329 (fixtures/design-system-pages.json SPECIMEN PAGE): one system,
// fed the LIVE synced row; deleted out from under it = back to the list.
export function SettingsDesignSystem({ teamSlug, sub }: SettingsPageProps) {
  const designSystemId = sub ?? ``
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  const { system, isReady } = useDesignSystem(designSystemId)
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
