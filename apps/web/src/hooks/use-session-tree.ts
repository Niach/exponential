import { createContext, createElement, useContext, useEffect, useMemo, useSyncExternalStore, type ReactNode } from "react"
import { openDigestMessages } from "@/lib/enet/sealed-open"
import { useKeyVersion } from "@/lib/enet/use-key-holder"
import { recordMessages } from "@/lib/chat-store/client"
import { and, eq, inArray, useLiveQuery } from "@tanstack/react-db"
import { useTeamAgentRows } from "@/hooks/use-agent-row"
import {
  issueCollection,
  issueRelationCollection,
  messageCollection,
  pullRequestCollection,
  pullRequestIssueCollection,
  sessionCollection,
  sessionIssueCollection,
  sessionReadsCollection,
  agentCollection,
} from "@/lib/collections"
import { waitingTitle } from "@exp/domain-contract/install-trust"
import { sessionTitles as derivedTitles } from "@exp/domain-contract/session-title"
import { installWaits } from "@/lib/enet/use-install-trust"
import { CHATS_TRANSCRIPT, digestMessages, type ConversationDigest } from "@exp/domain-contract/chats"
import { useNow } from "@/hooks/use-now"
import { teamScopeIds } from "@/lib/team-scope"
import { peekSharedLiveQuery, sharedLiveQuery } from "@/lib/shared-live-query"
import { preloadSessionTree, useSessionRowsLoad, useSessionTreeLoad } from "@/lib/session-children"
import {
  buildSessionChat,
  keyMessageRows,
  listAgents,
  type AgentLike,
  partitionChats,
  sessionCard,
  toTreeIssue,
  toTreeMessages,
  toTreePullRequest,
  toTreeSession,
  toTreeSessionIssue,
  treeOrder,
  type AgentRow,
  type MessageRow,
  type PullRequestRow,
  type SessionCard,
  type SessionIssueRow,
  type SessionRow,
  type SessionChatView,
  type SyncedMessageRow,
  type ChatsListGroup,
  type TreeIssue,
  type TreeMessage,
  type TreeSession,
  type TreeSessionIssue,
  type TreeSessionRead,
  sessionWaitingOf,
} from "@/lib/session-tree"

// EXP-1293 (web): ONE read layer over the session-tree shapes.
// Every screen (Chats, the rail's Agents + Running, a chat, an agent's
// channel, a session, an issue's Chats row) reads through these, and the
// view models are the contract's (fixture-locked ×4).

// #PERF-26: a synced row object is immutable (a change replaces it), so its
// tree form and its digest's messages are kept per object: a list over
// thousands of sessions maps only the rows a change touched, not every row
// on every streamed message. A key arriving (`keyVersion`) re-opens them.
const treeForms = new WeakMap<object, { keys: number; tree: TreeSession }>()
function treeSessionOf(row: SessionRow, keys: number): TreeSession {
  const hit = treeForms.get(row)
  if (hit && hit.keys === keys) return hit.tree
  const tree = toTreeSession(row)
  treeForms.set(row, { keys, tree })
  return tree
}
const openedDigests = new WeakMap<object, { id: string; keys: number; messages: TreeMessage[] }>()
function digestMessagesOf(id: string, digest: unknown, keys: number): TreeMessage[] {
  if (!digest || typeof digest !== `object`) return []
  const hit = openedDigests.get(digest)
  if (hit && hit.id === id && hit.keys === keys) return hit.messages
  const messages = openDigestMessages(id, digestMessages(id, digest as ConversationDigest), rootOfSession)
  openedDigests.set(digest, { id, keys, messages })
  return messages
}

interface TeamSessions {
  rows: SessionRow[]
  tree: TreeSession[]
  isReady: boolean
}

/** #PERF-26: the app layout's ONE read of every member team's sessions. */
interface TeamSessionsSource extends TeamSessions {
  teamIds: ReadonlySet<string>
  /** The key version the tree forms were opened with. */
  keys: number
}

const TeamSessionsContext = createContext<TeamSessionsSource | null>(null)

