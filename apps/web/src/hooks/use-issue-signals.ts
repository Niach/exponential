import { useCallback, useMemo } from "react"
import { useNavigate } from "@tanstack/react-router"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { issueSignals, type IssueSignal, type IssueSignalInput, type IssueSignalWaiting } from "@exp/domain-contract/issue-signal"
import type { SyncedRepository } from "@/db/schema"
import {
  pullRequestCollection,
  pullRequestIssueCollection,
  repositoryCollection,
  sessionCollection,
  sessionIssueCollection,
} from "@/lib/collections"
import { useCrossTeamNeedsYou, useOpenNeedsYouIn, type CrossTeamNeedsYouRow } from "@/hooks/use-needs-you"
import type { SessionRow } from "@/lib/session-tree"

// #EXP-2974 (issue-signal.json): what an issue LIST says about its rows, read
// ONCE per list (never per row): the viewer's own Needs you rows, the session
// links and the team's pull requests, all synced and viewer-authorized.

export type IssueWaitingRow = CrossTeamNeedsYouRow & IssueSignalWaiting

const NO_TEAMS: readonly string[] = []

/** The team's Needs you rows (and the Assistant's), each saying whether its
 *  chat is an agent's conversation. */
export function useIssueWaiting(teamId: string | undefined, me: string | null | undefined): IssueWaitingRow[] {
  const teamIds = useMemo(() => (teamId ? [teamId] : NO_TEAMS), [teamId])
  const { rows } = useCrossTeamNeedsYou(teamIds, me)
  return useMemo(
    () =>
      rows.map((row) => ({
        ...row,
        conversation: Boolean((sessionCollection.get(row.rootId) as SessionRow | undefined)?.agentId),
      })),
    [rows]
  )
}

export interface IssueSignals {
  byIssue: Readonly<Record<string, IssueSignal>>
  /** Opens the decision or the checks; false = the issue itself is the target. */
  open: (issueId: string) => boolean
}

export function useIssueSignals(
  team: { id: string; slug: string } | null | undefined,
  me: string | null | undefined
): IssueSignals {
  const teamId = team?.id
  const teamSlug = team?.slug
  const waiting = useIssueWaiting(teamId, me)
  const { data: links } = useLiveQuery((query) => (teamId ? query.from({ l: sessionIssueCollection }) : undefined))
  const { data: pulls } = useLiveQuery((query) =>
    teamId ? query.from({ p: pullRequestCollection }).where(({ p }) => eq(p.teamId, teamId)) : undefined
  )
  const { data: pullLinks } = useLiveQuery((query) =>
    teamId ? query.from({ l: pullRequestIssueCollection }) : undefined
  )
  const byIssue = useMemo(
    () =>
      issueSignals({
        waiting,
        links: (links ?? []) as IssueSignalInput[`links`],
        pullRequests: (pulls ?? []).map((pr) => ({
          id: pr.id,
          number: pr.number,
          state: pr.state,
          checksState: pr.checksState,
          createdAt: new Date(pr.createdAt).toISOString(),
        })),
        pullRequestIssues: (pullLinks ?? []) as IssueSignalInput[`pullRequestIssues`],
      }),
    [waiting, links, pulls, pullLinks]
  )
  const navigate = useNavigate()
  const openRow = useOpenNeedsYouIn(me)
  const open = useCallback(
    (issueId: string) => {
      const target = byIssue[issueId]?.target
      if (!target || !teamSlug) return false
      if (target.kind === `card`) {
        const row = waiting.find((entry) => entry.messageId === target.messageId)
        if (row) openRow(row, teamSlug)
        return row !== undefined
      }
      if (target.kind !== `pull`) return false
      const pr = pullRequestCollection.get(target.pullRequestId)
      const repo = pr?.repositoryId
        ? (repositoryCollection.get(pr.repositoryId) as SyncedRepository | undefined)
        : undefined
      if (!pr || !repo) return false
      void navigate({
        to: `/t/$teamSlug/repos/$name`,
        params: { teamSlug, name: repo.slug },
        search: { tab: `pulls`, pr: pr.number },
      })
      return true
    },
    [byIssue, waiting, openRow, navigate, teamSlug]
  )
  return useMemo(() => ({ byIssue, open }), [byIssue, open])
}
