// #EXP-2245: a shape's long-poll the server answers with "nothing changed".
//
// Electric answers a live request after ~20 s when the shape did not change:
// one `up-to-date` control message at the offset the client already has. The
// Electric adapter of TanStack DB commits a sync transaction for EVERY
// up-to-date, and a persisted collection writes that transaction to its
// store: its cursor's timestamp, a ledger row, one flushed COMMIT. With ~37
// collections that was ~106 flushed transactions a minute on a page nobody
// touched (and a ledger row each, kept for a day).
//
// So a persisted collection's fetch client asks again ITSELF when the answer
// is exactly that (same handle, same offset, no data, the one control
// message), with the cursor the server handed back, as the stream would. The
// stream sees one long request that ends when something changed (or when its
// own 45 s watchdog aborts it and asks again), and nothing is written while
// nothing changes. Every round still goes through the wrapped client (the
// connectivity heartbeat sees each one).

type Fetch = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>

/** A quiet answer that came back sooner than this is the stream's to see:
 *  a server that answers at once must not turn into a tight loop here. */
export const QUIET_ROUND_MIN_MS = 2_000

async function isQuiet(url: URL, response: Response): Promise<boolean> {
  if (response.status !== 200) return false
  const headers = response.headers
  if (headers.get(`electric-has-data`) !== `false`) return false
  if (headers.get(`electric-offset`) !== url.searchParams.get(`offset`)) return false
  if (headers.get(`electric-handle`) !== url.searchParams.get(`handle`)) return false
  if (!headers.get(`electric-cursor`)) return false
  try {
    const body: unknown = JSON.parse(await response.clone().text())
    return (
      Array.isArray(body) &&
      body.length === 1 &&
      (body[0] as { headers?: { control?: unknown } } | null)?.headers?.control === `up-to-date`
    )
  } catch {
    return false
  }
}

/** `send` with a shape's quiet long-poll answers asked again in place. */
export function holdQuietLongPolls(send: Fetch, options: { now?: () => number; minRoundMs?: number } = {}): Fetch {
  const now = options.now ?? (() => Date.now())
  const minRoundMs = options.minRoundMs ?? QUIET_ROUND_MIN_MS
  return async (input, init) => {
    if (typeof input !== `string` && !(input instanceof URL)) return send(input, init)
    let url: URL
    try {
      url = new URL(String(input))
    } catch {
      return send(input, init)
    }
    if (url.searchParams.get(`live`) !== `true` || url.searchParams.has(`live_sse`)) return send(input, init)
    for (;;) {
      const asked = now()
      const response = await send(url.toString(), init)
      if (init?.signal?.aborted || now() - asked < minRoundMs || !(await isQuiet(url, response))) return response
      void response.body?.cancel().catch(() => undefined)
      const next = new URL(url)
      next.searchParams.set(`cursor`, response.headers.get(`electric-cursor`)!)
      url = next
    }
  }
}