/** One team scope's live query over the sessions (raw + tree form). */
function useOwnTeamSessions(teamIds: readonly string[]): TeamSessions & { keys: number } {
  const key = teamIds.join(`,`)
  const { data, isReady } = useLiveQuery(
    (query) =>
      teamIds.length > 0
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => inArray(sessions.teamId, [...teamIds]))
        : undefined
  )
  // EXP-1459: titles re-open when a tree key arrives.
  const keyVersion = useKeyVersion()
  return useMemo(() => {
    const rows = (data ?? []) as SessionRow[]
    return {
      rows,
      tree: rows.map((row) => treeSessionOf(row, keyVersion)),
      isReady: teamIds.length > 0 && isReady,
      keys: keyVersion,
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [data, isReady, key, keyVersion])
}

/**
 * #PERF-26: every list under the app layout (the sidebar, the work tabs,
 * the Assistant, a chat's Results, the Needs you counts…) read the same
 * sessions through its OWN live query, each mapping every row again: a
 * navigation mounted a dozen of them, and every synced row re-ran them all.
 * The layout now reads every member team's sessions once; `useTeamSessions`
 * of any covered scope is a slice of it (the same arrays for the whole
 * scope), and only a scope outside it runs its own query.
 */
export function TeamSessionsProvider({ teamIds, children }: { teamIds: readonly string[]; children: ReactNode }) {
  const ids = teamScopeIds(teamIds)
  const own = useOwnTeamSessions(ids)
  const key = ids.join(`,`)
  const value = useMemo<TeamSessionsSource | null>(
    () => (ids.length > 0 ? { ...own, teamIds: new Set(ids) } : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [own, key]
  )
  return createElement(
    TeamSessionsContext.Provider,
    { value },
    createElement(TitleContextHost, { teamIds: ids, children: createElement(ChatsListHost, { teamIds: ids, children }) })
  )
}

const NO_TEAM_IDS: readonly string[] = []
const slices = new WeakMap<TeamSessionsSource, Map<string, TeamSessions>>()

/** The provider's rows of `teamIds` (all of them = the provider's own
 *  arrays), one object per scope for every reader. */
function sliceOf(source: TeamSessionsSource, teamIds: readonly string[]): TeamSessions {
  if (teamIds.length === source.teamIds.size) return source
  const key = teamIds.join(`,`)
  let byKey = slices.get(source)
  if (!byKey) slices.set(source, (byKey = new Map()))
  const hit = byKey.get(key)
  if (hit) return hit
  const wanted = new Set(teamIds)
  const rows: SessionRow[] = []
  const tree: TreeSession[] = []
  source.rows.forEach((row, index) => {
    if (!wanted.has(row.teamId)) return
    rows.push(row)
    tree.push(source.tree[index]!)
  })
  const slice = { rows, tree, isReady: source.isReady }
  byKey.set(key, slice)
  return slice
}

/** The provider when it holds every one of `teamIds`, else null. */
function useCoveringSource(teamIds: readonly string[]): TeamSessionsSource | null {
  const source = useContext(TeamSessionsContext)
  if (!source || teamIds.length === 0) return null
  return teamIds.every((id) => source.teamIds.has(id)) ? source : null
}

/** Every synced session of the team(s) (roots + children), raw + tree form. */
export function useTeamSessions(teamId: string | readonly string[] | null | undefined): TeamSessions {
  const teamIds = teamScopeIds(teamId ?? undefined)
  const source = useCoveringSource(teamIds)
  // Outside the provider's scope (or without one): this scope's own query.
  const own = useOwnTeamSessions(source ? NO_TEAM_IDS : teamIds)
  if (source) return sliceOf(source, teamIds)
  return own
}

/** EXP-1316: a chat title may fall back past its issues (to the stored
 *  name, the first message) only once the shapes that could NAME an issue
 *  have reported ready: the links, then the linked issues (none linked = no
 *  wait), and the messages. Until then hosts hold the title (and the
 *  chips), so nothing flips from the request text to `Implement EXP-12`. */
export function titleShapesReady(input: {
  linksReady: boolean
  issueCount: number
  issuesReady: boolean
  messagesReady: boolean
}): boolean {
  return (
    input.linksReady && (input.issueCount === 0 || input.issuesReady) && input.messagesReady
  )
}

/** #EXP-1380: the messages the LIST reads (titles, previews, unread,
 *  rings) for the sessions of `teamIds` or of `sessionIds`, out of each
 *  session's server-kept digest (`sessions.digest`, #EXP-1730;
 *  `digestMessages`): the list never syncs a transcript, a chat's messages
 *  load when it opens. */
export function useDigestMessages(scope: {
  teamIds?: readonly string[]
  sessionIds?: readonly string[]
}): {
  messages: TreeMessage[]
  isReady: boolean
  /** The ids of the synced session rows read (a requested one missing =
   *  its row has not landed yet). */
  loaded: ReadonlySet<string>
} {
  // #PERF-26: a team scope the layout's provider holds reads its rows.
  const source = useCoveringSource(scope.teamIds ?? NO_TEAM_IDS)
  const teamIds = source ? null : (scope.teamIds ?? null)
  const sessionIds = source ? null : (scope.sessionIds ?? null)
  // #EXP-2744: an ended child's digest loads on demand.
  useSessionRowsLoad(sessionIds ?? NO_TEAM_IDS)
  const { data, isReady } = useLiveQuery(
    (query) =>
      teamIds && teamIds.length > 0
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => inArray(sessions.teamId, [...teamIds]))
            .select(({ sessions }) => ({
              id: sessions.id,
              digest: sessions.digest,
            }))
        : sessionIds && sessionIds.length > 0
          ? query
              .from({ sessions: sessionCollection })
              .where(({ sessions }) => inArray(sessions.id, [...sessionIds]))
              .select(({ sessions }) => ({
                id: sessions.id,
                digest: sessions.digest,
              }))
          : undefined
  )
  // EXP-1459: digest bodies/cards are sealed like their messages: open them
  // with the session's ROOT keys (re-run when a key arrives).
  const keyVersion = useKeyVersion()
  const own = useMemo(
    () => digestRead((data ?? []) as { id: string; digest: unknown }[], keyVersion, isReady),
    [data, keyVersion, isReady]
  )
  if (source) return sharedDigestRead(sliceOf(source, scope.teamIds!), source.keys)
  return own
}

interface DigestRead {
  messages: TreeMessage[]
  isReady: boolean
  loaded: ReadonlySet<string>
}

function digestRead(rows: readonly { id: string; digest: unknown }[], keys: number, isReady: boolean): DigestRead {
  return {
    messages: rows.flatMap((row) => digestMessagesOf(row.id, row.digest, keys)),
    isReady,
    loaded: new Set(rows.map((row) => row.id)),
  }
}

/** One digest read per provider slice, shared by every reader of it. */
const digestReads = new WeakMap<TeamSessions, DigestRead>()
function sharedDigestRead(slice: TeamSessions, keys: number): DigestRead {
  let hit = digestReads.get(slice)
  if (!hit) digestReads.set(slice, (hit = digestRead(slice.rows, keys, slice.isReady)))
  return hit
}

/** EXP-1459: a synced session's root (a row not synced yet = itself). */
function rootOfSession(sessionId: string): string {
  return (sessionCollection.get(sessionId) as SessionRow | undefined)?.rootId ?? sessionId
}

/** EXP-1316 / EXP-1341: the sessions whose title (`sessionTitle`) could
 *  still flip while the title shapes load: only those are held. A name or
 *  a stored title never flips; otherwise the links decide whether the
 *  session has OWN issues (a root's links, a child's assigned ones), which
 *  then wait for the issues; with none it waits for its first prompt (the
 *  messages). */
export function unsettledTitleRoots(input: {
  sessions: readonly Pick<TreeSession, `id` | `rootId` | `title`>[]
  sessionIssues: readonly Pick<TreeSessionIssue, `sessionId`>[]
  linksReady: boolean
  issuesReady: boolean
  messagesReady: boolean
}): Set<string> {
  // NEW-1: a session's own issues = the rows it holds (root or child alike).
  const holding = new Set(input.sessionIssues.map((link) => link.sessionId))
  const held = new Set<string>()
  for (const session of input.sessions) {
    if (session.title?.trim()) continue
    if (!input.linksReady) {
      held.add(session.id)
      continue
    }
    const ownIssues = holding.has(session.id)
    if (ownIssues) {
      if (!input.issuesReady) held.add(session.id)
      continue
    }
    if (!input.messagesReady) held.add(session.id)
  }
  return held
}

/** `sessionTitles` as this install shows them (install-trust.json `chat`). */
const sessionTitles: typeof derivedTitles = (...input) => {
  const titles = derivedTitles(...input)
  if (installWaits()) for (const [id, title] of titles) titles.set(id, waitingTitle(title, true))
  return titles
}

/** The list's rows with their titles as this install shows them. */
function shownGroups(groups: ChatsListGroup[]): ChatsListGroup[] {
  if (!installWaits()) return groups
  return groups.map((group) => ({ ...group, rows: group.rows.map((row) => ({ ...row, title: waitingTitle(row.title, true) })) }))
}

/** Blank the title of the rows in `held` (their ladder still waits on a
 *  shape); every other row keeps its title. */
export function holdTitles(
  groups: ChatsListGroup[],
  held: ReadonlySet<string>
): ChatsListGroup[] {
  if (held.size === 0) return groups
  return groups.map((group) => ({
    ...group,
    rows: group.rows.map((row) => (held.has(row.sessionId) ? { ...row, title: `` } : row)),
  }))
}

/** The issue + message context `sessionTitle` needs for a team's sessions. */
type TitleContext = ReturnType<typeof useOwnTitleContext>

const TitleContextContext = createContext<{ teamIds: ReadonlySet<string>; value: TitleContext } | null>(null)

/** #PERF-26: a scope inside the layout's provider reads the provider's
 *  context: `sessionTitle` and the hold read a session's own links and
 *  messages by id, so a superset answers every row the same. */
function useTitleContext(teamIds: readonly string[]): TitleContext {
  const shared = useContext(TitleContextContext)
  const covered = shared !== null && teamIds.length > 0 && teamIds.every((id) => shared.teamIds.has(id))
  const own = useOwnTitleContext(covered ? NO_TEAM_IDS : teamIds)
  return covered ? shared.value : own
}

function TitleContextHost({ teamIds, children }: { teamIds: readonly string[]; children: ReactNode }) {
  const own = useOwnTitleContext(teamIds)
  const key = teamIds.join(`,`)
  const value = useMemo(
    () => (teamIds.length > 0 ? { teamIds: new Set(teamIds), value: own } : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [own, key]
  )
  return createElement(TitleContextContext.Provider, { value }, children)
}

function useOwnTitleContext(teamIds: readonly string[]) {
  const { data: links, isReady: linksReady } = useLiveQuery(
    (query) =>
      teamIds.length > 0
        ? query
            .from({ links: sessionIssueCollection })
            .where(({ links }) => inArray(links.teamId, [...teamIds]))
        : undefined
  )
  // The issues shape never streams its `team_id` scope: resolve the linked
  // ids instead. #PERF-26: in memory, not as `inArray(issues.id, ids)`: that
  // predicate compares every issue with every id (thousands × hundreds on
  // each mount) and rebuilt the query whenever a link came or went.
  const issueIds = useMemo(
    () => new Set(((links ?? []) as SessionIssueRow[]).map((link) => link.issueId)),
    [links]
  )
  const { data: allIssues, isReady: issuesReady } = useLiveQuery(
    (query) =>
      issueIds.size > 0
        ? query.from({ issues: issueCollection }).select(({ issues }) => ({
            id: issues.id,
            identifier: issues.identifier,
            title: issues.title,
          }))
        : undefined
  )
  // #EXP-1380: the digests, never the transcripts (`useDigestMessages`).
  const { messages, isReady: messagesReady } = useDigestMessages({ teamIds })
  const scopedLinksReady = teamIds.length > 0 && linksReady
  const ready = titleShapesReady({
    linksReady: scopedLinksReady,
    issueCount: issueIds.size,
    issuesReady,
    messagesReady,
  })
  const issues = useMemo(
    () =>
      issueIds.size > 0
        ? ((allIssues ?? []) as TreeIssue[]).filter((issue) => issueIds.has(issue.id)).map(toTreeIssue)
        : [],
    [allIssues, issueIds]
  )
  return useMemo(
    () => ({
      sessionIssues: ((links ?? []) as SessionIssueRow[]).map(toTreeSessionIssue),
      issues,
      messages,
      ready,
      linksReady: scopedLinksReady,
      issuesReady,
      messagesReady,
    }),
    [links, issues, messages, ready, scopedLinksReady, issuesReady, messagesReady]
  )
}

/** #EXP-1876: the viewer's read marks reached their first up-to-date. */
export function useSessionReadsReady(): boolean {
  return useLiveQuery((query) => query.from({ reads: sessionReadsCollection })).isReady
}

/** EXP-1323: the viewer's read marks (`session_reads`, a per-user shape). */
export function useSessionReads(): TreeSessionRead[] {
  const { data } = useLiveQuery((query) => query.from({ reads: sessionReadsCollection }))
  return useMemo(
    () =>
      (
        (data ?? []) as {
          sessionId: string
          readAt: Date | string
          archivedAt?: Date | string | null
        }[]
      ).map((read) => ({
        sessionId: read.sessionId,
        readAt: read.readAt instanceof Date ? read.readAt.toISOString() : read.readAt,
        // #EXP-1388: the viewer's archive of the chat (chatList's `view`).
        archivedAt:
          read.archivedAt instanceof Date ? read.archivedAt.toISOString() : (read.archivedAt ?? null),
      })),
    [data]
  )
}

/**
 * The Chats list (Needs you · Running · Recent) for the ACTIVE team
 * (`teamId`; null/array = every listed team, phones band per team).
 */
export function useChatsList(teamId: string | readonly string[] | null | undefined): ChatsList {
  const teamIds = teamScopeIds(teamId ?? undefined)
  // #PERF-26: the layout's list of every member team (the sidebar, the work
  // tabs, the Chats page, the phone badge all read that scope) is derived once.
  const shared = useContext(ChatsListContext)
  const covered = shared !== null && teamIds.length > 0 && shared.key === teamIds.join(`,`)
  const own = useOwnChatsList(covered ? NO_TEAM_IDS : teamIds)
  return covered ? shared.list : own
}

interface ChatsList {
  groups: ChatsListGroup[]
  isReady: boolean
}

const ChatsListContext = createContext<{ key: string; list: ChatsList } | null>(null)

/** Provides the Chats list of the provider's whole scope (`useChatsList`). */
function ChatsListHost({ teamIds, children }: { teamIds: readonly string[]; children: ReactNode }) {
  const list = useOwnChatsList(teamIds)
  const key = teamIds.join(`,`)
  const value = useMemo(() => (teamIds.length > 0 ? { key, list } : null), [key, list, teamIds.length])
  return createElement(ChatsListContext.Provider, { value }, children)
}

function useOwnChatsList(teamIds: readonly string[]): ChatsList {
  const { tree, isReady } = useTeamSessions(teamIds)
  const context = useTitleContext(teamIds)
  const reads = useSessionReads()
  // NEW-1: Recent = the last `recent.hours`, then the last `recent.max`;
  // a minute's grain is enough for a 24 h window.
  const now = useNow(60_000)
  const nowIso = now.toISOString()
  return useMemo(() => {
    const groups = partitionChats({
      sessions: tree,
      sessionIssues: context.sessionIssues,
      issues: context.issues,
      messages: context.messages,
      teamId: null,
      reads,
      now: nowIso,
    })
    // EXP-1316: a row holds its title only while ITS ladder still waits on
    // a shape (an issue-linked row until the issues land); a row with a
    // stored title shows at once.
    const held = unsettledTitleRoots({
      sessions: tree,
      sessionIssues: context.sessionIssues,
      linksReady: context.linksReady,
      issuesReady: context.issuesReady,
      messagesReady: context.messagesReady,
    })
    return { groups: holdTitles(shownGroups(groups), held), isReady: isReady && held.size === 0 }
  }, [tree, context, isReady, reads, nowIso])
}

/** #EDE-99: the Chats list's title of every root of a team (the global
 *  search's chat rows), over the same team-wide title context. */
export function useTeamChatTitles(teamId: string | readonly string[] | null | undefined): Map<string, string> {
  const teamIds = teamScopeIds(teamId ?? undefined)
  const { tree } = useTeamSessions(teamIds)
  const context = useTitleContext(teamIds)
  return useMemo(
    () => sessionTitles(tree, context.sessionIssues, context.issues, context.messages),
    [tree, context]
  )
}

/** NEW-2: the rail's Agents section: the team's `agents` definitions, like
 *  boards; busy / needs-you from the viewer's own conversation with each. */
export function useAgents(
  teamId: string | readonly string[] | null | undefined,
  me: string | null | undefined
): {
  agents: AgentRow[]
  isReady: boolean
} {
  const teamIds = teamScopeIds(teamId ?? undefined)
  const key = teamIds.join(`,`)
  const { isReady: agentsReady } = useLiveQuery((query) => query.from({ agents: agentCollection }))
  // #EXP-1714: the team's agents + the viewer's global Assistant.
  const agentRows = useTeamAgentRows(teamIds, me)
  const outside = agentRows.filter((agent) => !teamIds.includes(agent.teamId)).map((agent) => agent.id)
  // The global Assistant's conversation lives outside the team's sessions.
  const { data: outsideRoots } = useLiveQuery(
    (query) =>
      outside.length > 0 && me
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => and(inArray(sessions.agentId, outside), eq(sessions.userId, me)))
        : undefined
  )
  const { tree, isReady } = useTeamSessions(teamId)
  return useMemo(
    () => ({
      agents: listAgents(
        agentRows as AgentLike[],
        [...tree, ...(outsideRoots ?? []).map((row) => toTreeSession(row as never))],
        null,
        me ?? null
      ),
      isReady: isReady && (teamIds.length === 0 || agentsReady),
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [agentRows, tree, outsideRoots, isReady, agentsReady, key, me]
  )
}

/** One synced session row (any node of any tree). */
export function useSessionRow(sessionId: string | null | undefined): {
  row: SessionRow | null
  isReady: boolean
} {
  // #EXP-2744: an ended child loads on demand.
  const loaded = useSessionRowsLoad([sessionId])
  const { data, isReady } = useLiveQuery(
    (query) =>
      sessionId
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => eq(sessions.id, sessionId))
        : undefined
  )
  const row = ((data ?? []) as SessionRow[])[0] ?? null
  return { row, isReady: Boolean(sessionId) && isReady && (loaded || row !== null) }
}

/** Every session of one tree (root + descendants), creation order. */
export function useTreeSessions(rootId: string | null | undefined) {
  // #EXP-2744: the tree's ended children load when it opens.
  const treeLoaded = useSessionTreeLoad(rootId)
  const { data, isReady } = useLiveQuery(
    (query) =>
      rootId
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => eq(sessions.rootId, rootId))
        : undefined
  )
  const { data: self } = useLiveQuery(
    (query) =>
      rootId
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => eq(sessions.id, rootId))
        : undefined
  )
  const keyVersion = useKeyVersion()
  return useMemo(() => {
    const byId = new Map<string, SessionRow>()
    for (const row of [...((self ?? []) as SessionRow[]), ...((data ?? []) as SessionRow[])])
      byId.set(row.id, row)
    const rows = [...byId.values()]
    return { rows, tree: treeOrder(rows.map(toTreeSession)), isReady: Boolean(rootId) && isReady && treeLoaded }
  }, [data, self, isReady, treeLoaded, rootId, keyVersion])
}

