import { SkillSettingsPage } from "@/components/team/skills-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// #EXP-1659: "New skill" = the skill page in CREATE mode. Owner-only.
export function SettingsNewSkill({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isOwner}>
      {team && <SkillSettingsPage team={team} skill={null} isOwner />}
    </SettingsSectionGuard>
  )
}
