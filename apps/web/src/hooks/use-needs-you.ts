import { useCallback, useMemo } from "react"
import { isGroupChatRoot } from "@/lib/group-chat"
import { useNavigate } from "@tanstack/react-router"
import { needsYou, type NeedsYouMessageInput, type NeedsYouRow, type NeedsYouSessionInput } from "@exp/domain-contract/needs-you"
import { needsYouCounts } from "@exp/domain-contract/nav-badges"
import { DECISION_CARD_COPY, decisionCountsLine } from "@exp/domain-contract/decision-card"
import type { TeamMergeMode } from "@exp/domain-contract/merge-train"
import { useLiveQuery } from "@tanstack/react-db"
import { pullRequestCollection, sessionCollection, teamCollection } from "@/lib/collections"
import { useNow } from "@/hooks/use-now"
import { useAgents, useDigestMessages, useSessionTitles, useTeamSessions } from "@/hooks/use-session-tree"
import { useGroupChatIds, useTeamAgentRows } from "@/hooks/use-agent-row"
import { sessionTarget } from "@/lib/session-back"
import { useInstallTrust } from "@/lib/enet/use-install-trust"
import { type PullRequestRow, type SessionRow, type TreeMessage } from "@/lib/session-tree"

// #FEED-191 NEEDS YOU (fixtures/needs-you.json): every plan and question
// waiting on the viewer and (#EXP-1699) every PR ready to merge, the contract's
// `needsYou()` over the team's conversation DIGESTS (never a transcript:
// EXP-1380), sessions and pull requests. A session
// is named by THE session title (the chat list's), an agent conversation by its
// agent.
// #EXP-2765 (needs-you.json): a PR waiting for a person (merge-train
// `stuckRow`) is no row of its own any more: the server posts its question
// card, a plain `question` row. An `approval`-mode ready row carries its PR:
// its press is Needs approval (THE pill's confirm), never the chat.

/** A Needs you row; an `approval` ready PR's carries its PR to approve. */
export type NeedsYouListRow = NeedsYouRow & {
  approve?: PullRequestRow
}

const iso = (value: unknown): string => {
  const at = value instanceof Date ? value : new Date(value as string)
  return Number.isNaN(at.getTime()) ? new Date(0).toISOString() : at.toISOString()
}

const isWaitingKind = (card: { kind?: unknown } | null | undefined) =>
  card?.kind === `plan` || card?.kind === `question` || card?.kind === `ask`

/** #EXP-2027: a Needs you row of the team-less page, with its team (null =
 *  the viewer's Assistant's, whose home is their personal team). */
export type CrossTeamNeedsYouRow = NeedsYouListRow & { teamId: string | null }

/** #EXP-2027 (sidebar-tree.json ROOT `needs-you`): EVERY member team's Needs
 *  you rows and the
 *  viewer's Assistant's (`crossTeamRows`), newest first. */
