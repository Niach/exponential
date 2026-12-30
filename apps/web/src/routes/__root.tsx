import * as React from "react"
import {
  HeadContent,
  Scripts,
  createRootRoute,
  useRouter,
} from "@tanstack/react-router"
import { TanStackRouterDevtools } from "@tanstack/react-router-devtools"
import { CardDesignSystemProvider, ColorModeProvider, DecisionAttachProvider, ImageMenuHost, Toaster, TooltipProvider, useIsMobile } from "@exp/ui"
import { HostFormFactorContext } from "@exponential_app/eui-react/host-form-factor"
import { APPEARANCE_BOOT, THEME_COLOR, useAppearanceMode } from "@/lib/appearance"
import { classifyPendingFile } from "@/lib/pending-images"
import { trpc } from "@/lib/trpc-client"
import { SKIP_ERROR_TOAST } from "@/lib/action-error"
import { LinkToast } from "@/lib/link-toast"
import { SessionProvider, useSession } from "@/hooks/use-session"
import {
  setObservedUser,
  startClientObservability,
} from "@/lib/observability/client"
import { APP_TITLE, appUrl } from "@/lib/page-title"
import { installStaleBuildRecovery } from "@/lib/stale-build"
import { installFileDropGuard } from "@/lib/file-drop-guard"
import { AppShellOutlet } from "@/components/team/app-shell-outlet"

import "../styles.css?url"

/** #EXP-2324: the composer's classification (its upload caps). */
const DECISION_ATTACH = { classify: classifyPendingFile }

/** #EXP-2331 (plan-card.json `designSystem`): a card's pinned version. */
const CARD_DESIGN_SYSTEMS = {
  load: (id: string, version: number) =>
    trpc.designSystems.get
      .query({ id, version }, SKIP_ERROR_TOAST)
      .then((result) => ({ theme: result.theme, density: result.document.density ?? null })),
}

export const Route = createRootRoute({
  head: () => ({
    meta: [
      {
        charSet: `utf-8`,
      },
      {
        name: `viewport`,
        content: `width=device-width, initial-scale=1, viewport-fit=cover`,
      },
      {
        title: `Exponential`,
      },
      {
        name: `theme-color`,
        content: THEME_COLOR.dark,
      },
      {
        name: `description`,
        content: `Issues, support and coding agents in one realtime workspace`,
      },
      {
        // No page of the app instance is indexable — public feedback boards
        // included (EXP-99). server-bun.ts pairs this with an X-Robots-Tag
        // header; the marketing site is the indexable surface.
        name: `robots`,
        content: `noindex`,
      },
      // FEED-88: link unfurlers (Linear, Slack) fetch app URLs anonymously
      // and read only the SSR shell, so the card names the product, never
      // synced data (nothing is anonymously readable). Routes override
      // `og:title` from their params alone.
      { property: `og:site_name`, content: APP_TITLE },
      { property: `og:type`, content: `website` },
      { property: `og:title`, content: APP_TITLE },
      {
        property: `og:description`,
        content: `Issues, support and coding agents in one realtime workspace`,
      },
      { property: `og:image`, content: appUrl(`/og-card.png`) },
      { property: `og:image:width`, content: `1200` },
      { property: `og:image:height`, content: `630` },
      { name: `twitter:card`, content: `summary_large_image` },
      { name: `twitter:image`, content: appUrl(`/og-card.png`) },
      {
        name: `apple-mobile-web-app-capable`,
        content: `yes`,
      },
      {
        name: `apple-mobile-web-app-status-bar-style`,
        content: `black-translucent`,
      },
    ],
    links: [
      {
        rel: `preconnect`,
        href: `https://fonts.googleapis.com`,
      },
      {
        rel: `preconnect`,
        href: `https://fonts.gstatic.com`,
        crossOrigin: `anonymous`,
      },
      {
        rel: `stylesheet`,
        href: `https://fonts.googleapis.com/css2?family=Inter:wght@300..700&display=swap`,
      },
      // #EXP-1629: the mono face is self-hosted (public/fonts, OFL-1.1), the
      // same JetBrains Mono the desktop app bundles; the @font-face rules
      // live in @exp/ui's styles.css. Only the regular weight is preloaded.
      {
        rel: `preload`,
        href: `/fonts/JetBrainsMono-Regular.woff2`,
        as: `font`,
        type: `font/woff2`,
        crossOrigin: `anonymous`,
      },
      {
        rel: `manifest`,
        href: `/manifest.json`,
      },
      // Raster first: unfurlers that skip SVG favicons take the first PNG.
      {
        rel: `icon`,
        type: `image/png`,
        sizes: `192x192`,
        href: `/icon-192.png`,
      },
      {
        rel: `icon`,
        type: `image/svg+xml`,
        href: `/favicon.svg`,
      },
      {
        rel: `icon`,
        sizes: `any`,
        href: `/favicon.ico`,
      },
      {
        rel: `apple-touch-icon`,
        href: `/apple-touch-icon.png`,
      },
    ],
  }),
  shellComponent: RootDocument,
  component: RootComponent,
})