/** The PRs a chat opened (`root_session_id`). */
export function useRootPullRequests(rootId: string | null | undefined): PullRequestRow[] {
  const { data } = useLiveQuery(
    (query) =>
      rootId
        ? query
            .from({ prs: pullRequestCollection })
            .where(({ prs }) => eq(prs.rootSessionId, rootId))
        : undefined
  )
  return useMemo(
    () =>
      ((data ?? []) as PullRequestRow[]).sort((a, b) => a.number - b.number || (a.id < b.id ? -1 : 1)),
    [data]
  )
}

/** The PRs linked to one issue (`pull_request_issues`). */
export function useIssuePullRequests(issueId: string | null | undefined): PullRequestRow[] {
  const { data } = useLiveQuery(
    (query) =>
      issueId
        ? query
            .from({ links: pullRequestIssueCollection })
            .where(({ links }) => eq(links.issueId, issueId))
            .innerJoin({ prs: pullRequestCollection }, ({ links, prs }) =>
              eq(links.pullRequestId, prs.id)
            )
            .select(({ prs }) => ({ ...prs }))
        : undefined
  )
  return useMemo(
    () => ((data ?? []) as PullRequestRow[]).sort((a, b) => b.number - a.number),
    [data]
  )
}

interface ParentRelation {
  type: string
  /** The PARENT (EXP-736 canonical direction). */
  issueId: string
  /** The CHILD. */
  relatedIssueId: string
}

