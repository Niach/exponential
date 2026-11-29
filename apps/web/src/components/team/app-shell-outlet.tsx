import { lazy, Suspense } from "react"
import { Outlet, useRouterState } from "@tanstack/react-router"
import type { SessionData } from "@/lib/auth/client"

// Its own chunk, as when the layout routes imported it: the sign-in and
// public pages never load the chrome.
const AppLayout = lazy(() =>
  import(`@/components/team/app-layout`).then((module) => ({ default: module.AppLayout }))
)

// #PERF-26: THE app chrome (sidebar, work tabs, providers and their shared
// session read) for both of its layout routes, the team-less `/_app` and
// `/t/$teamSlug`. Each route used to render its own `AppLayout`, so a move
// between a team-less page (Home, Chats, a device…) and a team page — or
// between two teams — unmounted the whole chrome and mounted it again
// (every live query rebuilt, every list re-derived, the page laid out
// anew). The root renders it once around its outlet instead; the two
// routes only gate (`beforeLoad`) and render their outlet.

/** The layout routes the chrome wraps. */
export const SHELL_ROUTE_IDS = [`/_app`, `/t/$teamSlug`] as const

export interface ShellPlace {
  /** The team the providers and work tabs read (`AppLayout`'s `teamSlug`). */
  teamSlug: string
  user: SessionData[`user`] | null | undefined
}

interface ShellMatch {
  routeId: string
  params: Record<string, unknown>
  context: unknown
}

/** Where the chrome stands for the current matches (null = no chrome). */
export function shellPlace(matches: readonly ShellMatch[]): ShellPlace | null {
  for (const match of matches) {
    const context = (match.context ?? {}) as {
      user?: SessionData[`user`] | null
      defaultTeamSlug?: string
    }
    if (match.routeId === `/t/$teamSlug`) {
      const teamSlug = match.params.teamSlug
      return typeof teamSlug === `string` ? { teamSlug, user: context.user } : null
    }
    if (match.routeId === `/_app`) {
      return context.defaultTeamSlug ? { teamSlug: context.defaultTeamSlug, user: context.user } : null
    }
  }
  return null
}

/** The root's outlet: inside the chrome on its pages, bare elsewhere. */
export function AppShellOutlet() {
  // Two plain selections (a slug, the user object), so the chrome renders
  // again only when one of them moves.
  const teamSlug = useRouterState({
    select: (state) => shellPlace(state.matches as unknown as ShellMatch[])?.teamSlug ?? null,
  })
  const user = useRouterState({
    select: (state) => shellPlace(state.matches as unknown as ShellMatch[])?.user ?? null,
  })
  const place = teamSlug ? { teamSlug, user } : null
  if (!place) return <Outlet />
  // `AppLayout` renders the root's outlet (the layout route, whose own
  // component is a bare outlet) in its content card.
  return (
    <Suspense fallback={null}>
      <AppLayout teamSlug={place.teamSlug} user={place.user} />
    </Suspense>
  )
}
