import { TeamWidgetSection } from "@/components/team/widget-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


export function SettingsWidget({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)

  return (
    <SettingsSectionGuard
      resolved={resolved}
      allowed={permissions.canManageWidgets}
    >
      {team && <TeamWidgetSection team={team} />}
    </SettingsSectionGuard>
  )
}
