import { useMemo } from "react"
import { useSession } from "@/hooks/use-session"
import { isAdminUser } from "@/lib/auth/app-user"
import { useTeamUsers } from "@/hooks/use-team-data"
import type { Issue, Team } from "@/db/schema"

export interface TeamPermissions {
  isAuthed: boolean
  isMember: boolean
  isAdmin: boolean
  isModerator: boolean
  isOwner: boolean
  canCreate: boolean
  canMutateIssue: (issue: Pick<Issue, `creatorId`>) => boolean
  // Capability contract mirrored by the native clients. Server mapping:
  //   canManageTeam    = owner (teams.update/delete)
  //   canDeleteBoard   = owner (boards.delete)
  //   canManageMembers = owner (assertCanManageMembers)
  //   canManageWidgets = owner (widgets.create/update/delete/list)
  // EXP-557: instance admins get NO team-capability bypass (admin = console
  // access only), and repo management is no longer a role capability — every
  // member connects/manages their OWN repos (sharer-or-owner per row), so
  // `canManageRepos` is gone.
  // `admin` is the global/instance admin (session), not a team role —
  // team roles are only owner/member.
  canManageTeam: boolean
  canDeleteBoard: boolean
  canManageMembers: boolean
  canManageWidgets: boolean
}

export function useTeamPermissions(
  team: Team | null | undefined
): TeamPermissions {
  const { data: session } = useSession()
  const { members } = useTeamUsers(team?.id)

  const currentUserId = session?.user?.id
  const isAuthed = Boolean(currentUserId)
  const isAdmin = Boolean(currentUserId) && isAdminUser(session?.user)

  return useMemo(() => {
    const currentMember = currentUserId
      ? members.find((m) => m.userId === currentUserId)
      : undefined
    const isMember = Boolean(currentMember)
    // v7: membership is the only capability gate (every membership is an
    // explicit invite — the public-team self-join and its moderation
    // clamp are gone). Mirrors the server's resolveTeamAccess /
    // assertIssueAccess rules exactly: non-members (including instance
    // admins) get no mutation affordances.
    const isModerator = isMember
    const canCreate = isMember
    const canMutateIssue = (_issue: Pick<Issue, `creatorId`>) => isMember

    const isOwner = currentMember?.role === `owner`
    const canManageTeam = isOwner
    const canDeleteBoard = isOwner
    const canManageMembers = isOwner
    const canManageWidgets = isOwner

    return {
      isAuthed,
      isMember,
      isAdmin,
      isModerator,
      isOwner,
      canCreate,
      canMutateIssue,
      canManageTeam,
      canDeleteBoard,
      canManageMembers,
      canManageWidgets,
    }
  }, [currentUserId, isAdmin, isAuthed, members])
}

/** Whether the viewer owns this team (false until known). */
export function useIsTeamOwner(teamId: string | null | undefined): boolean {
  const { data: session } = useSession()
  const { members } = useTeamUsers(teamId ?? undefined)
  const me = session?.user?.id
  return Boolean(me) && members.some((m) => m.userId === me && m.role === `owner`)
}
