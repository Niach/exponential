import { TRPCError } from "@trpc/server"
import { and, eq, inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, issues, prompts, repositories, teams } from "@/db/schema"
import { getUserTeamIds } from "@/lib/auth/membership"
import { boardVisible, issueVisible } from "@/lib/board-visibility"
import { resolveIssueReference } from "@/lib/issue-resolver"

// #FEED-341 (eagent tree.json, emcp elicitation.json `teamPick.implied`): a
// NEW ROOT that names no team takes the one its repository, issues and
// prompt name. Only the caller's own teams count (a foreign row names none:
// the start refuses it as before); several = real ambiguity, refused with
// the teams by name. Nothing named = the old default (the caller's team).

export interface RootTeamNames {
  repositoryId?: string | null
  /** Issue ids or identifiers (`EXP-12`); an unknown one names nothing. */
  issueIds?: readonly string[] | null
  promptId?: string | null
}

/** The distinct teams of the caller's that what a new root names belongs to. */
export async function namedRootTeams(userId: string, input: RootTeamNames): Promise<string[]> {
  if (!input.repositoryId && !input.issueIds?.length && !input.promptId) return []
  const member = await getUserTeamIds(userId)
  if (member.length === 0) return []
  const found = new Set<string>()
  if (input.repositoryId) {
    const [row] = await db
      .select({ teamId: repositories.teamId })
      .from(repositories)
      .where(and(eq(repositories.id, input.repositoryId), inArray(repositories.teamId, member)))
      .limit(1)
    if (row) found.add(row.teamId)
  }
  if (input.issueIds?.length) {
    const ids = (
      await Promise.all(input.issueIds.map((ref) => resolveIssueReference(userId, ref).catch(() => null)))
    ).filter((id): id is string => !!id)
    if (ids.length > 0) {
      const rows = await db
        .selectDistinct({ teamId: boards.teamId })
        .from(issues)
        .innerJoin(boards, eq(boards.id, issues.boardId))
        .where(and(inArray(issues.id, [...new Set(ids)]), inArray(boards.teamId, member), boardVisible(), issueVisible()))
      for (const row of rows) found.add(row.teamId)
    }
  }
  if (input.promptId) {
    const [row] = await db
      .select({ teamId: prompts.teamId })
      .from(prompts)
      .where(and(eq(prompts.id, input.promptId), inArray(prompts.teamId, member)))
      .limit(1)
    if (row) found.add(row.teamId)
  }
  return [...found]
}

/** The team a new root without `teamId` takes from what it names: one =
 *  that team, none = undefined (the caller's default), several = refused. */
export async function impliedRootTeam(userId: string, input: RootTeamNames): Promise<string | undefined> {
  const named = await namedRootTeams(userId, input)
  if (named.length <= 1) return named[0]
  throw new TRPCError({ code: `BAD_REQUEST`, message: await ambiguousRootTeamMessage(named) })
}

export async function ambiguousRootTeamMessage(teamIds: readonly string[]): Promise<string> {
  const rows = await db.select({ name: teams.name }).from(teams).where(inArray(teams.id, [...teamIds]))
  const names = rows.map((row) => row.name).sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
  return `The repository, issues and prompt belong to different teams (${names.join(`, `)}): pass teamId`
}
