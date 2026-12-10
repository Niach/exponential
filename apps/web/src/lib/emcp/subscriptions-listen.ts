// #EXP-2679: MCP 2026-07-28 `subscriptions/listen`
// (modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions):
// a POST answered as a long-lived SSE stream, beside the per-request SDK
// server (gate.ts hands it over, like SEP-3415 `events/stream`).
// - The FIRST frame is `notifications/subscriptions/acknowledged` with the
//   subset of `params.notifications` this endpoint agreed to (§Acknowledgment);
//   a type it does not serve is omitted and never sent (§Opening a Stream).
// - Every frame carries `_meta["io.modelcontextprotocol/subscriptionId"]` =
//   the request's JSON-RPC id (§Receiving Notifications).
// - A source is a fingerprint read every `listenPollMs`; a change sends its
//   `list_changed` notification. The 2025 GET stream of /api/mcp/apps reads
//   the same fingerprint (apps-broker.ts `appsToolsFingerprint`).
// - After `listenLifetimeMs` the server ends it gracefully: the response
//   `{resultType: "complete"}` to the listen request, then close
//   (§Graceful Closure). A client abort closes it silently (§Cancellation).
import { SUBSCRIPTION_ID_META, WEBHOOK_LIMITS } from "@exp/emcp/events"

/** The notification-filter fields this server can serve. */
export type ListenKey = `toolsListChanged` | `eventsListChanged`

const METHODS: Record<ListenKey, string> = {
  toolsListChanged: `notifications/tools/list_changed`,
  eventsListChanged: `notifications/events/list_changed`,
}

/** One list a caller may watch: what it reads as now (a fingerprint). */
export interface ListenSource {
  key: ListenKey
  fingerprint: () => Promise<string>
}

export interface ListenOptions {
  signal?: AbortSignal
  pollMs?: number
  lifetimeMs?: number
}

const rpcError = (id: unknown, code: number, message: string) =>
  new Response(JSON.stringify({ jsonrpc: `2.0`, id, error: { code, message } }), {
    status: 200,
    headers: { "content-type": `application/json` },
  })

/** The agreed subset: requested (`true`) AND served by `sources`. */
export function agreedNotifications(requested: unknown, sources: readonly ListenSource[]): ListenSource[] {
  const asked = requested && typeof requested === `object` && !Array.isArray(requested) ? (requested as Record<string, unknown>) : {}
  return sources.filter((source) => asked[source.key] === true)
}

/** Serves one `subscriptions/listen` over `sources`. */
export async function serveSubscriptionsListen(
  message: { id?: unknown; params?: unknown },
  sources: readonly ListenSource[],
  opts: ListenOptions = {}
): Promise<Response> {
  const id = message.id ?? null
  const params = (message.params ?? {}) as Record<string, unknown>
  if (params.notifications !== undefined && (typeof params.notifications !== `object` || params.notifications === null || Array.isArray(params.notifications))) {
    return rpcError(id, -32602, `notifications must be an object`)
  }
  const agreed = agreedNotifications(params.notifications, sources)
  const meta = { [SUBSCRIPTION_ID_META]: id }
  const pollMs = opts.pollMs ?? WEBHOOK_LIMITS.listenPollMs
  const lifetimeMs = opts.lifetimeMs ?? WEBHOOK_LIMITS.listenLifetimeMs
  const last = new Map<ListenKey, string>()
  for (const source of agreed) last.set(source.key, await source.fingerprint())

  const encoder = new TextEncoder()
  let closed = false
  let timer: ReturnType<typeof setInterval> | undefined
  let ender: ReturnType<typeof setTimeout> | undefined
  const stop = () => {
    closed = true
    clearInterval(timer)
    clearTimeout(ender)
  }
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      const write = (payload: Record<string, unknown>) => {
        if (closed) return
        try {
          controller.enqueue(encoder.encode(`event: message\ndata: ${JSON.stringify({ jsonrpc: `2.0`, ...payload })}\n\n`))
        } catch {
          stop()
        }
      }
      write({
        method: `notifications/subscriptions/acknowledged`,
        params: { _meta: meta, notifications: Object.fromEntries(agreed.map((source) => [source.key, true])) },
      })
      let polling = false
      timer = setInterval(() => {
        if (polling || closed) return
        polling = true
        void (async () => {
          let changed = false
          for (const source of agreed) {
            const now = await source.fingerprint().catch(() => null)
            if (now === null || now === last.get(source.key)) continue
            last.set(source.key, now)
            changed = true
            write({ method: METHODS[source.key], params: { _meta: meta } })
          }
          // A comment keeps intermediaries from timing the stream out.
          if (!changed && !closed) {
            try {
              controller.enqueue(encoder.encode(`: ok\n\n`))
            } catch {
              stop()
            }
          }
        })().finally(() => {
          polling = false
        })
      }, pollMs)
      ender = setTimeout(() => {
        write({ id, result: { resultType: `complete`, _meta: meta } })
        stop()
        try {
          controller.close()
        } catch {
          // already closed
        }
      }, lifetimeMs)
      opts.signal?.addEventListener(`abort`, () => {
        stop()
        try {
          controller.close()
        } catch {
          // already closed
        }
      })
    },
    cancel: stop,
  })
  return new Response(stream, {
    status: 200,
    headers: { "content-type": `text/event-stream`, "cache-control": `no-cache, no-transform`, "x-accel-buffering": `no` },
  })
}
