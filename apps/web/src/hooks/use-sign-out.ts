import { useNavigate } from "@tanstack/react-router"
import { blockingLabel, toast, whileBlocking } from "@exp/ui"
import { authClient, invalidateSessionCache } from "@/lib/auth/client"
import { clearCachedQueries } from "@/lib/cached-query"
import { dropSyncedCollections } from "@/lib/collections"
import { dropSharedLiveQueries } from "@/lib/shared-live-query"
import { disposeAllSteerSessions } from "@/lib/steer-session-store"
import { signOutSealedFiles } from "@/lib/enet/sealed-files"
import { signOutWebInstall } from "@/lib/enet/use-web-install"
import { clearPendingShare } from "@/lib/share/pending-share"
import { signOutChatStore } from "@/lib/chat-store/client"
import { signOutSyncStore, syncStorePlanned } from "@/lib/sync-store/account"
import { forgetGateMemory } from "@/lib/team-route-gate"

export const SIGN_OUT_FAILED = `Couldn't sign out`

/** Sign out and return to the login page. Shared by the sidebar and mobile topbar menus.
 *  EXP-1275: behind the blocking overlay ("Signing out") until the login page
 *  is up. */
export function useSignOut() {
  const navigate = useNavigate()
  const signOut = (): Promise<void> =>
    whileBlocking(blockingLabel(`signOut`), async () => {
      // Nothing is stopped while the server cannot answer: it must still
      // know this sign-in, read from its row, before anything goes.
      const reachable = await authClient.getSession({ query: { disableCookieCache: true } }).then(({ error }) => !error, () => false)
      if (!reachable) {
        toast.error(SIGN_OUT_FAILED, { action: { label: `Retry`, onClick: () => void signOut() } })
        return
      }
      // EXP-1457: an explicit sign-out retires this install's eNet identity
      // (revoked server-side, forgotten locally). Best-effort: a failure
      // never blocks signing out.
      await signOutWebInstall().catch(() => {})
      // The server ends the sign-in first; until it says so, nothing here is
      // wiped and the person stays signed in.
      const ended = await authClient.signOut().then(({ error }) => !error, () => false)
      if (!ended) {
        toast.error(SIGN_OUT_FAILED, { action: { label: `Retry`, onClick: () => void signOut() } })
        return
      }
      // Background steer connections (EXP-621) are account-scoped state:
      // nothing keeps streaming once the sign-in has ended.
      disposeAllSteerSessions()
      // #EXP-2969: files opened from encrypted chats go in every tab, after
      // the opens still under way have stopped.
      await signOutSealedFiles().catch(() => {})
      // EXP-1635: a share waiting for its destination is account-scoped too.
      await clearPendingShare()
      // #EDE-120: the chat store holds chats decrypted: a deliberate sign-out
      // stops it in every tab and deletes this account's files.
      await signOutChatStore().catch(() => {})
      // SPA navigation keeps the module alive — without this,
      // fetchSessionOnce's 30s cache would let the signed-out user back
      // through the auth guard.
      invalidateSessionCache()
      // #EXP-2245: nor does the next cold load pass on this account's word.
      forgetGateMemory()
      // #EXP-2245: the synced rows on disk are the account's: the store
      // closes and every account's files go (no row of this person is left
      // for whoever signs in next on this browser), and so do the pages the
      // service worker keeps for an offline load.
      await signOutSyncStore().catch(() => {})
      navigator.serviceWorker?.controller?.postMessage({ t: `signed-out` })
      if (syncStorePlanned()) {
        // This page's collections are bound to the store that just went:
        // the login page is a full page load (the overlay stays until it
        // is up; the other tabs follow through the session they share).
        window.location.assign(`/auth/login`)
        await new Promise(() => {})
      }
      // #EXP-2241: the page-life answers are the account's too.
      clearCachedQueries()
      await navigate({ to: `/auth/login`, search: { redirect: undefined } })
      // #EXP-2241: the synced collections are kept for the page life; the
      // next account starts them from scratch (after the chrome and its
      // readers are gone).
      // Their readers first: the kept transcript queries, then a moment
      // for the unmounted pages' own live queries to be collected.
      await dropSharedLiveQueries()
      await new Promise((resolve) => setTimeout(resolve, 100))
      await dropSyncedCollections()
    })
  return signOut
}
