import { TeamStatusesSection } from "@/components/team/statuses-section"
import { useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


export function SettingsStatuses({ teamSlug }: SettingsPageProps) {
  const { team } = useSettingsPage(teamSlug)

  if (!team) return null
  return <TeamStatusesSection teamId={team.id} />
}
