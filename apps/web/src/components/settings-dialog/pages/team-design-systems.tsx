import { DesignSystemsListBand } from "@/components/design-systems/design-systems-list"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// #EXP-2329 (fixtures/design-system-pages.json THE LIST): every member.
export function SettingsDesignSystems({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isMember}>
      {team && <DesignSystemsListBand teamId={team.id} teamSlug={teamSlug} />}
    </SettingsSectionGuard>
  )
}
