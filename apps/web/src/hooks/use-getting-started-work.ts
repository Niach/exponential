import { useMemo } from "react"
import { and, eq, inArray, isNull, useLiveQuery } from "@tanstack/react-db"
import { issueCollection, sessionCollection } from "@/lib/collections"
import type { SessionRow } from "@/lib/session-tree"
import { useTeamBoards } from "@/hooks/use-team-data"
import { useSessionTitles } from "@/hooks/use-session-tree"
import type { GettingStartedWork } from "@/components/getting-started/getting-started-model"
import type { Issue } from "@/db/schema"

export interface GettingStartedWorkItem {
  kind: GettingStartedWork
  /** null while the row or its title has not synced. */
  title: string | null
  open: { sessionId: string } | { boardId: string; identifier: string } | null
}

/** #EXP-2973: the team's FIRST session (or issue), the row the block leads
 *  with. Read only where the block is mounted. */
export function useGettingStartedWork(
  teamId: string,
  work: GettingStartedWork | null
): GettingStartedWorkItem | null {
  const { data: sessionRows } = useLiveQuery((query) =>
    work === `session`
      ? query
          .from({ sessions: sessionCollection })
          .where(({ sessions }) =>
            and(eq(sessions.teamId, teamId), isNull(sessions.parentId), isNull(sessions.agentId), isNull(sessions.appId))
          )
          .orderBy(({ sessions }) => sessions.createdAt)
          .orderBy(({ sessions }) => sessions.id)
          .limit(1)
      : undefined
  )
  const boards = useTeamBoards(teamId)
  const boardIds = useMemo(() => boards.filter((board) => !board.deletedAt).map((board) => board.id), [boards])
  const { data: issueRows } = useLiveQuery((query) =>
    work === `issue`
      ? query
          .from({ issues: issueCollection })
          .where(({ issues }) => inArray(issues.boardId, boardIds))
          .orderBy(({ issues }) => issues.createdAt)
          .orderBy(({ issues }) => issues.id)
          .limit(1)
      : undefined
  )
  const session = work === `session` ? ((sessionRows ?? [])[0] as SessionRow | undefined) : undefined
  const { titles } = useSessionTitles(session ? [session] : [])
  if (work === null) return null
  if (work === `session`) {
    return {
      kind: work,
      title: session ? (titles.get(session.id) ?? null) : null,
      open: session ? { sessionId: session.id } : null,
    }
  }
  const issue = (issueRows ?? [])[0] as Issue | undefined
  return {
    kind: work,
    title: issue?.title ?? null,
    open: issue ? { boardId: issue.boardId, identifier: issue.identifier } : null,
  }
}
