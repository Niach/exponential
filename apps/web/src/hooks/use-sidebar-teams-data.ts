import { useMemo, useRef } from "react"
import type { AgentRow, ChatsListRow } from "@/lib/session-tree"
import { useAgents, useTeamChatTitles, useTeamSessions } from "@/hooks/use-session-tree"

// #PERF-13: the every-team sidebar (#EXP-2027) used to read every list PER
// TEAM SECTION (its agents, its sessions, its chat titles:
// about 7 session live queries and 2–3 digest passes per team, per synced
// row). It reads them ONCE here, over every member team, and hands each
// section its own slice; a slice whose rows did not move keeps its identity,
// so a memoised section skips the render.

/** What a placed session's row reads of its Chats row. */
export type SidebarChatMark = Pick<ChatsListRow, `needsYou` | `busy` | `unread` | `title`>

/** One team section's data. */
export interface SidebarTeamSlice {
  /** The team's agents (`listAgents` order), the viewer's Assistant aside. */
  agents: readonly AgentRow[]
  /** The team's synced sessions (`sidebarTeamItems`' input). */
  sessions: readonly { id: string; teamId: string; parentId: string | null }[]
  /** The team's root sessions' chat titles. */
  titles: ReadonlyMap<string, string>
  /** The team's sessions' Chats marks. */
  chatRows: ReadonlyMap<string, SidebarChatMark>
}

const EMPTY_SLICE: SidebarTeamSlice = {
  agents: [],
  sessions: [],
  titles: new Map(),
  chatRows: new Map(),
}

/** Every listed team's slice, read once (see the module comment). */
export function useSidebarTeamsData(
  teamIds: readonly string[],
  me: string | null | undefined,
  chatRows: ReadonlyMap<string, ChatsListRow>
): ReadonlyMap<string, SidebarTeamSlice> {
  const key = teamIds.join(`,`)
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const ids = useMemo(() => [...teamIds], [key])
  const { agents } = useAgents(ids, me)
  const { rows } = useTeamSessions(ids)
  const titles = useTeamChatTitles(ids)

  const previous = useRef(new Map<string, { signature: string; slice: SidebarTeamSlice }>())
  return useMemo(() => {
    const byTeam = new Map<string, SidebarTeamSlice>()
    const kept = new Map<string, { signature: string; slice: SidebarTeamSlice }>()
    for (const teamId of ids) {
      const teamAgents = agents.filter((agent) => agent.teamId === teamId)
      const sessions = rows
        .filter((row) => row.teamId === teamId)
        .map((row) => ({ id: row.id, teamId: row.teamId, parentId: row.parentId ?? null }))
      const teamTitles = new Map<string, string>()
      const teamRows = new Map<string, SidebarChatMark>()
      for (const session of sessions) {
        if (session.parentId) continue
        const title = titles.get(session.id)
        if (title !== undefined) teamTitles.set(session.id, title)
        const row = chatRows.get(session.id)
        if (row) teamRows.set(session.id, { needsYou: row.needsYou, busy: row.busy, unread: row.unread, title: row.title })
      }
      const signature = JSON.stringify([teamAgents, sessions, [...teamTitles], [...teamRows]])
      const before = previous.current.get(teamId)
      const slice =
        before && before.signature === signature
          ? before.slice
          : { agents: teamAgents, sessions, titles: teamTitles, chatRows: teamRows }
      kept.set(teamId, { signature, slice })
      byTeam.set(teamId, slice)
    }
    previous.current = kept
    return byTeam
  }, [ids, agents, rows, titles, chatRows])
}

/** A team with no slice yet (its first render). */
export function sidebarTeamSlice(
  data: ReadonlyMap<string, SidebarTeamSlice>,
  teamId: string
): SidebarTeamSlice {
  return data.get(teamId) ?? EMPTY_SLICE
}
