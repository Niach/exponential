import { usePrompts } from "@/hooks/use-prompts"
import { PromptsListBand } from "@/components/team/prompts-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// NEW-2: the team's prompts as one band; a row opens the prompt's page.
// Member-readable; "New prompt" is owner-only.
export function SettingsPromptsIndex({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  const { prompts, isReady } = usePrompts(team?.id)
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isMember}>
      {team && isReady && (
        <PromptsListBand team={team} isOwner={permissions.isOwner} prompts={prompts} />
      )}
    </SettingsSectionGuard>
  )
}
