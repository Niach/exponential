import { createRouter as createTanstackRouter } from "@tanstack/react-router"

// Import the generated route tree
import { routeTree } from "./routeTree.gen"
import { getFirstTouch } from "@/lib/conversion/first-touch"
import { captureClientError } from "@/lib/observability/client"
import { recoverFromChunkError } from "@/lib/stale-build"
import { installTabSwitchProbe, probeEnabled } from "@/lib/tab-switch-probe"
import { reportSyncStoreGrowth, whenSyncStoreAccount } from "@/lib/sync-store/account"
import { startChatStore, warmChatStore } from "@/lib/chat-store/client"

import "./styles.css"

// Create a new router instance
export function getRouter() {
  // Capture first-touch ref/utm params EAGERLY, before any beforeLoad
  // redirect (e.g. / → /onboarding) rewrites the URL (EXP-362; in-memory
  // only — cookieless by design).
  getFirstTouch()
  const router = createTanstackRouter({
    routeTree,
    defaultPreload: `viewport`,
    scrollRestoration: true,
    // #LOGS-2: every error a route's boundary catches is reported (a no-op
    // until diagnostics are on; lib/observability/client.ts). #ERR-13: a
    // route chunk deleted by a deploy reloads the page once instead.
    defaultOnCatch: (error) => {
      if (!recoverFromChunkError(error)) captureClientError(error)
    },
  })
  // #EXP-2241: off unless asked for (lib/tab-switch-probe.ts).
  installTabSwitchProbe(router)
  if (typeof window !== `undefined`) {
    // #EXP-2245: a cold load knows who is signed in before any layout
    // mounts (the last known session): the chat store's worker starts now,
    // so a chat's stored tail is there when the chat opens.
    whenSyncStoreAccount((userId) => {
      startChatStore(userId)
      warmChatStore()
    })
    // The synced store's size: said in the console once it is a large share
    // of the browser's quota, and readable while the timing probe is on.
    window.setTimeout(() => void reportSyncStoreGrowth().catch(() => undefined), 30_000)
    if (probeEnabled()) (window as unknown as { __expSyncStore: typeof reportSyncStoreGrowth }).__expSyncStore = reportSyncStoreGrowth
  }
  return router
}
