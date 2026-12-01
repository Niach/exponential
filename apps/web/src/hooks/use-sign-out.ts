import { useNavigate } from "@tanstack/react-router"
import { blockingLabel, whileBlocking } from "@exp/ui"
import { authClient, invalidateSessionCache } from "@/lib/auth/client"
import { clearCachedQueries } from "@/lib/cached-query"
import { dropSyncedCollections } from "@/lib/collections"
import { dropSharedLiveQueries } from "@/lib/shared-live-query"
import { disposeAllSteerSessions } from "@/lib/steer-session-store"
import { signOutWebInstall } from "@/lib/enet/use-web-install"
import { clearPendingShare } from "@/lib/share/pending-share"
import { signOutChatStore } from "@/lib/chat-store/client"

/** Sign out and return to the login page. Shared by the sidebar and mobile topbar menus.
 *  EXP-1275: behind the blocking overlay ("Signing out") until the login page
 *  is up. */
export function useSignOut() {
  const navigate = useNavigate()
  return () =>
    whileBlocking(blockingLabel(`signOut`), async () => {
      // Background steer connections (EXP-621) are account-scoped state —
      // close them before the session dies so nothing keeps streaming.
      disposeAllSteerSessions()
      // EXP-1635: a share waiting for its destination is account-scoped too.
      await clearPendingShare()
      // EXP-1457: an explicit sign-out retires this install's eNet identity
      // (revoked server-side, forgotten locally). Best-effort: a failure
      // never blocks signing out.
      await signOutWebInstall().catch(() => {})
      // #EDE-120: the chat store holds chats decrypted: a deliberate sign-out
      // stops it in every tab and deletes this account's files.
      await signOutChatStore().catch(() => {})
      await authClient.signOut()
      // SPA navigation keeps the module alive — without this,
      // fetchSessionOnce's 30s cache would let the signed-out user back
      // through the auth guard.
      invalidateSessionCache()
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
}