export function useCrossTeamNeedsYou(
  teamIds: readonly string[],
  me: string | null | undefined
): { rows: CrossTeamNeedsYouRow[]; isReady: boolean } {
  const key = teamIds.join(`,`)
  const agentRows = useTeamAgentRows(teamIds, me)
  const personal = agentRows.find((agent) => !teamIds.includes(agent.teamId))?.teamId ?? null
  const scope = useMemo(
    () => (personal ? [...teamIds, personal] : [...teamIds]),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [key, personal]
  )
  const { rows: sessions, isReady: sessionsReady } = useTeamSessions(scope)
  const { agents } = useAgents(teamIds, me)
  const { messages, isReady: digestsReady } = useDigestMessages({ teamIds: scope })
  const { data: prRows } = useLiveQuery((query) => query.from({ prs: pullRequestCollection }))
  const { data: teamRows } = useLiveQuery((query) => query.from({ teams: teamCollection }))
  const now = useNow(60_000).getTime()
  const inputs = useMemo(() => waitingInputs(messages), [messages])
  const groupChatIds = useGroupChatIds()
  const pullRequests = useMemo(
    () => ((prRows ?? []) as PullRequestRow[]).filter((pr) => teamIds.includes(pr.teamId)),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [prRows, key]
  )

  const byId = useMemo(() => new Map(sessions.map((row) => [row.id, row])), [sessions])
  const titled = useMemo(() => {
    const ids = new Set<string>()
    const add = (id: unknown) => {
      const row = typeof id === `string` ? byId.get(id) : undefined
      if (!row) return
      ids.add(row.id)
      ids.add(row.rootId ?? row.id)
    }
    for (const message of inputs) {
      add(message.sessionId)
      add(message.card?.sessionId)
    }
    for (const pr of pullRequests) add(pr.rootSessionId)
    return [...ids]
      .sort()
      .map((id) => byId.get(id))
      .filter((row): row is SessionRow => row !== undefined)
  }, [inputs, pullRequests, byId])
  const { titles } = useSessionTitles(titled)

  const rows = useMemo(() => {
    const agentNames = new Map(agents.map((agent) => [agent.agentId, agent.name]))
    const nameOf = (row: SessionRow) =>
      (row.agentId ? agentNames.get(row.agentId) : undefined) ?? titles.get(row.id) ?? row.title ?? ``
    const modes = new Map(((teamRows ?? []) as { id: string; mergeMode?: string | null }[]).map((t) => [t.id, t.mergeMode]))
    const all = crossTeamRows({
      teamIds,
      sessions,
      nameOf,
      messages: inputs,
      pullRequests,
      modes,
      now,
      me: me ?? null,
      groupChatIds,
    })
    // needs-you.json across the teams: plans and questions on top, then the
    // PR rows, each group newest first.
    return all.sort(
      (left, right) =>
        Number(left.kind === `pr`) - Number(right.kind === `pr`) ||
        Date.parse(right.createdAt) - Date.parse(left.createdAt)
    )
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessions, agents, titles, inputs, pullRequests, teamRows, now, me, key, groupChatIds])

  return { rows, isReady: sessionsReady && digestsReady }
}

/** The digest messages that can wait on the viewer (plans, questions). */
/** #EXP-2293 (needs-you.json, decision-card.json): a plan row's meta =
 *  THE `N pages · M questions` line from its digest's counts. */
function planCountsMeta(messages: readonly NeedsYouMessageInput[], id: string): string {
  const card = messages.find((message) => message.id === id)?.card
  const pages = typeof card?.pageCount === `number` ? card.pageCount : 0
  const questions = typeof card?.questionCount === `number` ? card.questionCount : 0
  // A legacy card has no page count: the questions part alone.
  const shaped = Array.from({ length: pages > 0 ? Math.max(pages, questions) : Math.min(questions, 1) }, (_, i) => ({
    question: i < questions ? { id: `${i}`, prompt: `` } : null,
  }))
  const line = decisionCountsLine(shaped)
  return pages > 0 || questions <= 1 ? line : `${questions} ${DECISION_CARD_COPY.counts.questions[1]}`
}

function waitingInputs(messages: readonly TreeMessage[]): NeedsYouMessageInput[] {
  return messages
    .filter((message) => isWaitingKind(message.card as { kind?: unknown } | null))
    .map((message) => ({
      id: message.id,
      sessionId: message.sessionId,
      authorSessionId: message.authorSessionId ?? null,
      body: message.body ?? ``,
      createdAt: iso(message.createdAt),
      answeredAt: message.answeredAt ? iso(message.answeredAt) : null,
      card: message.card as Record<string, unknown> | null,
    }))
}

/** ONE team's Needs you rows, pure: `needsYou()` + the
 *  approval PRs over its sessions, waiting messages and PRs. */