/** EXP-1334: each linked issue's `parentId` = its nearest LINKED ancestor
 *  over the team's `parent` relations (walking past unlinked ones; none
 *  = null; a linked cycle is handed on, the contract folds it). Several
 *  parents: the first by id, deterministic. */
export function linkedIssueParents(
  issues: readonly TreeIssue[],
  relations: readonly ParentRelation[]
): TreeIssue[] {
  const parentOf = new Map<string, string>()
  for (const relation of [...relations].sort((a, b) =>
    a.issueId < b.issueId ? -1 : a.issueId > b.issueId ? 1 : 0
  )) {
    if (relation.type !== `parent` || relation.issueId === relation.relatedIssueId) continue
    if (!parentOf.has(relation.relatedIssueId)) {
      parentOf.set(relation.relatedIssueId, relation.issueId)
    }
  }
  const linked = new Set(issues.map((issue) => issue.id))
  const linkedParent = new Map<string, string>()
  for (const issue of issues) {
    const seen = new Set([issue.id])
    let cursor = parentOf.get(issue.id)
    while (cursor && !seen.has(cursor)) {
      if (linked.has(cursor)) {
        linkedParent.set(issue.id, cursor)
        break
      }
      seen.add(cursor)
      cursor = parentOf.get(cursor)
    }
  }
  return issues.map((issue) => ({
    ...issue,
    // A linked-parent cycle is the contract's (`foldForest` promotes its
    // first unreached issue to a chip).
    parentId: linkedParent.get(issue.id) ?? null,
  }))
}

// ── #EXP-1380: a chat loads its NEWEST messages only ────────────────────
// (chats.json WINDOW): `transcript.window + windowStep` of them per chat, one
// shared limit per chat key (its root, or the session of a lone
// conversation) so every query of the chat asks the SAME subset; `Load
// earlier` raises it by `windowStep` (`loadEarlierMessages`). The WAITING
// question/plan of each of the chat's conversations (its digest's
// `waiting`) always loads too, however old (the dock and the inline card).

