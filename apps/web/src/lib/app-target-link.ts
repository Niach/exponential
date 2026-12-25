// #VAPP-356 (inbox-route.json `app`): where an app's own notification opens
// on web: the app's run view on the screen it names, else the app's home.
// Null = the viewer does not sync the app (deleted, or left its team).

import { screenPath } from "@exp/domain-contract/apps"
import type { AppTarget } from "@exp/domain-contract/inbox-route"
import { appCollection, teamCollection } from "@/lib/collections"

export function appTargetLink(target: AppTarget): { href: string } | null {
  const app = appCollection.get(target.appId)
  const team = app ? teamCollection.get(app.teamId) : undefined
  if (!app || !team) return null
  return {
    href: target.screen
      ? screenPath(team.slug, app.slug, target.screen, target.params)
      : `/t/${encodeURIComponent(team.slug)}/apps/${encodeURIComponent(app.slug)}`,
  }
}