export function needsYouListRows(input: {
  sessions: readonly SessionRow[]
  nameOf: (row: SessionRow) => string
  messages: readonly NeedsYouMessageInput[]
  pullRequests: readonly PullRequestRow[]
  now: number
  me: string | null
  mergeMode: TeamMergeMode
  /** #EXP-1990: the team agents' group chats (they count for every member). */
  groupChatIds?: readonly string[]
}): NeedsYouListRow[] {
  const { sessions, pullRequests, now, me, mergeMode } = input
  const sessionInputs: NeedsYouSessionInput[] = sessions.map((row) => ({
    id: row.id,
    rootId: row.rootId ?? row.id,
    name: input.nameOf(row),
    status: row.status,
    agentId: row.agentId ?? null,
    userId: row.userId ?? null,
    busy: row.busy === true,
  }))
  const base = needsYou({
    now,
    me,
    sessions: sessionInputs,
    messages: [...input.messages],
    pullRequests: pullRequests.map((pr) => ({
      id: pr.id,
      rootSessionId: pr.rootSessionId ?? null,
      number: pr.number,
      title: pr.title ?? ``,
      state: pr.state,
      checksState: (pr.checksState as string | null) ?? null,
      basePullRequestId: pr.basePullRequestId ?? null,
      createdAt: iso(pr.createdAt),
    })),
    mergeMode,
    groupChatIds: input.groupChatIds,
  }).map((row) => (row.kind === `plan` ? { ...row, meta: planCountsMeta(input.messages, row.messageId) } : row))
  return withApprovals(base, pullRequests, mergeMode)
}

/** nav-badges.json NEEDS YOU: THE rows over every member team and the
 *  Assistant's home in ONE read (an ask mirrored into the Assistant's chat is
 *  its origin's row), each with its session's team (null = the Assistant's).
 *  The PR rows fold per team: the merge mode is the team's. */
export function crossTeamRows(input: {
  teamIds: readonly string[]
  /** Every member team's sessions and the Assistant's home's. */
  sessions: readonly SessionRow[]
  nameOf: (row: SessionRow) => string
  messages: readonly NeedsYouMessageInput[]
  pullRequests: readonly PullRequestRow[]
  modes: ReadonlyMap<string, string | null | undefined>
  now: number
  me: string | null
  groupChatIds: readonly string[]
}): CrossTeamNeedsYouRow[] {
  const { teamIds, sessions, pullRequests, modes, ...shared } = input
  const teamOf = new Map(sessions.map((row) => [row.id, row.teamId]))
  const decisions = needsYouListRows({ ...shared, sessions, pullRequests: [], mergeMode: `auto` }).map(
    (row): CrossTeamNeedsYouRow => {
      const teamId = teamOf.get(row.sessionId)
      return { ...row, teamId: teamId && teamIds.includes(teamId) ? teamId : null }
    }
  )
  const prs = teamIds.flatMap((teamId): CrossTeamNeedsYouRow[] => {
    const own = pullRequests.filter((pr) => pr.teamId === teamId)
    if (own.length === 0) return []
    return needsYouListRows({
      ...shared,
      sessions: sessions.filter((row) => row.teamId === teamId),
      messages: [],
      pullRequests: own,
      mergeMode: (modes.get(teamId) ?? `auto`) as TeamMergeMode,
    }).map((row) => ({ ...row, teamId }))
  })
  return [...decisions, ...prs]
}

/** #FEED-232 (nav-badges.json `needsYouCases`): the Needs you total (the
 *  entry, the OS app icon), off the shapes every member team already syncs:
 *  the page's own rows. #EXP-2666: no per-team share (the Teams tree never
 *  badges). */
