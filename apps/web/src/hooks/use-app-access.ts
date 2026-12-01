import { useEffect, useState } from "react"
import type { AppAccessLevel } from "@exponential_app/eui/host"
import { SKIP_ERROR_TOAST } from "@/lib/action-error"
import { cachedQuery } from "@/lib/cached-query"
import { trpc } from "@/lib/trpc-client"

// #EXP-2241: `appAccess.mine` was asked on every mount of an app's page and
// its editor, each starting from `write` until the answer came. The last
// answer per app is kept for the page life: a page starts from it, and
// the server is asked again once it is a minute old (the server enforces
// the level either way; this only draws the read-only state).
const accessCache = cachedQuery<AppAccessLevel>(60_000)

/** The viewer's access to `appId` (`write` until first answered). */
export function useAppAccess(appId: string | null | undefined): AppAccessLevel {
  const [access, setAccess] = useState<{ appId: string | null; level: AppAccessLevel }>(() => ({
    appId: appId ?? null,
    level: (appId ? accessCache.peek(appId) : undefined) ?? `write`,
  }))
  useEffect(() => {
    if (!appId) return
    let live = true
    setAccess({ appId, level: accessCache.peek(appId) ?? `write` })
    accessCache
      .load(appId, () => trpc.appAccess.mine.query({ appId }, SKIP_ERROR_TOAST).then((r) => r.level))
      .then((level) => live && setAccess({ appId, level }))
      .catch(() => {})
    return () => {
      live = false
    }
  }, [appId])
  return access.appId === (appId ?? null) ? access.level : ((appId ? accessCache.peek(appId) : undefined) ?? `write`)
}
