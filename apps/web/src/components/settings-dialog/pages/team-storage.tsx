import { TeamStorageSection } from "@/components/team/storage-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


export function SettingsStorage({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)

  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isOwner}>
      {team && <TeamStorageSection team={team} teamSlug={teamSlug} />}
    </SettingsSectionGuard>
  )
}
