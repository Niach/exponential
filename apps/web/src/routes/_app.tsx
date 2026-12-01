import { createFileRoute, Outlet, redirect } from "@tanstack/react-router"
import { fetchSessionOnce, invalidateSessionCache } from "@/lib/auth/client"
import { hasCompletedOnboarding } from "@/lib/auth/app-user"
import { fastAppGate, rememberDefaultTeam } from "@/lib/team-route-gate"
import { trpc } from "@/lib/trpc-client"

// #EXP-2027 (sidebar-tree.json), #EXP-2109 (phones): the TEAM-LESS pages (Home,
// Chats, Needs you, the Inbox, Drafts, the device pages, the personal settings,
// the phones' Teams and Assistant tabs) under
// the same app chrome as a team's pages. There is no active team: the
// providers and the work tabs read the person's default team (their oldest
// membership, `teams.getDefault`), nothing on these pages is scoped by it.

/** The default team's slug for this page life (one round trip per user). */
let defaultTeam = null as { userId: string; slug: string } | null

export const Route = createFileRoute(`/_app`)({
  ssr: false,
  beforeLoad: async ({ location }) => {
    // #EXP-2241: a signed-in, onboarded user whose default team is known
    // passes without the session round trip (`lib/team-route-gate.ts`).
    if (typeof window !== `undefined`) {
      const fast = fastAppGate(
        (userId) => (defaultTeam?.userId === userId ? defaultTeam.slug : null),
        () => {
          // Only while the page this gate let through is still shown (a
          // later navigation runs its own gate).
          if (window.location.pathname !== location.pathname) return
          const back = `${window.location.pathname}${window.location.search}`
          window.location.assign(`/auth/login?redirect=${encodeURIComponent(back)}`)
        }
      )
      if (fast) return { session: fast.session.session, user: fast.session.user, defaultTeamSlug: fast.defaultTeamSlug }
    }
    let sessionData = await fetchSessionOnce()
    if (!sessionData?.user) {
      throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
    }
    // #EXP-2050: onboarding just completed (the wizard's board step, an
    // accepted invite) while the cached session still says it hasn't: read
    // it fresh before sending the person back into the wizard.
    if (!hasCompletedOnboarding(sessionData.user)) {
      invalidateSessionCache()
      sessionData = await fetchSessionOnce()
    }
    if (!sessionData?.user) {
      throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
    }
    if (!hasCompletedOnboarding(sessionData.user)) throw redirect({ to: `/onboarding` })
    const userId = sessionData.user.id
    const cached = defaultTeam
    let slug = cached && cached.userId === userId ? cached.slug : null
    if (!slug) {
      const { team } = await trpc.teams.getDefault.query()
      if (!team) throw redirect({ to: `/onboarding` })
      slug = team.slug
      defaultTeam = { userId, slug }
      rememberDefaultTeam(userId, slug)
    }
    return { session: sessionData.session, user: sessionData.user, defaultTeamSlug: slug }
  },
  // #PERF-26: the chrome is the root's (`AppShellOutlet`); this layout
  // route only gates and names the default team.
  component: Outlet,
})
