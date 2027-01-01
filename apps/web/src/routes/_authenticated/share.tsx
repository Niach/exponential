import { useEffect, useState } from "react"
import { createFileRoute, Navigate, redirect } from "@tanstack/react-router"
import { SkeletonRows } from "@exp/ui"
import { SHARE_TITLE } from "@/lib/route-copy"
import { ShareTargetsPage } from "@/components/share-targets-page"
import { pageTitle } from "@/lib/page-title"
import {
  holdPendingShare,
  loadPendingShare,
  parseShareLoss,
  shareIsEmpty,
  shareLossThing,
  type PendingShare,
} from "@/lib/share/pending-share"
import { failedAction } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"

// EXP-1635: `/share`, where the PWA's `share_target` lands (share-targets.json
// step 1). The service worker has stashed the pending share; a browser without
// one brings its text in the search params (`lib/share/share-target-fallback.ts`).
// With nothing shared there is nothing to pick: home.

export interface ShareSearch {
  title?: string
  text?: string
  url?: string
  /** #EXP-3045: files that did not make it here (`parseShareLoss`). */
  lost?: string
}

const str = (value: unknown): string | undefined =>
  typeof value === `string` && value !== `` ? value : undefined

async function resolveShare({ title, text, url, lost }: ShareSearch): Promise<PendingShare | null> {
  if (title || text || url || lost) {
    const share: PendingShare = { title: title ?? ``, text: text ?? ``, url: url ?? ``, files: [], lost: parseShareLoss(lost) }
    holdPendingShare(share)
    return share
  }
  const pending = await loadPendingShare()
  return pending && (pending.lost || !shareIsEmpty(pending)) ? pending : null
}

export const Route = createFileRoute(`/_authenticated/share`)({
  head: () => ({ meta: [{ title: pageTitle(SHARE_TITLE) }] }),
  validateSearch: (search: Record<string, unknown>): ShareSearch => ({
    title: str(search.title),
    text: str(search.text),
    url: str(search.url),
    lost: search.lost === undefined ? undefined : str(String(search.lost)),
  }),
  beforeLoad: async () => {
    const { team } = await trpc.teams.getDefault.query()
    if (!team) throw redirect({ to: `/onboarding` })
    return { defaultTeamSlug: team.slug }
  },
  component: ShareRoute,
})

function ShareRoute() {
  const search = Route.useSearch()
  const { defaultTeamSlug, user } = Route.useRouteContext()
  // undefined = still reading the stash.
  const [share, setShare] = useState<PendingShare | null | undefined>(undefined)
  useEffect(() => {
    let current = true
    void resolveShare(search).then((resolved) => {
      if (!current) return
      // Before anything is made of the share. Once: Back finds it told.
      if (resolved?.lost) {
        failedAction(`attach`, shareLossThing(resolved.lost))
        delete resolved.lost
      }
      setShare(resolved && !shareIsEmpty(resolved) ? resolved : null)
    })
    return () => {
      current = false
    }
  }, [search.title, search.text, search.url, search.lost])

  if (share === undefined) return <SkeletonRows className="mx-auto w-full max-w-2xl px-4 py-6" />
  if (share === null) return <Navigate to="/" replace />
  return <ShareTargetsPage share={share} defaultTeamSlug={defaultTeamSlug} me={user.id} />
}