/** The newest messages a chat loads at first. */
export const CHAT_MESSAGE_LIMIT = CHATS_TRANSCRIPT.window + CHATS_TRANSCRIPT.windowStep
const chatLimits = new Map<string, number>()
const chatLimitListeners = new Set<() => void>()
const subscribeChatLimits = (listener: () => void) => {
  chatLimitListeners.add(listener)
  return () => chatLimitListeners.delete(listener)
}

/** Widen chat `key`'s loaded messages by one `windowStep`. */
export function loadEarlierMessages(key: string): void {
  chatLimits.set(key, (chatLimits.get(key) ?? CHAT_MESSAGE_LIMIT) + CHATS_TRANSCRIPT.windowStep)
  for (const listener of chatLimitListeners) listener()
}

function useChatMessageLimit(key: string | null | undefined): number {
  return useSyncExternalStore(
    subscribeChatLimits,
    () => (key ? chatLimits.get(key) ?? CHAT_MESSAGE_LIMIT : CHAT_MESSAGE_LIMIT),
    () => CHAT_MESSAGE_LIMIT
  )
}

/** A chat's loaded page of messages (`useTranscriptWindow`'s options):
 *  `more` = older ones exist unloaded, `loaded` = how many are loaded,
 *  `loadMore` = one `windowStep` more. */
export interface MessagePage {
  more: boolean
  loaded: number
  /** The loaded messages themselves (the band asks' times). */
  rows: readonly SyncedMessageRow[]
  ready: boolean
  loadMore: () => void
}

/** THE live query of a tree's newest messages (shared per root + limit). */
function newestRootMessages(rootId: string, limit: number) {
  return sharedLiveQuery(`newest:root:${rootId}:${limit}`, (query) =>
    query
      .from({ messages: messageCollection })
      .where(({ messages }) => eq(messages.rootId, rootId))
      .orderBy(({ messages }) => messages.createdAt, `desc`)
      .limit(limit)
  )
}

/** THE live query of some sessions' own newest messages. */
function newestSessionMessages(sessionIds: readonly string[], limit: number) {
  return sharedLiveQuery(`newest:sessions:${sessionIds.join(`,`)}:${limit}`, (query) =>
    query
      .from({ messages: messageCollection })
      .where(({ messages }) => inArray(messages.sessionId, [...sessionIds]))
      .orderBy(({ messages }) => messages.createdAt, `desc`)
      .limit(limit)
  )
}

/**
 * #EXP-2245: the page of the ONE tree `sessionIds` belong to, if a reader
 * already loaded it (the chat screen does, before its transcript mounts).
 * It holds those sessions' newest messages, so a transcript shows them
 * while its own page (which reaches further back) is still on its way.
 */
function loadedTreePage(sessionIds: readonly string[]) {
  const roots = new Set(sessionIds.map((id) => (sessionCollection.get(id) as { rootId?: string | null } | undefined)?.rootId))
  const [rootId] = [...roots]
  if (roots.size !== 1 || !rootId) return undefined
  const page = peekSharedLiveQuery(`newest:root:${rootId}:${chatLimits.get(rootId) ?? CHAT_MESSAGE_LIMIT}`)
  return page?.status === `ready` ? page : undefined
}

/**
 * #EXP-2245: ask for a chat's messages the moment its URL is known (the
 * route's loader: a cold load, a click, a hovered link), not once its screen
 * has mounted behind the session rows. The same shared live queries the
 * screen reads: the tree's newest page first (a short tree's page holds
 * every message of it, so the session's own page then costs no request).
 */
export function preloadChatMessages(sessionId: string): void {
  if (typeof window === `undefined`) return
  const limit = chatLimits.get(sessionId) ?? CHAT_MESSAGE_LIMIT
  // #EXP-2744: and its tree's children (the id is a root's, mostly).
  preloadSessionTree(sessionId)
  for (const query of [newestRootMessages(sessionId, limit), newestSessionMessages([sessionId], limit)]) {
    void query.preload().catch(() => undefined)
  }
}

/** The chat's newest messages (by `rootId`, or else by `sessionIds`,
 *  #EXP-1730 `messages.sessionId`) plus its sessions' waiting cards;
 *  `more` = older ones exist unloaded. */
function useNewestMessages(input: {
  key: string | null | undefined
  rootId?: string | null
  /** The sessions whose digest's waiting card must load (and, without a
   *  `rootId`, whose messages load). */
  sessionIds: readonly string[]
}): { rows: SyncedMessageRow[]; more: boolean; isReady: boolean } {
  const limit = useChatMessageLimit(input.key)
  const rootId = input.rootId ?? null
  const sessionIds = input.sessionIds
  // #EXP-2744: the digests of ended children load on demand.
  useSessionRowsLoad(sessionIds)
  // #PERF-7: shared per (scope, limit): the chat, its composer and its
  // quick replies ask the SAME subset once, and a reopened chat reuses it.
  const { data, isReady } = useLiveQuery(() =>
    rootId ? newestRootMessages(rootId, limit) : sessionIds.length > 0 ? newestSessionMessages(sessionIds, limit) : undefined
  )
  // Until the sessions' own page is here: their rows in their tree's page.
  const { data: treePage } = useLiveQuery(() => (!rootId && !isReady && sessionIds.length > 0 ? loadedTreePage(sessionIds) : undefined))
  const { data: digests } = useLiveQuery(
    (query) =>
      input.sessionIds.length > 0
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => inArray(sessions.id, [...input.sessionIds]))
            .select(({ sessions }) => ({ digest: sessions.digest }))
        : undefined
  )
  // #FEED-191 (chats.json): EVERY waiting card (`waits`; an older digest =
  // its `waiting`), so one beyond the loaded page still reaches the chat.
  const waitingIds = [
    ...new Set(
      ((digests ?? []) as { digest: unknown }[]).flatMap((row) => {
        const digest = row.digest as ConversationDigest | null
        return [digest?.waiting?.id, ...(digest?.waits ?? []).map((m) => m.id)]
      })
    ),
  ]
    .filter((id): id is string => typeof id === `string`)
    .sort()
  const waitingKey = waitingIds.join(`,`)
  const { data: waiting } = useLiveQuery(
    () =>
      waitingIds.length > 0
        ? sharedLiveQuery(`waiting:${waitingKey}`, (query) =>
            query.from({ messages: messageCollection }).where(({ messages }) => inArray(messages.id, waitingIds))
          )
        : undefined
  )
  const newest = useMemo(() => {
    const own = (data ?? []) as SyncedMessageRow[]
    const early = !isReady && own.length === 0 ? ((treePage ?? []) as SyncedMessageRow[]) : []
    const loaded =
      early.length > 0 ? early.filter((row) => typeof row.sessionId === `string` && sessionIds.includes(row.sessionId)) : own
    const ids = new Set(loaded.map((row) => row.id))
    const extra = ((waiting ?? []) as SyncedMessageRow[]).filter((row) => !ids.has(row.id))
    // The tree's page was full: the sessions' own page reaches further back.
    return { rows: [...loaded, ...extra], more: early.length > 0 ? early.length >= limit : loaded.length >= limit, isReady }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [data, treePage, waiting, limit, isReady, sessionIds.join(`,`)])
  // #EDE-115: the chat store keeps every message a chat loads (opened).
  useEffect(() => recordMessages(newest.rows), [newest.rows])
  return newest
}

