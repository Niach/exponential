import { useEffect } from "react"
import { createFileRoute, redirect, useNavigate } from "@tanstack/react-router"
import { eq, useLiveQuery } from "@tanstack/react-db"
import { pullLinkRepo } from "@exp/domain-contract/repo-page"
import { SkeletonRows } from "@exp/ui"
import { repositoryCollection } from "@/lib/collections"
import { useTeamBySlug } from "@/hooks/use-team-data"
import type { SyncedRepository } from "@/db/schema"

// #EXP-1616: an eCode PR's url (`ecodePullUrl`) opens its repo page on the
// Pull requests tab. #EXP-2738 (repo-page.json `pullLinkRepo`): the url names
// the repo by its FULL NAME (the PR's stored key), not its slug: resolve it
// against the team's synced repositories, then redirect to the slug's page.
// #EXP-2742: with the PR focused (`?pr=`, repo-page.json `repoPrFocus`).
export const Route = createFileRoute(`/t/$teamSlug/repos/$name_/pulls/$number`)({
  beforeLoad: ({ context, location }) => {
    if (!context.session) {
      throw redirect({ to: `/auth/login`, search: { redirect: location.href } })
    }
  },
  component: PullRoute,
})

function PullRoute() {
  const { teamSlug, name, number } = Route.useParams()
  const team = useTeamBySlug(teamSlug)
  const teamId = team?.id
  const { data: rows, isReady } = useLiveQuery((q) =>
    teamId ? q.from({ r: repositoryCollection }).where(({ r }) => eq(r.teamId, teamId)) : undefined
  )
  const navigate = useNavigate()
  useEffect(() => {
    if (!teamId || !isReady) return
    const repo = pullLinkRepo((rows ?? []) as unknown as SyncedRepository[], teamSlug, name)
    void navigate({
      to: `/t/$teamSlug/repos/$name`,
      params: { teamSlug, name: repo?.slug ?? name },
      search: { tab: `pulls`, ...(/^[1-9][0-9]*$/.test(number) ? { pr: Number(number) } : {}) },
      replace: true,
    })
  }, [teamId, isReady, rows, teamSlug, name, number, navigate])
  return (
    <div className="mx-auto w-full max-w-3xl px-4 py-4">
      <SkeletonRows rowHeight={52} />
    </div>
  )
}
