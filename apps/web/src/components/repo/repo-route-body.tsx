import type { RepoTab } from "@exp/domain-contract/repo-page"
import { SkeletonRows } from "@exp/ui"
import { RepoPage, type RepoCodeUrl } from "@/components/repo/repo-page"
import { useTeamBySlug } from "@/hooks/use-team-data"
import { useTeamPermissions } from "@/hooks/use-team-permissions"

/** The repo page for a route: `?tab=`, or a code URL (#EXP-2227). */
export function RepoRouteBody({ teamSlug, name, tab, code, focusPr = null }: { teamSlug: string; name: string; tab: RepoTab | null; code: RepoCodeUrl | null; focusPr?: number | null }) {
  const team = useTeamBySlug(teamSlug)
  const { isOwner, isMember } = useTeamPermissions(team)
  if (!team) {
    return (
      <div className="mx-auto w-full max-w-3xl px-4 py-4">
        <SkeletonRows rowHeight={52} />
      </div>
    )
  }
  return <RepoPage teamId={team.id} teamSlug={teamSlug} name={name} tab={tab} code={code} focusPr={focusPr} isOwner={isOwner} isMember={isMember} />
}
