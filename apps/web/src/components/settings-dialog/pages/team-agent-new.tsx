import { AgentSettingsPage } from "@/components/team/agents-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// EXP-1293: "New agent" = the agent page in CREATE mode — every field local
// until "Create agent" sends `agents.create`, then the page becomes the new
// agent's. Owner-only.
export function SettingsNewAgent({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isOwner}>
      {team && <AgentSettingsPage team={team} agent={null} isOwner />}
    </SettingsSectionGuard>
  )
}