/** The chat screen's whole model (`buildSessionChat`, fixture-locked). */
export function useSessionChat(
  rootId: string | null | undefined,
  /** EXP-1316: the session open in place (its chips = that level). */
  focus: string | null = null
): {
  view: SessionChatView | null
  root: SessionRow | null
  rows: SessionRow[]
  pullRequests: PullRequestRow[]
  isReady: boolean
  /** EXP-1316: the issue shapes reported ready (the title cannot flip). */
  titleReady: boolean
  /** EXP-1341: every tree session's `sessionTitle`, off the SAME inputs. */
  titles: Map<string, string>
  /** #EXP-1380: the loaded newest messages (the transcript window pages
   *  them through `useTranscriptWindow`). */
  messagePage: MessagePage
} {
  const { rows, tree, isReady } = useTreeSessions(rootId)
  const root = rows.find((row) => row.id === rootId) ?? null
  // NEW-1: a row sits on the session that HOLDS the issue; the chat's
  // issues = the union over its tree (`treeIssues`).
  const treeIds = rootId
    ? [...new Set([rootId, ...rows.map((row) => row.id)])].sort()
    : []
  const { data: links, isReady: linksReady } = useLiveQuery(
    (query) =>
      treeIds.length > 0
        ? query
            .from({ links: sessionIssueCollection })
            .where(({ links }) => inArray(links.sessionId, treeIds))
        : undefined
  )
  const issueIds = ((links ?? []) as SessionIssueRow[]).map((link) => link.issueId)
  const { data: issues, isReady: issuesReady } = useLiveQuery(
    (query) =>
      issueIds.length > 0
        ? query
            .from({ issues: issueCollection })
            .where(({ issues }) => inArray(issues.id, issueIds))
            .select(({ issues }) => ({
              id: issues.id,
              identifier: issues.identifier,
              title: issues.title,
            }))
        : undefined
  )
  // EXP-1334: the tree's messages (`root_id`): the root's own rows plus its
  // children's question / plan cards (`buildSessionChat` picks them).
  // #EXP-1380: the NEWEST of them (`useNewestMessages`), Load earlier widens.
  const newest = useNewestMessages({ key: rootId, rootId, sessionIds: treeIds })
  const treeDigests = useDigestMessages({ sessionIds: treeIds })
  const messageRows = newest.rows
  const messageRowsReady = newest.isReady
  // #EXP-1730: keyed by their own `sessionId`; the title waits on both.
  const messagesReady = messageRowsReady && treeDigests.isReady
  const messages = useMemo(
    () => keyMessageRows((messageRows ?? []) as SyncedMessageRow[]),
    [messageRows]
  )
  // EXP-1334: the issue tree (`issue_relations` kind parent): a linked
  // sub-issue folds under its nearest LINKED ancestor. The walk passes
  // UNLINKED ancestors (`linkedIssueParents`), so the subscription is the
  // team's whole `parent` set (a filter on the linked ids would cut the
  // chain); what the view keys on is the FOLD below, which keeps its
  // identity while no linked issue's parent moved, so a relation elsewhere
  // in the team never rebuilds the chat.
  const { data: parentRelations } = useLiveQuery(
    (query) =>
      issueIds.length > 0
        ? query
            .from({ relations: issueRelationCollection })
            .where(({ relations }) => eq(relations.type, `parent`))
        : undefined
  )
  const foldedIssues = useFoldedIssues(
    (issues ?? []) as TreeIssue[],
    (parentRelations ?? []) as ParentRelation[]
  )
  const titleReady = titleShapesReady({
    linksReady: Boolean(rootId) && linksReady,
    issueCount: issueIds.length,
    issuesReady,
    messagesReady,
  })
  const pullRequests = useRootPullRequests(rootId)
  // #EXP-1380: titles read the digests (a first prompt older than the
  // loaded messages still names its session).
  const titles = useMemo(
    () =>
      sessionTitles(
        tree,
        ((links ?? []) as SessionIssueRow[]).map(toTreeSessionIssue),
        foldedIssues,
        treeDigests.messages
      ),
    [tree, links, foldedIssues, treeDigests.messages]
  )
  // #EXP-1380 (chats.json PERF): the cards' clocks tick each second only
  // while a session of the tree works; a settled chat rebuilds per minute.
  // #EXP-1943: a running call's card ticks its timer too.
  const ticking = tree.some(
    (session) =>
      session.status !== `ended` &&
      (session.busy || session.status === `running` || session.status === `queued` || (session.voiceCall != null && session.voiceCall.endedAt == null))
  )
  const now = useNow(ticking ? 1_000 : 60_000)
  // S-3: the sessions OUTSIDE the tree an xref names (another session's
  // line, the agent conversation that started the root), with titles.
  const linked = useLinkedSessions(root, treeIds, messages)
  const xrefTitles = useMemo(() => {
    if (linked.tree.length === 0) return titles
    const merged = new Map(sessionTitles(linked.tree, [], [], linked.digests))
    for (const [id, title] of titles) merged.set(id, title)
    return merged
  }, [titles, linked])
  const keyVersion = useKeyVersion()
  const view = useMemo(() => {
    if (!root) return null
    return buildSessionChat({
      root: toTreeSession(root),
      sessions: linked.tree.length > 0 ? [...tree, ...linked.tree] : tree,
      sessionIssues: ((links ?? []) as SessionIssueRow[]).map(toTreeSessionIssue),
      issues: foldedIssues,
      messages: toTreeMessages(messages),
      pullRequests: pullRequests.map(toTreePullRequest),
      now: now.toISOString(),
    }, { focus, titles: xrefTitles })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [root, tree, linked, links, foldedIssues, messages, pullRequests, now, focus, xrefTitles, keyVersion])
  return {
    view,
    root,
    rows,
    pullRequests,
    isReady,
    titleReady,
    titles,
    messagePage: {
      more: newest.more,
      loaded: newest.rows.length,
      rows: newest.rows,
      ready: newest.isReady,
      loadMore: () => {
        if (rootId) loadEarlierMessages(rootId)
      },
    },
  }
}

/** S-3: the synced sessions outside a tree its xrefs name: the authors of
 *  its messages from other sessions, their roots (the agent mark), and the
 *  agent conversations of the agent that started the root. An unsynced one
 *  never shows (the contract drops its link). */
export function useLinkedSessions(
  root: SessionRow | null,
  treeIds: readonly string[],
  messages: readonly MessageRow[]
): { tree: TreeSession[]; digests: TreeMessage[] } {
  const inTree = new Set(treeIds)
  // #EXP-1464: and every session a card names (a `thread_started` card, a
  // report, an event line): an agent's chats are roots of their own.
  const cardSessionId = (message: MessageRow): string | null => {
    const id = (message.card as { sessionId?: unknown } | null)?.sessionId
    return typeof id === `string` ? id : null
  }
  const authorIds = [
    ...new Set(
      messages
        .flatMap((message) => [message.authorSessionId, cardSessionId(message)])
        .filter((id): id is string => Boolean(id) && !inTree.has(id as string))
    ),
  ].sort()
  // #EXP-2744: an author from another tree may be an ended child.
  useSessionRowsLoad(authorIds)
  const { data: authors } = useLiveQuery(
    (query) =>
      authorIds.length > 0
        ? query.from({ sessions: sessionCollection }).where(({ sessions }) => inArray(sessions.id, authorIds))
        : undefined
  )
  const authorRows = (authors ?? []) as SessionRow[]
  const rootIds = [
    ...new Set(
      authorRows
        .map((row) => row.rootId ?? row.id)
        .filter((id) => !inTree.has(id) && !authorIds.includes(id))
    ),
  ].sort()
  const { data: roots } = useLiveQuery(
    (query) =>
      rootIds.length > 0
        ? query.from({ sessions: sessionCollection }).where(({ sessions }) => inArray(sessions.id, rootIds))
        : undefined
  )
  const starterAgentId = root?.startedByAgentId ?? null
  const { data: starters } = useLiveQuery(
    (query) =>
      starterAgentId
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => eq(sessions.agentId, starterAgentId))
        : undefined
  )
  const rows = useMemo(() => {
    const byId = new Map<string, SessionRow>()
    for (const row of [
      ...authorRows,
      ...((roots ?? []) as SessionRow[]),
      ...((starters ?? []) as SessionRow[]).filter(
        (row) => row.parentId === null && row.userId === root?.userId
      ),
    ]) {
      if (!inTree.has(row.id)) byId.set(row.id, row)
    }
    return [...byId.values()]
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [authors, roots, starters, root?.userId, treeIds.join(`,`)])
  const ids = useMemo(() => rows.map((row) => row.id).sort(), [rows])
  const { messages: digests } = useDigestMessages({ sessionIds: ids })
  const keyVersion = useKeyVersion()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => ({ tree: rows.map(toTreeSession), digests }), [rows, digests, keyVersion])
}