function RootComponent() {
  const disableRouterDevtools =
    import.meta.env.VITE_DISABLE_ROUTER_DEVTOOLS === `1` ||
    (typeof navigator !== `undefined` && navigator.webdriver) ||
    (typeof process !== `undefined` &&
      process.env?.DISABLE_ROUTER_DEVTOOLS === `1`)
  const showRouterDevtools = !disableRouterDevtools

  React.useEffect(() => {
    if (`serviceWorker` in navigator) {
      navigator.serviceWorker.register(`/sw.js`)
    }
  }, [])

  // #EXP-2427: genUI's phone density follows the VIEWPORT (web-mobile),
  // never a surface's own width: a narrow card or pane on desktop stays wide.
  const isMobile = useIsMobile()
  const mode = useAppearanceMode()

  return (
    <SessionProvider>
      <ObservabilityBridge />
      <ColorModeProvider value={mode}>
      <HostFormFactorContext.Provider value={isMobile ? `phone` : `wide`}>
      <TooltipProvider>
        {/* The Toaster comes BEFORE the Outlet: effects run in tree order,
            and sonner's Toaster only subscribes in an effect and never
            replays earlier toasts, so it must subscribe before any route
            effect can toast (a first-render toast is otherwise lost).
            Gated by src/root-toaster-order.test.tsx. */}
        <Toaster />
        <LinkToast />
        {/* #EXP-1945: THE image menu (Copy image) for every content picture. */}
        <ImageMenuHost />
        {/* #PERF-26: the app chrome stays mounted across its pages.
            #EXP-2324: answers take the composer's attachments. */}
        <DecisionAttachProvider value={DECISION_ATTACH}>
          <CardDesignSystemProvider value={CARD_DESIGN_SYSTEMS}>
            <AppShellOutlet />
          </CardDesignSystemProvider>
        </DecisionAttachProvider>
        {showRouterDevtools && <TanStackRouterDevtools />}
      </TooltipProvider>
      </HostFormFactorContext.Provider>
      </ColorModeProvider>
    </SessionProvider>
  )
}

// #LOGS-2: starts the (lazily loaded) diagnostics SDK once and keeps its
// user = the signed-in user's id, nothing else. Renders nothing.
function ObservabilityBridge() {
  const router = useRouter()
  const userId = useSession().data?.user?.id ?? null
  React.useEffect(() => startClientObservability(router), [router])
  // #ERR-13: a tab from before a deploy reloads instead of failing.
  React.useEffect(() => installStaleBuildRecovery(router), [router])
  React.useEffect(() => installFileDropGuard(), [])
  React.useEffect(() => setObservedUser(userId), [userId])
  return null
}

function RootDocument({ children }: { children: React.ReactNode }) {
  return (
    // The class is the mode (lib/appearance); the boot script may drop it
    // before React hydrates.
    <html lang="en" className="dark" suppressHydrationWarning>
      <head>
        <HeadContent />
        <script dangerouslySetInnerHTML={{ __html: APPEARANCE_BOOT }} />
      </head>
      <body>
        {children}
        <Scripts />
      </body>
    </html>
  )
}
