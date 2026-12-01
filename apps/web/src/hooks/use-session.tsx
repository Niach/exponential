import { createContext, useContext } from "react"
import { authClient, lastKnownSession } from "@/lib/auth/client"

type SessionResult = ReturnType<typeof authClient.useSession>

const SessionContext = createContext<SessionResult | null>(null)

/**
 * #EXP-2245: while the live session has no answer yet (a cold load) or
 * cannot get one (the server unreachable), the chrome reads the last known
 * session instead of nobody: the sidebar's teams and the person's name come
 * with the rows on disk. A clean "signed out" answer still wins (the cache
 * behind `lastKnownSession` is empty then).
 */
function withLastKnown(session: SessionResult): SessionResult {
  if (session.data || (!session.isPending && !session.error)) return session
  const last = lastKnownSession()
  return last ? ({ ...session, data: last } as SessionResult) : session
}

export function SessionProvider({ children }: { children: React.ReactNode }) {
  const session = withLastKnown(authClient.useSession())
  return (
    <SessionContext.Provider value={session}>
      {children}
    </SessionContext.Provider>
  )
}

export function useSession(): SessionResult {
  const ctx = useContext(SessionContext)
  if (ctx) return ctx
  // eslint-disable-next-line react-hooks/rules-of-hooks
  return withLastKnown(authClient.useSession())
}