/** The linked issues with their fold parents (`linkedIssueParents`), the
 *  SAME array while nothing a chip reads changed (id, identifier, title,
 *  parent): the relations shape moves on any relation of the team. */
function useFoldedIssues(
  issues: readonly TreeIssue[],
  relations: readonly ParentRelation[]
): TreeIssue[] {
  const folded = useMemo(
    () => linkedIssueParents(issues.map(toTreeIssue), relations),
    [issues, relations]
  )
  const key = folded
    .map((issue) => [issue.id, issue.identifier, issue.title, issue.parentId ?? ``].join(`\u0001`))
    .join(`\u0002`)
  // Keyed on the fold's content, not its identity.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => folded, [key])
}

/** The messages of ONE session (an agent's channel, an opened child): its
 *  own (#EXP-1730 `messages.sessionId`), oldest first.
 *  #EXP-1380: its NEWEST ones (`useNewestMessages`; a root shares its
 *  chat's limit), its waiting card always. */
export function useSessionMessages(sessionId: string | null | undefined): MessageRow[] {
  return useSessionMessagePage(sessionId).rows
}

/** #EXP-1998: `useSessionMessages` + `more` = older ones exist unloaded
 *  (`loadEarlierMessages(sessionId)` loads one `windowStep` more), `ready` =
 *  they are loaded. */
export function useSessionMessagePage(sessionId: string | null | undefined): { rows: MessageRow[]; more: boolean; ready: boolean } {
  const sessionIds = useMemo(() => (sessionId ? [sessionId] : []), [sessionId])
  const { rows, more, isReady: ready } = useNewestMessages({ key: sessionId, sessionIds })
  // EXP-1459: a new array when a tree key arrives, so readers re-open.
  const keyVersion = useKeyVersion()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const opened = useMemo(() => keyMessageRows(rows), [rows, keyVersion])
  return useMemo(() => ({ rows: opened, more, ready }), [opened, more, ready])
}

/** Every message of ONE tree (`root_id`): an agent's conversation shows
 *  its children's question / plan cards like a chat does. #EXP-1730: keyed
 *  by `messages.sessionId`, oldest first. #EXP-1380: the NEWEST ones, the
 *  tree's waiting cards always; `more` + `loadEarlier` page further back. */
