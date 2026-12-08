import { TeamIssuesSection } from "@/components/team/issues-section"
import { useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"

// EXP-630: the Issues settings page (estimate scale + PR automation);
// Labels and Statuses hang under it in the nav. Member-visible like them —
// the PR automation pickers are member-managed, the scale owner-only.

export function SettingsIssues({ teamSlug }: SettingsPageProps) {
  const { team, permissions } = useSettingsPage(teamSlug)

  if (!team) return null
  return <TeamIssuesSection team={team} canEdit={permissions.canManageTeam} />
}
