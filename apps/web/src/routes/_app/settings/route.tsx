import { createFileRoute } from "@tanstack/react-router"
import { openSettingsFromRoute } from "@/lib/settings-dialog-state"

// #EXP-2549 (settings-nav.json `dialog`): `/settings[/<page>]` opens the
// settings DIALOG on that page over the route the app showed (a cold load:
// Home); phones open its list. The child routes stay only so every old link
// (and a provider link's return) matches.
export const Route = createFileRoute(`/_app/settings`)({
  beforeLoad: ({ context, location, preload }) => {
    openSettingsFromRoute(location, context.defaultTeamSlug ?? null, preload)
  },
})
