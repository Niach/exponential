import { TeamImportSection } from "@/components/team/import-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


export function SettingsImport({ teamSlug }: SettingsPageProps) {
  const { session, team, permissions, resolved } = useSettingsPage(teamSlug)

  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isOwner}>
      {team && session?.user && (
        <TeamImportSection team={team} teamSlug={teamSlug} userId={session.user.id} />
      )}
    </SettingsSectionGuard>
  )
}
