import type { Board, Team } from "@/db/schema"
import { useMemberTeams } from "@/components/home/use-member-teams"
import { useSession } from "@/hooks/use-session"
import { useBoardsForTeams } from "@/hooks/use-team-data"

/** #EXP-2269: where an issue can move: every board of every member team. */
export function useMoveTargets(): { teams: Team[]; boards: Board[] } {
  const { data: session } = useSession()
  const { teams, teamIds } = useMemberTeams(session?.user?.id)
  const { boards } = useBoardsForTeams(teamIds)
  return { teams, boards }
}
