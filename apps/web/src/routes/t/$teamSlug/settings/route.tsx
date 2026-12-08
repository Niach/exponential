import { createFileRoute, redirect } from "@tanstack/react-router"
import { openSettingsFromRoute } from "@/lib/settings-dialog-state"

// #EXP-2549 (settings-nav.json `dialog`): a team's settings URL
// (`/t/$teamSlug/settings[/<page>[/<sub>]]`) opens the settings DIALOG on
// that page, with that team in its switcher, over the route the app showed
// (a cold load: Home). The child routes stay only so every old link matches.
export const Route = createFileRoute(`/t/$teamSlug/settings`)({
  beforeLoad: ({ context, location, params, preload }) => {
    if (!context.session) {
      throw redirect({
        to: `/auth/login`,
        search: { redirect: location.href },
      })
    }
    openSettingsFromRoute(location, params.teamSlug, preload)
  },
})
