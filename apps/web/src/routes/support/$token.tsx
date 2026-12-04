import { createFileRoute } from "@tanstack/react-router"
import { SupportConversationView } from "@/components/support/support-conversation"
import { pageTitle } from "@/lib/page-title"

// The reporter's magic-link conversation page (EXP-128, SLOP-4: the
// conversation IS the issue's reporter-audience comments). No login — the
// /support/<token> URL from the email IS the credential, so the page is
// mobile-first (opened from mail apps), noindex by the root default, and
// never leaks the URL onward: server-bun.ts answers /support/* with
// Referrer-Policy: no-referrer, and the meta tag below covers SPA-side
// navigations in dev.
//
// The page loads once and reloads after a send (SLOP-4 retired the live
// poll); every member reply reaches the reporter by email with this link.
// What it shows is PLAIN TEXT: the server stored the reporter's words as
// backslash-escaped GFM for the member clients, and this page unescapes them
// back — member replies are shown as typed.
export const Route = createFileRoute(`/support/$token`)({
  ssr: false,
  head: () => ({
    meta: [
      { title: pageTitle(`Support`) },
      { name: `referrer`, content: `no-referrer` },
    ],
  }),
  component: SupportConversationPage,
})

function SupportConversationPage() {
  const { token } = Route.useParams()
  return <SupportConversationView token={token} />
}
