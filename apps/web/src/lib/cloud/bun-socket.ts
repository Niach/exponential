// #EXP-2366: the hosts' WebSocket on Bun (server-bun.ts). `/api/cloud-hosts/ws`
// upgrades without a session (a host is no member): the hub authenticates
// it by its signed `hello` (hub.ts). Bun has ONE websocket handler per
// server, so this one routes: a cloud host's socket (tagged in `data` at
// the upgrade) to the hub, anything else to the inner handler (Nitro's
// crossws, when the build has websockets).
import type { HostSocket } from "./hub"
import { CLOUD_HOST_PATH } from "./protocol"
import { cloudHub } from "./scheduler"

type BunSocket = {
  data: unknown
  send(data: string): unknown
  close(code?: number, reason?: string): void
}
type Handler = {
  open?(ws: BunSocket): unknown
  message?(ws: BunSocket, message: string | Uint8Array): unknown
  close?(ws: BunSocket, code: number, reason: string): unknown
}
type Upgrader = { upgrade(req: Request, options: { data: unknown }): boolean }

const TAG = `cloudHost`
type Tagged = { [TAG]: true; socket?: HostSocket }
const isCloud = (ws: BunSocket): ws is BunSocket & { data: Tagged } =>
  typeof ws.data === `object` && ws.data !== null && (ws.data as Tagged)[TAG] === true

/** Whether the request is a host's upgrade (the path, a websocket). */
export const isCloudHostUpgrade = (req: Request): boolean =>
  req.headers.get(`upgrade`)?.toLowerCase() === `websocket` && new URL(req.url).pathname === CLOUD_HOST_PATH

/** Upgrade a host's request: undefined = upgraded (Bun answers 101 itself). */
export function upgradeCloudHost(req: Request, server: Upgrader): Response | undefined {
  if (server.upgrade(req, { data: { [TAG]: true } satisfies Tagged })) return undefined
  return new Response(`upgrade failed`, { status: 400 })
}

/** Bun's websocket handler: cloud hosts to the hub, the rest to `inner`. */
export function withCloudHostSockets(inner: object | undefined): Handler {
  const routed = inner as Handler | undefined
  return {
    ...routed,
    open(ws) {
      if (!isCloud(ws)) return routed?.open?.(ws)
      const socket: HostSocket = {
        send: (text) => void ws.send(text),
        close: (code, reason) => ws.close(code, reason),
      }
      ws.data.socket = socket
      cloudHub().open(socket)
    },
    message(ws, message) {
      if (!isCloud(ws)) return routed?.message?.(ws, message)
      const text = typeof message === `string` ? message : new TextDecoder().decode(message)
      if (ws.data.socket) void cloudHub().message(ws.data.socket, text)
    },
    close(ws, code, reason) {
      if (!isCloud(ws)) return routed?.close?.(ws, code, reason)
      if (ws.data.socket) cloudHub().close(ws.data.socket)
    },
  }
}
