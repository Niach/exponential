import { useEffect, useState } from "react"
import { scopeFollow, type ScopeDefault } from "@exp/domain-contract/scope-picker"

export interface LiveScope {
  scope: ScopeDefault | null
  /** Counts the cues that moved the pick (the pill flashes on each). */
  flash: number
}

const same = (a: ScopeDefault | null, b: ScopeDefault | null): boolean =>
  a === b || (a !== null && b !== null && a.teamId === b.teamId && a.boardId === b.boardId && a.reason === b.reason)

/** #EXP-2273 (scope-picker.json `scopeFollow`): what a surface's pill shows
 *  while the cues change; `opened` null = it has none yet. */
export function useLiveScope({
  opened,
  fresh,
  picked,
}: {
  opened: ScopeDefault | null
  /** The resolve over the cues of right now. */
  fresh: ScopeDefault | null
  picked: boolean
}): LiveScope {
  const [live, setLive] = useState<LiveScope>({ scope: opened, flash: 0 })
  const key = (scope: ScopeDefault | null) => (scope ? `${scope.teamId}:${scope.boardId}:${scope.reason}` : ``)
  useEffect(() => {
    setLive((current) => {
      if (!opened || !fresh) return same(current.scope, opened) ? current : { ...current, scope: opened }
      const next = scopeFollow({ opened, held: current.scope ?? opened, fresh, picked })
      if (same(next.scope, current.scope)) return current
      return { scope: next.scope, flash: current.flash + (next.flash ? 1 : 0) }
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key(opened), key(fresh), picked])
  return live
}
