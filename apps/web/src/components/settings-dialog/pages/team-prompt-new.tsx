import { PromptSettingsPage } from "@/components/team/prompts-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// NEW-2: "New prompt" = the prompt page in CREATE mode — every field local
// until "Create prompt", then the page becomes the new prompt's. Owner-only.
export function SettingsNewPrompt({ teamSlug }: SettingsPageProps) {
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isOwner}>
      {team && <PromptSettingsPage team={team} prompt={null} isOwner />}
    </SettingsSectionGuard>
  )
}
