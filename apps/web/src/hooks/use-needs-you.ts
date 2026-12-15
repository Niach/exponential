import { useCallback, useMemo, useRef } from "react"
import { isGroupChatRoot } from "@/lib/group-chat"
import { useNavigate } from "@tanstack/react-router"
import { needsYou, type NeedsYouMessageInput, type NeedsYouRow, type NeedsYouSessionInput } from "@exp/domain-contract/needs-you"
import { needsYouCounts } from "@exp/domain-contract/nav-badges"
import { chatAskRow } from "@exp/domain-contract/session-tree"
import type { NeedsYouEntry } from "@exp/ui"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import { messageCollection, sessionCollection } from "@/lib/collections"
import { useKeyVersion } from "@/lib/enet/use-key-holder"
import { useNow } from "@/hooks/use-now"
import { useAgents, useDigestMessages, useSessionTitles, useTeamSessions } from "@/hooks/use-session-tree"
import { useGroupChatIds, useTeamAgentRows } from "@/hooks/use-agent-row"
import { sessionTarget } from "@/lib/session-back"
import { useInstallTrust } from "@/lib/enet/use-install-trust"
import { keyMessageRows, toTreeMessages, type SessionRow, type SyncedMessageRow, type TreeMessage } from "@/lib/session-tree"

// #FEED-191 NEEDS YOU (fixtures/needs-you.json): every plan and question
// waiting on the viewer (#EXP-2776: never a PR), the contract's `needsYou()`
// over the team's conversation DIGESTS (never a transcript: EXP-1380) and
// sessions. A session is named by THE session title (the chat list's), an agent conversation by its
// agent.

const iso = (value: unknown): string => {
  const at = value instanceof Date ? value : new Date(value as string)
  return Number.isNaN(at.getTime()) ? new Date(0).toISOString() : at.toISOString()
}

const isWaitingKind = (card: { kind?: unknown } | null | undefined) =>
  card?.kind === `plan` || card?.kind === `question` || card?.kind === `ask`

/** #EXP-2027: a Needs you row of the team-less page, with its team (null =
 *  the viewer's Assistant's, whose home is their personal team). */
