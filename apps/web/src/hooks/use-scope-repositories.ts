import { useEffect, useState } from "react"
import type { ScopeRepository } from "@exp/domain-contract/scope-picker"
import { trpc } from "@/lib/trpc-client"

/** How long a cue may hold the page up. */
const WAIT_MS = 2_000
const NONE: ScopeRepository[] = []

/** #EXP-2249 (cue:url): every member team's repositories, fetched only while
 *  there is a link to match; null = still reading. */
export function useScopeRepositories(teamIds: readonly string[], enabled: boolean): ScopeRepository[] | null {
  const [repositories, setRepositories] = useState<ScopeRepository[] | null>(null)
  const key = teamIds.join(`,`)
  useEffect(() => {
    if (!enabled || key === ``) return
    let active = true
    const timer = setTimeout(() => active && setRepositories((current) => current ?? NONE), WAIT_MS)
    void Promise.all(
      key.split(`,`).map((teamId) =>
        trpc.repositories.list
          .query({ teamId })
          .then((rows) => rows.map((row) => ({ id: row.id, teamId, fullName: row.fullName })))
          .catch(() => NONE)
      )
    ).then((lists) => active && setRepositories(lists.flat()))
    return () => {
      active = false
      clearTimeout(timer)
    }
  }, [key, enabled])
  return enabled ? repositories : NONE
}
