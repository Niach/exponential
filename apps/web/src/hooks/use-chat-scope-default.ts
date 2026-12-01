import { useMemo, useRef } from "react"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { resolveScopeDefault, type ScopeDefault, type ScopeEntry } from "@exp/domain-contract/scope-picker"
import { sessionCollection } from "@/lib/collections"
import { readScopeActivity, readScopeRecents } from "@/lib/scope-recents"
import { scopeWorld } from "@/lib/scope-world"

// #EXP-2249 (scope-picker.json `resolveScopeDefault`, mode `team`, surface
// `chat`): a new chat's team, resolved once the composer opens (its sessions
// synced), then fixed: activity that syncs later never moves it.
export function useChatScopeDefault({
  me,
  teams,
}: {
  me: string | null
  /** Home's member teams; null = the composer has one team. */
  teams: readonly { id: string; name: string }[] | null
}): { resolved: ScopeDefault | null; recents: ScopeEntry[] } {
  const latched = useRef<ScopeDefault | null>(null)
  const recents = useMemo(() => readScopeRecents(me, `chat`), [me])
  const { data: own, isReady } = useLiveQuery((query) =>
    teams && me ? query.from({ scopeSessions: sessionCollection }).where(({ scopeSessions }) => eq(scopeSessions.userId, me)) : undefined
  )
  const key = teams?.map((team) => team.id).join(`,`) ?? null
  const resolved = useMemo(() => {
    if (!teams) return null
    const held = latched.current
    if (held && teams.some((team) => team.id === held.teamId)) return held
    const next = resolveScopeDefault({
      ...scopeWorld(teams, [], readScopeActivity(me)),
      mode: `team`,
      surface: `chat`,
      recents,
    })
    if (next.teamId !== null && isReady) latched.current = next
    return next
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, me, recents, own, isReady])
  return { resolved, recents }
}
