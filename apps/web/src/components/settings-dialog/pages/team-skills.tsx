import { useSkills } from "@/hooks/use-skills"
import { SkillsListBand } from "@/components/team/skills-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// #EXP-1659: the team's skills as one band; a row opens the skill's page.
// Member-readable; "New skill" and the row menus are owner-only.
export function SettingsSkillsIndex({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  const { skills, isReady } = useSkills(team?.id)
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isMember}>
      {team && (
        <SkillsListBand team={team} isOwner={permissions.isOwner} skills={skills} isReady={isReady} />
      )}
    </SettingsSectionGuard>
  )
}
