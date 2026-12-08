import { TeamRepositoriesSection } from "@/components/team/repositories-section"
import { useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// Member-visible since EXP-557 (per-user sharing): every member manages their
// own GitHub connection and the repos they shared here. Row-level rights
// (remove, branch pin, stale-account disconnect) are gated inside the section.
export function SettingsRepositories({ teamSlug }: SettingsPageProps) {
  const { session, team, permissions } = useSettingsPage(teamSlug)

  return (
    <>
      {team && (
        <TeamRepositoriesSection
          teamId={team.id}
          currentUserId={session?.user?.id}
          isOwner={permissions.isOwner}
        />
      )}
    </>
  )
}
