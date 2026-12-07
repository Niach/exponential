import { TeamLabelsSection } from "@/components/team/labels-section"
import { useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


export function SettingsLabels({ teamSlug }: SettingsPageProps) {
  const { team } = useSettingsPage(teamSlug)

  if (!team) return null
  return <TeamLabelsSection teamId={team.id} />
}
