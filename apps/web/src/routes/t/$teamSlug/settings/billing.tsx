import { createFileRoute, redirect } from "@tanstack/react-router"

// EXP-2256: the cloud is free (no plans, no checkout), so Plan & Billing is
// gone; old desktop builds still link here, so the path lands on Storage
// (the team's usage against its 500 MB plus any extra GB).
export const Route = createFileRoute(`/t/$teamSlug/settings/billing`)({
  beforeLoad: ({ params }) => {
    throw redirect({
      to: `/t/$teamSlug/settings/storage`,
      params: { teamSlug: params.teamSlug },
      replace: true,
    })
  },
})
