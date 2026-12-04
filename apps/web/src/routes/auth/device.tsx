import { createFileRoute, redirect } from "@tanstack/react-router"
import { useState } from "react"
import { AuthFormShell } from "@exp/ui"
import { fetchSessionOnce } from "@/lib/auth/client"
import { pageTitle } from "@/lib/page-title"
import { DeviceVerificationView } from "@/components/auth/device-verification"

// RFC 8628 device verification page (EXP-403): the `exponential` CLI prints
// `Visit <instance>/auth/device and enter XXXX-XXXX`. Claiming happens via
// GET /api/auth/device?user_code=… (which binds the code to THIS signed-in
// session — approve/deny reject unclaimed codes), then the user explicitly
// approves or denies. Before Approve the page names the asking client and
// what it gets, both read server-side off the claimed `device_codes` row
// (`devices.pendingLogin`, GHSA-q84f-53jg-9ppm), never from the URL.
// Login-guarded: an anonymous visit bounces through
// /auth/login with a redirect back here, user_code intact.
export const Route = createFileRoute(`/auth/device`)({
  head: () => ({ meta: [{ title: pageTitle(`Connect a device`) }] }),
  component: DeviceVerificationPage,
  ssr: false,
  validateSearch: (search: Record<string, unknown>): { user_code?: string } => ({
    // The code charset is 2-9 digits + letters, so an all-digit code like
    // `23456789` is legal — and the router JSON-parses search values, which
    // turns it into a NUMBER. Accept both or the prefill silently drops.
    user_code:
      typeof search.user_code === `string`
        ? search.user_code
        : typeof search.user_code === `number`
          ? String(search.user_code)
          : undefined,
  }),
  beforeLoad: async ({ location }) => {
    const session = await fetchSessionOnce()
    if (!session) {
      throw redirect({
        to: `/auth/login`,
        search: { redirect: location.href },
      })
    }
  },
})

function DeviceVerificationPage() {
  const { user_code: userCode } = Route.useSearch()
  // Once the flow settles the outcome copy stands alone — keeping "Enter
  // the code shown in your terminal" above "Device connected." reads like
  // a further instruction.
  const [settled, setSettled] = useState(false)
  return (
    <AuthFormShell
      title={settled ? undefined : `Connect a device`}
      description={settled ? undefined : `Enter the code shown in your terminal`}
      footer={null}
    >
      <DeviceVerificationView
        initialCode={userCode}
        onSettled={() => setSettled(true)}
      />
    </AuthFormShell>
  )
}
