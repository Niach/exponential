import { createFileRoute } from "@tanstack/react-router"
import { openSettingsFromRoute } from "@/lib/settings-dialog-state"

// #EXP-2549 (settings-nav.json `dialog`, group `devices`): a device's gear
// opens the settings DIALOG on that device's page (`device:<id>`) over the
// route the app showed.
export const Route = createFileRoute(`/_app/devices/$deviceId/settings`)({
  beforeLoad: ({ context, location, preload }) => {
    openSettingsFromRoute(location, context.defaultTeamSlug ?? null, preload)
  },
})