export function useTreeMessages(rootId: string | null | undefined): MessageRow[] & {
  page?: MessagePage
} {
  const { rows: sessions } = useTreeSessions(rootId)
  const sessionIds = useMemo(
    () => (rootId ? [...new Set([rootId, ...sessions.map((row) => row.id)])].sort() : []),
    [rootId, sessions]
  )
  const newest = useNewestMessages({ key: rootId, rootId, sessionIds })
  const origins = useMirrorOrigins(newest.rows)
  const keyVersion = useKeyVersion()
  return useMemo(
    () =>
      Object.assign(keyMessageRows([...newest.rows, ...origins]), {
        page: {
          more: newest.more,
          loaded: newest.rows.length,
          rows: newest.rows,
          ready: newest.isReady,
          loadMore: () => {
            if (rootId) loadEarlierMessages(rootId)
          },
        } satisfies MessagePage,
      }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [newest.rows, origins, newest.more, newest.isReady, rootId, keyVersion]
  )
}

/** #EXP-1399 (session-chat.json): the ORIGIN cards of the `ask` mirrors
 *  among `rows` that live in another tree (an escalated card draws the
 *  origin message); a mirror whose origin is already loaded adds nothing.
 *  The shape's visibility rule decides: an origin the viewer cannot see
 *  never syncs, and its mirror draws no card. */
export function useMirrorOrigins(rows: readonly SyncedMessageRow[]): SyncedMessageRow[] {
  const missing = useMemo(() => {
    const loaded = new Set(rows.map((row) => row.id))
    const ids = new Set<string>()
    for (const row of rows) {
      const card = row.card as { kind?: unknown; messageId?: unknown } | null
      if (card?.kind === `ask` && typeof card.messageId === `string` && !loaded.has(card.messageId)) {
        ids.add(card.messageId)
      }
    }
    return [...ids].sort()
  }, [rows])
  const { data } = useLiveQuery(
    (query) =>
      missing.length > 0
        ? query.from({ messages: messageCollection }).where(({ messages }) => inArray(messages.id, missing))
        : undefined
  )
  return useMemo(() => (missing.length > 0 ? ((data ?? []) as SyncedMessageRow[]) : []), [missing, data])
}

/** EXP-1341: THE display title (`sessionTitles`, fixture
 *  `session-title.json`) of any set of session rows: their roots' issue
 *  links, the linked issues, and the rows' own messages, read in three live
 *  queries for the whole set. `held` = the rows whose title could still
 *  flip (`unsettledTitleRoots`); `titles` omits them, `ready` = none held. */
/** #PERF-13: above this many sessions `useSessionTitles` reads by team. */
export const SESSION_TITLES_ID_QUERY_MAX = 64

export function useSessionTitles(rows: readonly SessionRow[]): {
  titles: Map<string, string>
  held: Set<string>
  ready: boolean
} {
  const ids = [...new Set(rows.map((row) => row.id))].sort()
  // #PERF-13: a large set (a cross-team list: every session of every team)
  // reads by its few TEAMS, a key that holds while sessions come and go; an
  // id-keyed query over thousands of ids was torn down and rebuilt on every
  // new session. A small set (one chat's tree) keeps the narrow id query.
  const byTeam = ids.length > SESSION_TITLES_ID_QUERY_MAX
  const teamIds = byTeam ? [...new Set(rows.map((row) => row.teamId))].sort() : []
  // NEW-1: a session's title reads its OWN rows (root or child alike).
  const { data: scopedLinks, isReady: linksReady } = useLiveQuery(
    (query) =>
      byTeam
        ? query
            .from({ links: sessionIssueCollection })
            .where(({ links }) => inArray(links.teamId, teamIds))
        : ids.length > 0
          ? query
              .from({ links: sessionIssueCollection })
              .where(({ links }) => inArray(links.sessionId, ids))
          : undefined
  )
  const idSet = useMemo(() => new Set(ids), [ids.join(`,`)]) // eslint-disable-line react-hooks/exhaustive-deps
  const links = useMemo(
    () => (byTeam ? ((scopedLinks ?? []) as SessionIssueRow[]).filter((link) => idSet.has(link.sessionId)) : scopedLinks),
    [byTeam, scopedLinks, idSet]
  )
  // #PERF-26: the linked issues are picked in memory (see `useOwnTitleContext`).
  const issueIds = useMemo(
    () => new Set(((links ?? []) as SessionIssueRow[]).map((link) => link.issueId)),
    [links]
  )
  const { data: allIssues, isReady: issuesReady } = useLiveQuery(
    (query) =>
      issueIds.size > 0
        ? query.from({ issues: issueCollection }).select(({ issues }) => ({
            id: issues.id,
            identifier: issues.identifier,
            title: issues.title,
          }))
        : undefined
  )
  const issues = useMemo(
    () => (issueIds.size > 0 ? ((allIssues ?? []) as TreeIssue[]).filter((issue) => issueIds.has(issue.id)) : []),
    [allIssues, issueIds]
  )
  // #EXP-1380: the rows' own DIGESTS (`useDigestMessages`; #EXP-1730
  // `sessions.digest` rides the row, so nothing lags behind it).
  const { messages: scopedMessages, isReady: messagesReady } = useDigestMessages(
    byTeam ? { teamIds } : { sessionIds: ids }
  )
  const messages = useMemo(
    () => (byTeam ? scopedMessages.filter((message) => idSet.has(message.sessionId)) : scopedMessages),
    [byTeam, scopedMessages, idSet]
  )
  const keyVersion = useKeyVersion()
  return useMemo(() => {
    const sessions = rows.map((row) => treeSessionOf(row, keyVersion))
    const sessionIssues = ((links ?? []) as SessionIssueRow[]).map(toTreeSessionIssue)
    const held = unsettledTitleRoots({
      sessions,
      sessionIssues,
      linksReady: ids.length > 0 && linksReady,
      issuesReady,
      messagesReady: ids.length > 0 && messagesReady,
    })
    const titles = sessionTitles(
      sessions.filter((session) => !held.has(session.id)),
      sessionIssues,
      ((issues ?? []) as TreeIssue[]).map(toTreeIssue),
      messages
    )
    return { titles, held, ready: held.size === 0 }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rows, links, issues, messages, linksReady, issuesReady, messagesReady, keyVersion])
}

/** THE session card for any session row (`sessionCard` over its
 *  `sessionTitle`); null while the row is absent or its title is held. */
export function useSessionCard(row: SessionRow | null): SessionCard | null {
  const now = useNow(1_000)
  // #NEW-49: its tree too: an idle card reads what it waits on (its live children by name, its watches).
  const { rows: tree } = useTreeSessions(row?.rootId ?? null)
  const rows = useMemo(
    () => (row ? [row, ...tree.filter((other) => other.parentId === row.id && other.status !== `ended`)] : []),
    [row, tree]
  )
  const { titles } = useSessionTitles(rows)
  return useMemo(() => {
    if (!row) return null
    const title = titles.get(row.id)
    if (title === undefined) return null
    return sessionCard(toTreeSession(row), title, now.toISOString(), sessionWaitingOf(row, rows, titles))
  }, [row, rows, titles, now])
}

/** The chats (roots) one issue sits in, newest activity first. NEW-1: a
 *  `session_issues` row sits on the session HOLDING the issue (a child as
 *  often as a root), so the holders resolve to their roots. */
export function useChatsOfIssue(issueId: string | null | undefined): SessionRow[] {
  const { data } = useLiveQuery(
    (query) =>
      issueId
        ? query
            .from({ links: sessionIssueCollection })
            .where(({ links }) => eq(links.issueId, issueId))
            .innerJoin({ sessions: sessionCollection }, ({ links, sessions }) =>
              eq(links.sessionId, sessions.id)
            )
            .select(({ sessions }) => ({ ...sessions }))
        : undefined
  )
  const holders = (data ?? []) as SessionRow[]
  const rootIds = [...new Set(holders.map((row) => row.rootId ?? row.id))].sort()
  const rootKey = rootIds.join(`,`)
  const { data: roots } = useLiveQuery(
    (query) =>
      rootIds.length > 0
        ? query
            .from({ sessions: sessionCollection })
            .where(({ sessions }) => inArray(sessions.id, rootIds))
        : undefined
  )
  return useMemo(
    () =>
      ((roots ?? []) as SessionRow[])
        .filter((row) => rootIds.includes(row.id))
        .sort((a, b) => new Date(b.updatedAt).getTime() - new Date(a.updatedAt).getTime()),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [roots, rootKey]
  )
}