export type CrossTeamNeedsYouRow = NeedsYouRow & { teamId: string | null }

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
  const now = useNow(60_000).getTime()
  const inputs = useMemo(() => waitingInputs(messages), [messages])
  const groupChatIds = useGroupChatIds()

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
    return [...ids]
      .sort()
      .map((id) => byId.get(id))
      .filter((row): row is SessionRow => row !== undefined)
  }, [inputs, byId])
  const { titles } = useSessionTitles(titled)

  const rows = useMemo(() => {
    const agentNames = new Map(agents.map((agent) => [agent.agentId, agent.name]))
    const nameOf = (row: SessionRow) =>
      (row.agentId ? agentNames.get(row.agentId) : undefined) ?? titles.get(row.id) ?? row.title ?? ``
    return crossTeamRows({
      teamIds,
      sessions,
      nameOf,
      messages: inputs,
      now,
      me: me ?? null,
      groupChatIds,
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessions, agents, titles, inputs, now, me, key, groupChatIds])

  return { rows, isReady: sessionsReady && digestsReady }
}

/** The digest messages that can wait on the viewer (plans, questions). */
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

/** The Needs you rows, pure: `needsYou()` over the sessions and their
 *  waiting messages. */
export function needsYouListRows(input: {
  sessions: readonly SessionRow[]
  nameOf: (row: SessionRow) => string
  messages: readonly NeedsYouMessageInput[]
  now: number
  me: string | null
  /** #EXP-1990: the team agents' group chats (they count for every member). */
  groupChatIds?: readonly string[]
}): NeedsYouRow[] {
  const { sessions, now, me } = input
  const sessionInputs: NeedsYouSessionInput[] = sessions.map((row) => ({
    id: row.id,
    rootId: row.rootId ?? row.id,
    name: input.nameOf(row),
    status: row.status,
    agentId: row.agentId ?? null,
    userId: row.userId ?? null,
  }))
  return needsYou({
    now,
    me,
    sessions: sessionInputs,
    messages: [...input.messages],
    groupChatIds: input.groupChatIds,
  })
}

/** nav-badges.json NEEDS YOU: THE rows over every member team and the
 *  Assistant's home in ONE read (an ask mirrored into the Assistant's chat is
 *  its origin's row), each with its session's team (null = the Assistant's). */
export function crossTeamRows(input: {
  teamIds: readonly string[]
  /** Every member team's sessions and the Assistant's home's. */
  sessions: readonly SessionRow[]
  nameOf: (row: SessionRow) => string
  messages: readonly NeedsYouMessageInput[]
  now: number
  me: string | null
  groupChatIds: readonly string[]
}): CrossTeamNeedsYouRow[] {
  const { teamIds, sessions, ...shared } = input
  const teamOf = new Map(sessions.map((row) => [row.id, row.teamId]))
  return needsYouListRows({ ...shared, sessions }).map((row): CrossTeamNeedsYouRow => {
    const teamId = teamOf.get(row.sessionId)
    return { ...row, teamId: teamId && teamIds.includes(teamId) ? teamId : null }
  })
}

/** #EXP-2779 (needs-you.json LIST): the rows with their full cards. A card
 *  already answered (its digest lags) is no entry. */
export function needsYouEntries<Row extends NeedsYouRow>(
  rows: readonly Row[],
  messages: readonly TreeMessage[],
  isReady: boolean
): NeedsYouEntry<Row>[] {
  const byId = new Map(messages.map((message) => [message.id, message]))
  return rows.flatMap((row) => {
    const message = byId.get(row.messageId)
    if (!message) return [{ row, card: null, loading: !isReady }]
    if (message.answeredAt !== null) return []
    return [{ row, card: chatAskRow(message) }]
  })
}

/** THE list's entries: each row's ONE message, never a transcript. */
export function useNeedsYouEntries<Row extends NeedsYouRow>(rows: readonly Row[]): NeedsYouEntry<Row>[] {
  const key = rows.map((row) => row.messageId).sort().join(`,`)
  const { data, isReady } = useLiveQuery(
    (query) =>
      key === `` ? undefined : query.from({ messages: messageCollection }).where(({ messages }) => inArray(messages.id, key.split(`,`)))
  )
  const keyVersion = useKeyVersion()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const messages = useMemo(() => toTreeMessages(keyMessageRows((data ?? []) as SyncedMessageRow[])), [data, keyVersion])
  // A changed id set re-reads every card: the ones already drawn stay (an
  // open answer field keeps its focus) until the new set is in.
  const held = useRef<readonly TreeMessage[]>([])
  return useMemo(() => {
    const read = isReady ? messages : [...held.current, ...messages]
    held.current = read
    return needsYouEntries(rows, read, isReady)
  }, [rows, messages, isReady])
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
      now,
      me: me ?? null,
      groupChatIds,
    })
    const counts = needsYouCounts({ rows, teams: teamIds, installs })
    return { total: counts.total }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessions, inputs, now, me, teamIds.join(`,`), groupChatIds, installs])
}

/** Where a row opens, pure (fixture `opens`): a plan = plan-page.json's deep
 *  link, which lands on the Plan tab of its chat; a card = its CHAT's
 *  Conversation (a child's card surfaces there too) with `?card=`, which
 *  scrolls to it the way THE waiting chip does. */
export function needsYouDestination(
  row: Pick<NeedsYouRow, `messageId` | `sessionId` | `rootId` | `opens`>,
  teamSlug: string,
  lookup: Parameters<typeof sessionTarget>[1],
  me: string | null
): { to: string; params: Record<string, string>; search?: { card: string } } {
  if (row.opens === `plan`) {
    return {
      to: `/t/$teamSlug/sessions/$sessionId/plan/$messageId`,
      params: { teamSlug, sessionId: row.sessionId, messageId: row.messageId },
    }
  }
  const target = sessionTarget(row.rootId, lookup, me, isGroupChatRoot)
  const search = { search: { card: row.messageId } }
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
