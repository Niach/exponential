// #EXP-2366: `LISTEN cloud_host_commands` on a connection of its own (a
// pooled one would be handed to queries): every enqueue NOTIFYs the host's
// id, and the process holding that host claims at once instead of on its
// next tick. A dropped connection reconnects with backoff; the tick covers
// the gap.
import pg from "pg"

export const COMMANDS_CHANNEL = `cloud_host_commands`

export function listenCommands(
  onHost: (hostId: string) => void,
  opts: { connectionString?: string; log?: (msg: string) => void } = {}
): () => void {
  const connectionString = opts.connectionString ?? process.env.DATABASE_URL
  const log = opts.log ?? ((m: string) => console.warn(`[cloud-listen] ${m}`))
  let stopped = false
  let client: pg.Client | null = null
  let backoff = 500
  let retry: ReturnType<typeof setTimeout> | null = null

  const connect = async () => {
    if (stopped || !connectionString) return
    const c = new pg.Client({ connectionString })
    client = c
    c.on(`notification`, (msg) => {
      if (msg.channel === COMMANDS_CHANNEL && msg.payload) onHost(msg.payload)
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
      await c.query(`LISTEN ${COMMANDS_CHANNEL}`)
      backoff = 500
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
