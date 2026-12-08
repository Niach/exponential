import { TeamMembersSection } from "@/components/team/members-section"
import { useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


export function SettingsMembers({ teamSlug }: SettingsPageProps) {
  const { session, team, members, userMap, permissions } =
    useSettingsPage(teamSlug)

  return (
    <TeamMembersSection
      members={members}
      userMap={userMap}
      currentUserId={session?.user?.id}
      canManageMembers={permissions.canManageMembers}
      teamId={team?.id}
      showInvite={permissions.canManageMembers}
    />
  )
}
