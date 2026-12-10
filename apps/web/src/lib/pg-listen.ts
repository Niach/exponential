// #EXP-2678: `LISTEN <channel>` on a connection of its own (a pooled one
// would be handed to queries), the lib/cloud/listen.ts pattern for any
// channel: a dropped connection reconnects with backoff, and `onReconnect`
// lets the caller re-read what it may have missed meanwhile.
import pg from "pg"

export function listenChannel(
  channel: string,
  onPayload: (payload: string) => void,
  opts: { connectionString?: string; log?: (msg: string) => void; onReconnect?: () => void } = {}
): () => void {
  if (!/^[a-z_][a-z0-9_]*$/.test(channel)) throw new Error(`bad channel ${channel}`)
  const connectionString = opts.connectionString ?? process.env.DATABASE_URL
  const log = opts.log ?? ((m: string) => console.warn(`[listen ${channel}] ${m}`))
  let stopped = false
  let client: pg.Client | null = null
  let backoff = 500
  let retry: ReturnType<typeof setTimeout> | null = null
  let connectedOnce = false

  const connect = async () => {
    if (stopped || !connectionString) return
    const c = new pg.Client({ connectionString })
    client = c
    c.on(`notification`, (msg) => {
      if (msg.channel === channel) onPayload(msg.payload ?? ``)
    })
    c.on(`error`, (err) => {
      log(`connection error: ${String(err)}`)
      void c.end().catch(() => {})
    })
    c.on(`end`, () => {
      if (client === c) client = null
      if (stopped) return
      retry = setTimeout(() => void connect(), backoff)
      ;(retry as { unref?: () => void }).unref?.()
      backoff = Math.min(backoff * 2, 30_000)
    })
    try {
      await c.connect()
      await c.query(`LISTEN ${channel}`)
      backoff = 500
      if (connectedOnce) opts.onReconnect?.()
      connectedOnce = true
    } catch (err) {
      log(`listen failed: ${String(err)}`)
      void c.end().catch(() => {})
    }
  }
  void connect()
  return () => {
    stopped = true
    if (retry) clearTimeout(retry)
    void client?.end().catch(() => {})
    client = null
  }
}
