import { createFileRoute, Outlet, redirect } from "@tanstack/react-router"
import { queueLinkToast } from "@/lib/link-toast"
import { TRPCClientError } from "@trpc/client"
import { fetchSessionOnce } from "@/lib/auth/client"
import { trpc } from "@/lib/trpc-client"
import { teamCollection } from "@/lib/collections"
import { fastTeamGate, forgetTeamMembership, rememberTeamMembership } from "@/lib/team-route-gate"

/** The members-only `teams` shape holds this slug (synced rows only). */
function teamIsSynced(slug: string): boolean {
  for (const team of teamCollection.values()) {
    if ((team as { slug?: string }).slug === slug) return true
  }
  return false
}

/** #EXP-2516: the current slug of a synced team that went by `slug`
 *  before (a link client-side navigation never sends to the server's 301);
 *  null when a synced team holds `slug` now or none went by it. */
function renamedTeamSlug(slug: string): string | null {
  let renamed: string | null = null
  for (const team of teamCollection.values()) {
    const row = team as { slug?: string; previousSlugs?: readonly string[] | null }
    if (row.slug === slug) return null
    if (renamed === null && row.slug && row.previousSlugs?.includes(slug)) renamed = row.slug
  }
  return renamed
}

function safeDecode(segment: string): string {
  try {
    return decodeURIComponent(segment)
  } catch {
    return segment
  }
}

export const Route = createFileRoute(`/t/$teamSlug`)({
  beforeLoad: async ({ params, location }) => {
    const slug = params.teamSlug
    const renamed = typeof window !== `undefined` ? renamedTeamSlug(slug) : null
    if (renamed) {
      throw redirect({
        href: location.href.replace(/^\/t\/[^/?#]+/, `/t/${encodeURIComponent(renamed)}`),
        replace: true,
      })
    }
    // #PERF-7: a team this user's membership was confirmed for (and still
    // synced) passes without the two round trips (`lib/team-route-gate.ts`).
    if (slug !== `default` && typeof window !== `undefined`) {
      const fast = fastTeamGate(
        slug,
        teamIsSynced,
        () => {
          if (!window.location.pathname.startsWith(`/t/`)) return
          const back = `${window.location.pathname}${window.location.search}`
          window.location.assign(`/auth/login?redirect=${encodeURIComponent(back)}`)
        },
        // #EXP-2245: a cold pass on the last page life's word. The server
        // says whether this person is still a member; if not, the full gate
        // below runs on a reload (its recovery, its toast). An unreachable
        // server changes nothing: the page reads what is on disk.
        (userId) => {
          void trpc.teams.getBySlug
            .query({ slug })
            .then(() => rememberTeamMembership(userId, slug))
            .catch((error) => {
              if (!(error instanceof TRPCClientError) || error.data?.code !== `NOT_FOUND`) return
              forgetTeamMembership(userId, slug)
              if (window.location.pathname.startsWith(`/t/${slug}`)) window.location.reload()
            })
        }
      )
      if (fast) return { session: fast.session, user: fast.user }
    }
    const sessionData = await fetchSessionOnce()
    const session = sessionData?.session ?? null
    const user = sessionData?.user ?? null

    // Magic "default" slug resolves to the user's default team. getDefault
    // never creates (EXP-188): a team-less user goes to the onboarding
    // create-or-join choice instead.
    if (slug === `default`) {
      if (!session) {
        throw redirect({
          to: `/auth/login`,
          search: { redirect: location.href },
        })
      }
      const { team } = await trpc.teams.getDefault.query()
      if (!team) {
        throw redirect({ to: `/onboarding` })
      }
      if (team.slug !== `default`) {
        // Keep the rest of the path (`/t/default/agent` = the phone landing).
        throw redirect({
          href: location.href.replace(/^\/t\/default(?=\/|\?|#|$)/, `/t/${team.slug}`),
        })
      }
      return { session, user }
    }

    // Members-only lookup (EXP-180 removed public boards): getBySlug 404s for
    // everyone but members, so any failure funnels into the recovery below.
    try {
      await trpc.teams.getBySlug.query({ slug })
      if (user?.id) rememberTeamMembership(user.id, slug)
      return { session, user }
    } catch (e) {
      const isNotFound =
        e instanceof TRPCClientError && e.data?.code === `NOT_FOUND`
      if (!isNotFound) throw e
      // The team either doesn't exist or is private and we can't read it.
      // If we have no session, sending the user to login is the best
      // recovery — after sign-in they might gain access. Every board/issue
      // deep link funnels through here, so carry the destination along:
      // `location.href` is the full origin-stripped URL of the navigation
      // (not just this layout segment), and login re-clamps it with
      // sanitizeRedirectPath.
      if (!session) {
        throw redirect({
          to: `/auth/login`,
          search: { redirect: location.href },
        })
      }
      // #EXP-2270: an issue that moved here from a team this person is not in
      // opens where it is now (issue-move.json OLD LINKS).
      const ref = /^\/t\/[^/]+\/(?:boards\/[^/]+\/)?issues\/([^/]+)\/?$/.exec(location.pathname)
      const moved = ref
        ? await trpc.issues.resolveLink
            .query({ teamSlug: slug, identifier: safeDecode(ref[1]) })
            .catch(() => null)
        : null
      if (moved) {
        throw redirect({
          href: `/t/${moved.teamSlug}/boards/${moved.boardSlug}/issues/${moved.identifier}${location.searchStr}`,
          replace: true,
        })
      }
      // Signed in but not a member (e.g. a link from another account,
      // EXP-1177): a bare "Not Found" page is a dead end, so go home — the
      // root redirect resolves this user's own last-used or default team.
      // #EXP-1674: with the reason (app-link.json `noAccess`), the same words
      // whether the team is private or gone.
      queueLinkToast()
      throw redirect({ to: `/` })
    }
  },
  // #PERF-26: the chrome is the root's (`AppShellOutlet`), kept mounted
  // across team and team-less pages; this layout route only gates.
  component: Outlet,
})
