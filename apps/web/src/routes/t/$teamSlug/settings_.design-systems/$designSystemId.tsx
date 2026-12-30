import { createFileRoute, redirect } from "@tanstack/react-router"

// #EXP-3001: an old settings link of ONE design system opens its own page.
export const Route = createFileRoute(`/t/$teamSlug/settings_/design-systems/$designSystemId`)({
  beforeLoad: ({ params }) => {
    throw redirect({ to: `/t/$teamSlug/design-systems/$designSystemId`, params, replace: true })
  },
})
