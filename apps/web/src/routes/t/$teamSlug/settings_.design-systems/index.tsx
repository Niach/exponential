import { createFileRoute, redirect } from "@tanstack/react-router"

// #EXP-3001: design systems left the settings dialog; the old link opens the
// list's own page (outside the settings layout, which would open the dialog).
export const Route = createFileRoute(`/t/$teamSlug/settings_/design-systems/`)({
  beforeLoad: ({ params }) => {
    throw redirect({ to: `/t/$teamSlug/design-systems`, params, replace: true })
  },
})
