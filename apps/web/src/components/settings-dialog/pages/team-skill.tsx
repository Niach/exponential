import { useEffect } from "react"
import { useNavigate } from "@tanstack/react-router"
import { useSkills } from "@/hooks/use-skills"
import { SkillSettingsPage } from "@/components/team/skills-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// #EXP-1659: one skill's page, fed the LIVE synced row (the body comes from
// `skills.get`); a skill deleted out from under it lands on the list.
// Members read it; the owner-only controls are hidden inside.
export function SettingsSkill({ teamSlug, sub }: SettingsPageProps) {
  const skillId = sub ?? ``
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  const { skills, isReady } = useSkills(team?.id)
  const skill = skills.find((row) => row.id === skillId) ?? null
  const navigate = useNavigate()

  useEffect(() => {
    if (!isReady || !team || skill) return
    void navigate({ to: `/t/$teamSlug/settings/skills`, params: { teamSlug }, replace: true })
  }, [isReady, navigate, skill, team, teamSlug])

  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isMember}>
      {team && skill && (
        <SkillSettingsPage team={team} skill={skill} isOwner={permissions.isOwner} />
      )}
    </SettingsSectionGuard>
  )
}
