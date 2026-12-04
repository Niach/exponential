import { createFileRoute, redirect } from "@tanstack/react-router"
import { pageTitle } from "@/lib/page-title"
import { RepoRouteBody } from "@/components/repo/repo-route-body"

// #EXP-2227 (code-view.json): GitHub's `blob/<ref>/<path>` under the repo
// page; the ref is resolved against the repo's refs (names may hold `/`).
export const Route = createFileRoute(`/t/$teamSlug/repos/$name_/blob/$`)({
  head: ({ params }) => ({ meta: [{ title: pageTitle(params.name) }] }),
  beforeLoad: async ({ context, location }) => {
    if (!context.session) {
      throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
    }
  },
  validateSearch: (search: Record<string, unknown>): { plain?: number } => (search.plain === 1 || search.plain === `1` ? { plain: 1 } : {}),
  component: CodeRoute,
})

function CodeRoute() {
  const { teamSlug, name, _splat } = Route.useParams()
  const { plain } = Route.useSearch()
  return <RepoRouteBody teamSlug={teamSlug} name={name} tab={null} code={{ kind: `blob`, splat: _splat ?? ``, plain: plain === 1 }} />
}
