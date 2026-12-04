import { createFileRoute, redirect } from "@tanstack/react-router"
import { pageTitle } from "@/lib/page-title"
import { RepoRouteBody } from "@/components/repo/repo-route-body"

// #EXP-2227 (code-view.json): GitHub's `commits/<ref>/<path>` under the repo
// page; the ref is resolved against the repo's refs (names may hold `/`).
export const Route = createFileRoute(`/t/$teamSlug/repos/$name_/commits/$`)({
  head: ({ params }) => ({ meta: [{ title: pageTitle(params.name) }] }),
  beforeLoad: async ({ context, location }) => {
    if (!context.session) {
      throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
    }
  },
  component: CodeRoute,
})

function CodeRoute() {
  const { teamSlug, name, _splat } = Route.useParams()
  return <RepoRouteBody teamSlug={teamSlug} name={name} tab={null} code={{ kind: `commits`, splat: _splat ?? ``, plain: false }} />
}
