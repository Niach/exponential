import { createContext, useContext, useEffect } from "react"
import { authClient, lastKnownSession, startOverAs } from "@/lib/auth/client"
import { closeSealedFiles, startSealedFiles } from "@/lib/enet/sealed-files"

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

/** #EXP-2969: files of encrypted chats open only while the server knows this
 *  sign-in: it ended (here, in another tab or on the server) = they and their
 *  keys go; the same person's next one opens them again on the same page,
 *  another person's starts the page over. */
function useSealedFilesSession({ data, isPending, error }: SessionResult) {
  const answered = !isPending && !error
  const userId = data?.user.id
  const sessionId = data?.session.id
  useEffect(() => {
    if (!answered) return
    if (!data) void closeSealedFiles()
    else if (startSealedFiles(data.user.id)) startOverAs(data)
  }, [answered, userId, sessionId])
}

export function SessionProvider({ children }: { children: React.ReactNode }) {
  const live = authClient.useSession()
  useSealedFilesSession(live)
  const session = withLastKnown(live)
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