export function useNeedsYouCounts(
  teamIds: readonly string[],
  me: string | null | undefined
): { total: number } {
  const agentRows = useTeamAgentRows(teamIds, me)
  const personal = agentRows.find((agent) => !teamIds.includes(agent.teamId))?.teamId ?? null
  const scope = useMemo(
    () => (personal ? [...teamIds, personal] : [...teamIds]),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [teamIds.join(`,`), personal]
  )
  const { rows: sessions } = useTeamSessions(scope)
  const { messages } = useDigestMessages({ teamIds: scope })
  const { data: prRows } = useLiveQuery((query) => query.from({ prs: pullRequestCollection }))
  const { data: teamRows } = useLiveQuery((query) => query.from({ teams: teamCollection }))
  const now = useNow(60_000).getTime()
  const inputs = useMemo(() => waitingInputs(messages), [messages])
  const groupChatIds = useGroupChatIds()
  // #EXP-1950: the installs waiting for approval; this install waiting itself
  // lists none.
  const installTrust = useInstallTrust()
  const installs = installTrust.status === `waiting` ? 0 : installTrust.rows.length
  return useMemo(() => {
    const rows = crossTeamRows({
      teamIds,
      sessions,
      nameOf: () => ``,
      messages: inputs,
      pullRequests: (prRows ?? []) as PullRequestRow[],
      modes: new Map(((teamRows ?? []) as { id: string; mergeMode?: string | null }[]).map((t) => [t.id, t.mergeMode])),
      now,
      me: me ?? null,
      groupChatIds,
    })
    const counts = needsYouCounts({ rows, teams: teamIds, installs })
    return { total: counts.total }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessions, inputs, prRows, teamRows, now, me, teamIds.join(`,`), groupChatIds, installs])
}

/** #EXP-1710: in `approval` mode a ready PR row (kind `pr`) carries
 *  its PR, whose press asks THE pill's Needs approval confirm. */
export function withApprovals(
  rows: readonly NeedsYouListRow[],
  pullRequests: readonly PullRequestRow[],
  mergeMode: TeamMergeMode
): NeedsYouListRow[] {
  if (mergeMode !== `approval`) return rows as NeedsYouListRow[]
  const byId = new Map(pullRequests.map((pr) => [pr.id, pr]))
  return rows.map((row) => {
    const pr = row.kind === `pr` ? byId.get(row.messageId) : undefined
    return pr ? { ...row, approve: pr } : row
  })
}

/** Where a row opens, pure (fixture `opens`): a plan = plan-page.json's deep
 *  link, which lands on the Plan tab of its chat; a card = its CHAT's
 *  Conversation (a child's card surfaces there too) with `?card=`, which
 *  scrolls to it the way THE waiting chip does; a PR = the Results tab, which
 *  holds the PR block; `chat` = an agent conversation, which has no such tab. */
export function needsYouDestination(
  row: Pick<NeedsYouRow, `messageId` | `sessionId` | `rootId` | `opens`>,
  teamSlug: string,
  lookup: Parameters<typeof sessionTarget>[1],
  me: string | null
): { to: string; params: Record<string, string>; search?: { card: string } | { tab: `results` } } {
  if (row.opens === `plan`) {
    return {
      to: `/t/$teamSlug/sessions/$sessionId/plan/$messageId`,
      params: { teamSlug, sessionId: row.sessionId, messageId: row.messageId },
    }
  }
  const target = sessionTarget(row.rootId, lookup, me, isGroupChatRoot)
  const search =
    row.opens === `card`
      ? { search: { card: row.messageId } }
      : row.opens === `results`
        ? { search: { tab: `results` as const } }
        : {}
  if (target.to === `agent`) {
    return { to: `/t/$teamSlug/agents/$agentId`, params: { teamSlug, agentId: target.agentId }, ...search }
  }
  if (target.to === `chat`) {
    return { to: `/t/$teamSlug/sessions/$sessionId`, params: { teamSlug, sessionId: target.chatId }, ...search }
  }
  return { to: `/t/$teamSlug/sessions/$sessionId`, params: { teamSlug, sessionId: target.sessionId } }
}

/** #EXP-2027: opens a row in the team it names (the team-less page). */
export function useOpenNeedsYouIn(me: string | null | undefined): (row: NeedsYouRow, teamSlug: string) => void {
  const navigate = useNavigate()
  return useCallback(
    (row, teamSlug) =>
      void navigate(
        needsYouDestination(
          row,
          teamSlug,
          (id) => sessionCollection.get(id) as SessionRow | undefined,
          me ?? null
        ) as never
      ),
    [navigate, me]
  )
}
