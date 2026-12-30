// The relay hub: device presence, the control routes down a device's control
// socket (check_in, kill, interrupt, compact_request, upstream_call,
// hook_call) and (NEW-55) voice call
// rooms, all in memory (masterplan §3.1/§3.4). No DB, no persistence: if the
// relay restarts, sockets reconnect and re-announce; nothing durable is lost
// because nothing durable existed.
//
// VAPP-43: the hub carries NO session content, EXCEPT a voice call's events
// and audio WHEN THE CALL IS NOT SEALED (#EXP-1941, voice-call.json `seal`):
// a call between updated apps is sealed end to end once the server switches
// its caller's platform on (`VOICE_CALL_SEAL`); every other call still
// crosses readable (the member's words and each sentence of
// the reply as `call_event` text, the Opus as plain binary frames). Until
// sealing is mandatory the server decides which calls are sealed, and whoever
// holds its signing secret can act as any member and decide it too; the relay
// can take the caller's place in a call that is not sealed. Session rooms, the activity
// log + replay, viewers, keepalives and the stored-transcript machinery are
// gone: every viewer reads a session over eNet from the device that runs it
// (fixtures/steer-enet.json). A content frame (`CONTENT_FRAME_TYPES`) from any
// socket is answered `error content_refused` and dropped, never forwarded and
// never logged beyond its type.
//
// #EXP-1525: one exception carries session TRAFFIC without its content: the
// sealed tunnel (fixtures/steer-enet.json `fallback`), eNet's fallback
// carrier. A viewer's `tunnel` socket is paired with the control socket of
// the session's host device and the hub forwards opaque `data` (exp-steer
// envelopes sealed to the session tree key) both ways by tunnel id. It never
// parses, stores or logs `data`.
//
// #VAPP-325: an App Express webhook delivered through the server to a
// desktop (eengine ports.json `inbound.relay`) is NOT an exception: no
// content crosses. The hub sends `hook_call {callId}` down the device's
// control socket and routes back `hook_answer {callId, status, code?}`; the
// webhook body goes from the server to the device over the device's own
// authenticated API, never through the relay.

import type { SteerTicketClaims } from "@exp/steer-ticket"
import {
  CALL_ALIVE_MS,
  CALL_FRAME_HEADER_BYTES,
  CALL_KIND_DOWN,
  CALL_KIND_UP,
  CALL_IDLE_TIMEOUT_MS,
  CALL_MAX_FRAME_BYTES,
  CALL_MAX_FRAMES_PER_SECOND,
  CALL_MAX_MS,
  CALL_RING_TIMEOUT_MS,
  CLOSE_REPLACED,
  CLOSE_SESSION_ENDED,
  CLOSE_TUNNEL_ENDED,
  CLOSE_UNAUTHORIZED,
  describeClientFrameRejection,
  isContentFrameType,
  parseClientFrame,
  type ClientFrame,
  type CompactRefusal,
  type ServerFrame,
} from "./protocol"

// Abstracted so the hub is unit-testable with fake sockets; the Bun layer
// adapts ServerWebSocket to this. Text-only except NEW-55's voice calls,
// whose Opus frames go out through `sendBinary` and only ever to a call
// room's peer.
export interface RelaySocket {
  send(data: string): void
  /** NEW-55: one binary WebSocket frame (a call's audio). */
  sendBinary(data: Uint8Array): void
  close(code?: number, reason?: string): void
  /** Bytes queued on the socket, for call backpressure. */
  bufferedAmount(): number
  /** EXP-1929: a WebSocket ping (every client answers it by itself). */
  ping?(): void
}

interface Conn {
  sock: RelaySocket
  claims: SteerTicketClaims
  // control sockets announce a deviceId via `online`.
  deviceId?: string
  /** NEW-55: caller/call_host sockets belong to a call room once it opened
   *  (caller) or they were admitted to it (host). Cleared when the room ends,
   *  so the socket's own close is inert afterwards. */
  callId?: string
  /** NEW-55 review: this socket's binary-frame token bucket (tokens left,
   *  and when it was last refilled). */
  frameTokens?: number
  frameTokensAt?: number
  /** EXP-1929: a paired call socket's last sign of life (any frame or a
   *  pong). */
  lastSeenAt?: number
  /** Last time this socket's rejected-frame warning was logged (rate limit). */
  lastFrameWarnAt?: number
  /** #EXP-1525: a control socket whose `online` carried `tunnel: 1`. */
  servesTunnels?: boolean
  /** #EXP-1525: a TUNNEL socket's id once paired with its device. */
  tunnelId?: string
}

/** #EXP-1525: one viewer's sealed tunnel to the host device's control socket. */
interface Tunnel {
  tunnelId: string
  viewer: Conn
  control: Conn
  /** Fires at TUNNEL_MAX_MS: the viewer redials with a fresh ticket. */
  lengthTimer: ReturnType<typeof setTimeout>
}

/** Whose sockets the web server ends: all of an account's, or with `teamId`
 *  its tunnels to that team's sessions. `issuedBy` = the server's own clock
 *  in seconds: a ticket from up to then opens nothing any more. */
export interface DisconnectAsk {
  userId: string
  teamId?: string
  issuedBy: number
}

/** A ticket's connect window (web `STEER_TICKET_TTL_SECONDS`), with room for
 *  two clocks: how long a `DisconnectAsk` is remembered. */
export const DISCONNECT_MEMORY_MS = 5 * 60_000

/** A tunnel is reopened (a new ticket, the access rule asked again) at
 *  least this often. */
export const TUNNEL_MAX_MS = 30 * 60_000

/** #EXP-1525: a tunnel viewer with more than this queued is cut (it redials
 *  and gets a fresh replay) rather than buffered without bound. */
export const TUNNEL_HIGH_WATER = 8 * 1024 * 1024

/** NEW-55: one voice call — a `caller` streaming to the member's voice
 *  device, which answers with a `call_host` socket. Exactly two sockets,
 *  nothing replayed, nothing logged. */
interface CallRoom {
  callId: string
  /** The voice device's owner (the caller's `deviceOwnerId ?? sub`): the
   *  only account whose `call_host` ticket may answer. */
  ownerId: string
  deviceId: string
  caller: Conn
  host: Conn | null
  /** Fires CALL_RING_TIMEOUT_MS after the ring when no host joined. */
  ringTimer: ReturnType<typeof setTimeout> | null
  /** NEW-55 review: once paired, ends the call at CALL_MAX_MS. */
  lengthTimer: ReturnType<typeof setTimeout> | null
  /** NEW-55 review: once paired, checks for CALL_IDLE_TIMEOUT_MS without a
   *  forwarded frame (EXP-1929: or without anything from either socket),
   *  and beats both ends every CALL_ALIVE_MS. */
  idleTimer: ReturnType<typeof setInterval> | null
  /** The last forwarded binary frame (or the pairing). */
  lastFrameAt: number
  /** #EXP-1941: the host sent a `hello` event, so the ends seal this call
   *  (the relay reads the event's `t`, never its `data`). */
  sealed: boolean
  /** #FEED-268: what the call's log lines count: instants and frame counts,
   *  never a frame's content. */
  rangAt: number
  pairedAt: number | null
  framesUp: number
  framesDown: number
  lastUpAt: number | null
  lastDownAt: number | null
  /** EXP-2110: what the call's record counts besides. */
  firstDownAt: number | null
  framesDropped: number
  framesSkipped: number
  /** A clear call's answer (its `rang` + `ready`; a sealed call's events are
   *  closed to the relay). */
  rang: boolean
  ready: boolean
  answeredAt: number | null
  /** The host's `failed` code (clear on every call). */
  failedCode: string | null
}

/** EXP-2110 (voice-call.json `record`): one call that ended here, as the web
 *  server collects it. Instants in this process's ms; metadata only. */
export interface CallEndReport {
  seq: number
  callId: string
  /** Null = refused at the ring. */
  rangAt: number | null
  pairedAt: number | null
  answeredAt: number | null
  firstDownAt: number | null
  lastUpAt: number | null
  lastDownAt: number | null
  framesUp: number
  framesDown: number
  framesDropped: number
  framesSkipped: number
  endedAt: number
  by: `caller` | `host` | `relay`
  reason: string
}

/** EXP-2110: ends kept until the web server acknowledged them; past it the
 *  oldest goes (its record then reads `no_report`). */
export const CALL_REPORTS_MAX = 2_000
const CALL_REPORTS_PAGE = 200

/** A peer's own `call_end` reason is free text on the wire: only a code is
 *  ever stored, anything else reads `other`. */
function reasonCode(reason: string): string {
  return /^[A-Za-z][A-Za-z0-9_]{0,31}(:[A-Za-z][A-Za-z0-9_]{0,27})?$/.test(reason) ? reason : `other`
}

/** #FEED-268: a call in the log = the first eight hex digits of its id (the
 *  random half, never the MAC bytes): enough to find the same call in a
 *  device's log, where the whole id stands. */
function callTag(callId: string | undefined): string {
  return callId ? callId.slice(0, 8) : `?`
}

/** NEW-55: a peer with more than this queued SKIPS audio frames instead of
 *  buffering them — a call is realtime, a late frame is worthless, and the
 *  queue must not grow. ~2 s of the 32 kbps downlink. */
const CALL_HIGH_WATER = 8 * 1024

const CALL_ALIVE_FRAME = frame({ t: `call_alive` })

function callDeviceKey(ownerId: string, deviceId: string): string {
  return `${ownerId}\n${deviceId}`
}

/** The device a control route names: the account it is registered under
 *  (the session's host) and its steer deviceId. */
export interface DeviceRef {
  userId: string
  deviceId: string
}

/** EXP-936: what `POST /sessions/:id/compact` gets back. `delivered: false`
 *  = the device's control socket is not connected (`device_offline`), it
 *  never answered (`no_verdict`: a host older than the frame), or another ask
 *  for the session still waits (`busy`); the web server turns that into a
 *  tool error, never into a verdict. */
export type CompactOutcome =
  | { delivered: false; reason: `device_offline` | `no_verdict` | `busy` }
  | { delivered: true; accepted: boolean; refusedBecause?: CompactRefusal }

/** One in-flight compaction ask: the control socket it went down, and the
 *  device (owner + deviceId) whose verdict alone settles it. */
interface CompactAsk {
  control: Conn
  ownerId: string
  deviceId: string
  resolve: (outcome: CompactOutcome) => void
  timer: ReturnType<typeof setTimeout>
}

/** VAPP-239: what `POST /devices/:userId/:deviceId/upstream` gets back.
 *  `delivered: false` = the device's control socket is not connected
 *  (`device_offline`), it never answered (`no_answer`) or the call id is
 *  already waiting (`busy`). */
export type UpstreamCallOutcome =
  | { delivered: false; reason: `device_offline` | `no_answer` | `busy` }
  | { delivered: true; sealed: string }

interface UpstreamAsk {
  control: Conn
  ownerId: string
  deviceId: string
  resolve: (outcome: UpstreamCallOutcome) => void
  timer: ReturnType<typeof setTimeout>
}

/** #VAPP-325: what `POST /devices/:userId/:deviceId/hook` gets back.
 *  `delivered: false` = the device's control socket is not connected
 *  (`device_offline`), it never answered (`no_answer`) or the call id is
 *  already waiting (`busy`). A delivered answer is the device's HTTP status
 *  (and its error `code`), never a body. */
export type HookCallOutcome =
  | { delivered: false; reason: `device_offline` | `no_answer` | `busy` }
  | { delivered: true; status: number; code?: string }

interface HookAsk {
  control: Conn
  ownerId: string
  deviceId: string
  resolve: (outcome: HookCallOutcome) => void
  timer: ReturnType<typeof setTimeout>
}

/** #VAPP-325: how long a `hook_call` may wait for the device's answer
 *  (@exp/eengine ports.json `inbound.relay.answerTimeoutMs`; the web
 *  server's fetch timeout sits above it). */
export const HOOK_ANSWER_TIMEOUT_MS = 25_000

/** VAPP-239: how long an `upstream_call` may wait for the device's answer
 *  (@exp/emcp upstream.json `device.answerTimeoutMs`; the web server's fetch
 *  timeout sits above it). */
export const UPSTREAM_ANSWER_TIMEOUT_MS = 25_000

// A frame the schema rejects is dropped on the floor; without a log line a
// client version skew is invisible from the relay side. One warning per
// SOCKET per window keeps a chatty or hostile client from filling the log.
const FRAME_WARN_INTERVAL_MS = 30_000
/** EXP-936: how long a `compact_request` may wait for the host's verdict.
 *  The device answers off in-memory state the moment the frame lands, so an
 *  ask still open after this is a host that does not speak the frame; the
 *  web server's own fetch timeout sits above this, so the relay always
 *  answers first with a structured `no_verdict`. */
export const COMPACT_VERDICT_TIMEOUT_MS = 4_000

function frame(msg: ServerFrame): string {
  return JSON.stringify(msg)
}

/** Serialized once: the answer to every refused content frame. */
const CONTENT_REFUSED_FRAME = frame({ t: `error`, code: `content_refused` })

/** A socket (its ticket's claims) an ask ends: a ticket minted later stays. */
function disconnects(ask: DisconnectAsk, claims: SteerTicketClaims): boolean {
  if (claims.sub !== ask.userId || claims.iat > ask.issuedBy) return false
  return ask.teamId === undefined || (claims.role === `tunnel` && claims.team === ask.teamId)
}

export class Hub {
  private conns = new Map<RelaySocket, Conn>()
  /** userId → deviceId → control connection: the routing table nudge, kill,
   *  interrupt, compact and call rings send down, and nothing else. EXP-672
   *  dropped the outbound presence listing — the web server reads the
   *  persisted `devices` row for everything it shows or gates on. */
  private devices = new Map<string, Map<string, Conn>>()
  /** EXP-936: sessionId → its ONE in-flight compaction ask. */
  private compactAsks = new Map<string, CompactAsk>()
  /** VAPP-239: callId → its in-flight upstream call. */
  private upstreamAsks = new Map<string, UpstreamAsk>()
  /** #VAPP-325: callId → its in-flight webhook call. */
  private hookAsks = new Map<string, HookAsk>()
  /** NEW-55: callId → call room, and the voice device (owner + deviceId) →
   *  its ONE running callId (a second caller reads `busy`). */
  private calls = new Map<string, CallRoom>()
  private callsByDevice = new Map<string, string>()
  /** #EXP-1935: every callId that rang, until its ticket's `exp` (ms): the
   *  ticket rides in the URL, so it rings its device once and never again. */
  private rungCalls = new Map<string, number>()
  /** #EXP-1525: tunnelId → its viewer and device sockets. */
  private tunnels = new Map<string, Tunnel>()

  // EXP-553: monotonic counters for the admin performance page — exposed via
  // counters() on the secret-gated /stats endpoint (stats() stays gauges-only
  // because /healthz is public).
  private connectionsAccepted = 0
  /** VAPP-43: session content frames refused (any role). */
  private contentFramesRefused = 0
  /** EXP-936: `compact_request`s sent down a control socket, and how many
   *  the host never answered (a host older than the frame). */
  private compactRequests = 0
  private compactVerdictTimeouts = 0
  /** VAPP-239: `upstream_call`s sent down a control socket, and how many
   *  the device never answered. */
  private upstreamCalls = 0
  private upstreamTimeouts = 0
  /** #VAPP-325: `hook_call`s sent down a control socket, and how many the
   *  device never answered. */
  private hookCalls = 0
  private hookTimeouts = 0
  /** NEW-55: calls rung, the three ways a ring fails, and the audio frames
   *  forwarded / dropped (wrong kind, oversized, not paired) / skipped (a
   *  saturated peer). */
  private callRings = 0
  private callDeviceOffline = 0
  private callBusy = 0
  private callNoAnswer = 0
  private callsExpired = 0
  /** #EXP-1941: answered calls that ended, by whether the host sent a
   *  `hello` event (the ends sealed it) or not (the relay could read it). */
  private callsSealed = 0
  private callsLegacy = 0
  private callFramesForwarded = 0
  private callFramesDropped = 0
  private callFramesSkipped = 0
  /** EXP-2110: this process, its ended calls and the last report's number. */
  readonly boot = crypto.randomUUID()
  private callReports: CallEndReport[] = []
  private callReportSeq = 0
  private callReportsLost = 0
  /** EXP-1929: pongs from call sockets (every client answers the beat's ping). */
  private callPongs = 0
  /** The latest asks, by account and team (DISCONNECT_MEMORY_MS). */
  private disconnected = new Map<string, { ask: DisconnectAsk; until: number }>()
  /** #EXP-1525: tunnels opened, refused (device offline / unsupported), cut
   *  for backpressure, and sealed frames forwarded each way. */
  private tunnelsOpened = 0
  private tunnelsRefused = 0
  private tunnelsOverflowed = 0
  private tunnelFramesUp = 0
  private tunnelFramesDown = 0

  /** Stop every timer (for clean shutdown/tests). */
  destroy() {
    // NEW-55: every call's ring, length and idle timers die with the hub.
    for (const call of [...this.calls.values()]) {
      this.removeCall(call)
    }
    for (const tunnel of this.tunnels.values()) clearTimeout(tunnel.lengthTimer)
    for (const sessionId of [...this.compactAsks.keys()]) {
      this.settleCompactAsk(sessionId, { delivered: false, reason: `device_offline` })
    }
    for (const callId of [...this.upstreamAsks.keys()]) {
      this.settleUpstreamAsk(callId, { delivered: false, reason: `device_offline` })
    }
    for (const callId of [...this.hookAsks.keys()]) {
      this.settleHookAsk(callId, { delivered: false, reason: `device_offline` })
    }
  }

  // ── Socket lifecycle (called from the Bun ws handlers) ────────────────────

  onOpen(sock: RelaySocket, claims: SteerTicketClaims) {
    const conn: Conn = { sock, claims }
    this.conns.set(sock, conn)
    this.connectionsAccepted += 1
    if (this.endedBefore(claims)) {
      this.conns.delete(sock)
      sock.close(CLOSE_UNAUTHORIZED, `ended`)
      return
    }

    if (claims.role === `caller`) {
      // NEW-55: a caller rings on connect — its ticket is the whole ask.
      this.ringCall(conn)
    } else if (claims.role === `call_host`) {
      this.answerCall(conn)
    } else if (claims.role === `tunnel`) {
      this.openTunnel(conn)
    }
  }

  onMessage(sock: RelaySocket, data: string) {
    const conn = this.conns.get(sock)
    if (!conn) return
    this.seen(conn)

    // VAPP-43: session content never crosses the relay. Checked on the frame
    // TYPE alone, before any schema: a content frame is refused whatever it
    // carries, and its content is never parsed further nor logged.
    const t = frameType(data)
    if (t !== null && isContentFrameType(t)) {
      this.refuseContent(conn, t)
      return
    }

    const msg = parseClientFrame(data)
    if (!msg) {
      this.warnRejectedFrame(conn, data)
      return
    }
    this.onControl(conn, msg)
  }

  /** NEW-55: one BINARY frame (Bun hands binary messages over as a Buffer).
   *  Only a paired call room carries them: a caller's `up` frame goes to the
   *  host, a host's `down` frame to the caller, each at most
   *  CALL_MAX_FRAME_BYTES. Everything else — any other role, a wrong kind, an
   *  oversized or empty frame — is dropped. Never decoded, never stored. */
  onBinary(sock: RelaySocket, data: Uint8Array) {
    const conn = this.conns.get(sock)
    if (!conn) return
    this.seen(conn)
    const call = this.callFor(conn)
    if (!call) return this.dropBinary(conn, `no_call`, data.length)
    const up = call.caller === conn
    const peer = up ? call.host : call.caller
    // A caller may start capturing while it rings: expected, not worth a log.
    if (!peer) {
      this.callFramesDropped += 1
      call.framesDropped += 1
      return
    }
    if (data.length <= CALL_FRAME_HEADER_BYTES) {
      return this.dropBinary(conn, `short`, data.length)
    }
    if (data.length > CALL_MAX_FRAME_BYTES) {
      return this.dropBinary(conn, `oversized`, data.length)
    }
    if (data[0] !== (up ? CALL_KIND_UP : CALL_KIND_DOWN)) {
      return this.dropBinary(conn, `wrong_kind`, data.length)
    }
    if (!this.takeFrameToken(conn)) {
      return this.dropBinary(conn, `rate`, data.length)
    }
    call.lastFrameAt = Date.now()
    if (up) {
      call.framesUp += 1
      call.lastUpAt = call.lastFrameAt
    } else {
      call.framesDown += 1
      call.lastDownAt = call.lastFrameAt
      call.firstDownAt ??= call.lastFrameAt
    }
    // Realtime: a saturated peer skips the frame rather than queueing it.
    if (peer.sock.bufferedAmount() > CALL_HIGH_WATER) {
      this.callFramesSkipped += 1
      call.framesSkipped += 1
      return
    }
    peer.sock.sendBinary(data)
    this.callFramesForwarded += 1
  }

  /** NEW-55 review: CALL_MAX_FRAMES_PER_SECOND per socket, a bucket that
   *  holds one second's worth. */
  private takeFrameToken(conn: Conn): boolean {
    const now = Date.now()
    const elapsed = (now - (conn.frameTokensAt ?? now)) / 1000
    const tokens = Math.min(
      CALL_MAX_FRAMES_PER_SECOND,
      (conn.frameTokens ?? CALL_MAX_FRAMES_PER_SECOND) + elapsed * CALL_MAX_FRAMES_PER_SECOND
    )
    conn.frameTokensAt = now
    if (tokens < 1) {
      conn.frameTokens = tokens
      return false
    }
    conn.frameTokens = tokens - 1
    return true
  }

  private dropBinary(conn: Conn, why: string, bytes: number) {
    this.callFramesDropped += 1
    const call = this.callFor(conn)
    if (call) call.framesDropped += 1
    if (!this.mayWarn(conn)) return
    console.warn(
      `[hub] dropped ${conn.claims.role} binary frame (${bytes} bytes): ${why}`
    )
  }

  /** The per-socket rate limit every dropped-frame warning shares. */
  private mayWarn(conn: Conn): boolean {
    const now = Date.now()
    if (
      conn.lastFrameWarnAt !== undefined &&
      now - conn.lastFrameWarnAt < FRAME_WARN_INTERVAL_MS
    ) {
      return false
    }
    conn.lastFrameWarnAt = now
    return true
  }

  /** One rate-limited line for a frame the schema rejected: the socket's role,
   *  the frame's `t`, and the first zod issue's path — structure only, never
   *  frame CONTENT. */
  private warnRejectedFrame(conn: Conn, raw: string) {
    if (!this.mayWarn(conn)) return
    const { t, issue } = describeClientFrameRejection(raw)
    console.warn(
      `[hub] dropped ${conn.claims.role} frame (t=${t ?? `?`}): ${issue}`
    )
  }

  /** VAPP-43: answer a session content frame with `content_refused` on the
   *  socket that sent it and drop it. The socket stays open (a control
   *  socket's presence must survive a stray frame; #EXP-2707: no supported
   *  build sends one, this is a guard); the log names the role and the
   *  type, never a byte of the frame. */
  private refuseContent(conn: Conn, t: string) {
    this.contentFramesRefused += 1
    conn.sock.send(CONTENT_REFUSED_FRAME)
    if (!this.mayWarn(conn)) return
    console.warn(`[hub] refused ${conn.claims.role} content frame (t=${t})`)
  }

  /** EXP-1929: a pong (the answer to a call socket's ping). */
  onPong(sock: RelaySocket) {
    const conn = this.conns.get(sock)
    if (!conn?.callId) return
    this.callPongs += 1
    this.seen(conn)
  }

  /** EXP-1929: a call socket showed a sign of life. */
  private seen(conn: Conn) {
    if (conn.callId) conn.lastSeenAt = Date.now()
  }

  onClose(sock: RelaySocket) {
    const conn = this.conns.get(sock)
    if (!conn) return
    this.conns.delete(sock)

    // #EXP-1525: a viewer leaving tells its device; a device leaving ends
    // every tunnel it served (each viewer falls back to eNet / redials).
    if (conn.tunnelId) {
      const tunnel = this.tunnels.get(conn.tunnelId)
      if (tunnel?.viewer === conn) {
        clearTimeout(tunnel.lengthTimer)
        this.tunnels.delete(tunnel.tunnelId)
        tunnel.control.sock.send(frame({ t: `tunnel_close`, tunnelId: tunnel.tunnelId }))
      }
      return
    }
    if (conn.claims.role === `control`) {
      for (const tunnel of [...this.tunnels.values()]) {
        if (tunnel.control === conn) this.endTunnel(tunnel, `device_gone`)
      }
    }

    // NEW-55: either side of a call going away ends it for the other.
    const call = this.callFor(conn)
    if (call) {
      this.endCall(call, conn, `dropped`, false)
      return
    }

    // A compaction ask that went down THIS socket has nobody left to answer.
    for (const [sessionId, ask] of [...this.compactAsks]) {
      if (ask.control === conn) {
        this.settleCompactAsk(sessionId, { delivered: false, reason: `device_offline` })
      }
    }

    // VAPP-239: an upstream call that went down THIS socket is lost.
    for (const [callId, ask] of [...this.upstreamAsks]) {
      if (ask.control === conn) {
        this.settleUpstreamAsk(callId, { delivered: false, reason: `device_offline` })
      }
    }

    // #VAPP-325: a webhook call that went down THIS socket is lost.
    for (const [callId, ask] of [...this.hookAsks]) {
      if (ask.control === conn) {
        this.settleHookAsk(callId, { delivered: false, reason: `device_offline` })
      }
    }

    // Device presence eviction.
    if (conn.deviceId) {
      const byDevice = this.devices.get(conn.claims.sub)
      if (byDevice?.get(conn.deviceId) === conn) {
        byDevice.delete(conn.deviceId)
        if (byDevice.size === 0) this.devices.delete(conn.claims.sub)
      }
    }
  }

  // ── Control frames ─────────────────────────────────────────────────────────

  private onControl(conn: Conn, msg: ClientFrame) {
    switch (msg.t) {
      case `online`: {
        if (conn.claims.role !== `control`) return
        // #EXP-2161: a ticket that names its device (a member space's) is
        // that device's presence and no other's.
        if (conn.claims.deviceId && conn.claims.deviceId !== msg.deviceId) return
        let byDevice = this.devices.get(conn.claims.sub)
        // REV-11: a socket re-announcing under a NEW deviceId must evict the
        // entry it registered before — onClose only reclaims the LAST
        // announced id, so without this every extra `online` frame leaked an
        // entry forever (unbounded heap for a hostile control client, and
        // ghost devices whose nudge sends into a dead socket).
        // One control socket owns at most one presence entry.
        if (conn.deviceId && conn.deviceId !== msg.deviceId) {
          if (byDevice?.get(conn.deviceId) === conn) {
            byDevice.delete(conn.deviceId)
          }
        }
        conn.deviceId = msg.deviceId
        conn.servesTunnels = msg.tunnel === 1
        if (!byDevice) {
          byDevice = new Map()
          this.devices.set(conn.claims.sub, byDevice)
        }
        // A reconnect for the same device replaces the old socket.
        const prior = byDevice.get(msg.deviceId)
        if (prior && prior !== conn) {
          prior.sock.close(CLOSE_REPLACED, `replaced`)
        }
        byDevice.set(msg.deviceId, conn)
        return
      }

      // EXP-936: the host's answer to the session's ONE pending
      // `compact_request`, on the CONTROL socket of the device it was sent
      // to (same owner + deviceId); any other socket's verdict is ignored.
      // Never forwarded: the verdict belongs to the web server's awaiting
      // HTTP call alone. A verdict with no ask open is dropped.
      case `compact_verdict`: {
        if (conn.claims.role !== `control` || !conn.deviceId) return
        const ask = this.compactAsks.get(msg.sessionId)
        if (!ask) return
        if (ask.ownerId !== conn.claims.sub || ask.deviceId !== conn.deviceId) return
        this.settleCompactAsk(
          msg.sessionId,
          msg.accepted
            ? { delivered: true, accepted: true }
            : {
                delivered: true,
                accepted: false,
                refusedBecause: msg.refusedBecause ?? `cooldown`,
              }
        )
        return
      }

      // VAPP-239: the device's sealed answer to ONE pending `upstream_call`,
      // from the control socket it went down (same owner + deviceId); any
      // other socket's answer, and an answer with no call open, is dropped.
      case `upstream_answer`: {
        if (conn.claims.role !== `control` || !conn.deviceId) return
        const ask = this.upstreamAsks.get(msg.callId)
        if (!ask || ask.control !== conn) return
        if (ask.ownerId !== conn.claims.sub || ask.deviceId !== conn.deviceId) return
        this.settleUpstreamAsk(msg.callId, { delivered: true, sealed: msg.sealed })
        return
      }

      // #VAPP-325: the device's status for ONE pending `hook_call`, from the
      // control socket it went down (same owner + deviceId); any other
      // socket's answer, and an answer with no call open, is dropped.
      case `hook_answer`: {
        if (conn.claims.role !== `control` || !conn.deviceId) return
        const ask = this.hookAsks.get(msg.callId)
        if (!ask || ask.control !== conn) return
        if (ask.ownerId !== conn.claims.sub || ask.deviceId !== conn.deviceId) return
        this.settleHookAsk(
          msg.callId,
          msg.code === undefined
            ? { delivered: true, status: msg.status }
            : { delivered: true, status: msg.status, code: msg.code }
        )
        return
      }

      // #EXP-1525: a viewer's sealed envelope, up its tunnel to the device.
      case `sealed`: {
        if (conn.claims.role !== `tunnel` || !conn.tunnelId) return
        const tunnel = this.tunnels.get(conn.tunnelId)
        if (!tunnel || tunnel.viewer !== conn) return
        tunnel.control.sock.send(frame({ t: `tunnel_data`, tunnelId: tunnel.tunnelId, data: msg.data }))
        this.tunnelFramesUp += 1
        return
      }

      // #EXP-1525: the device's sealed envelope, down to that tunnel's viewer
      // (only the control socket the tunnel was opened on may write it).
      case `tunnel_data`: {
        const tunnel = this.tunnels.get(msg.tunnelId)
        if (!tunnel || tunnel.control !== conn) return
        if (tunnel.viewer.sock.bufferedAmount() > TUNNEL_HIGH_WATER) {
          this.tunnelsOverflowed += 1
          this.endTunnel(tunnel, `overflow`)
          tunnel.control.sock.send(frame({ t: `tunnel_close`, tunnelId: tunnel.tunnelId }))
          return
        }
        tunnel.viewer.sock.send(frame({ t: `sealed`, data: msg.data }))
        this.tunnelFramesDown += 1
        return
      }

      // #EXP-1525: the device dropped the viewer (bye, refused, no key).
      case `tunnel_close`: {
        const tunnel = this.tunnels.get(msg.tunnelId)
        if (!tunnel || tunnel.control !== conn) return
        this.endTunnel(tunnel, `closed`)
        return
      }

      // NEW-55: the caller's microphone toggled — to the host, once paired.
      case `call_mute`: {
        const call = this.callFor(conn)
        if (!call?.host || call.caller !== conn) return
        call.host.sock.send(frame({ t: `call_mute`, muted: msg.muted }))
        return
      }

      // NEW-55: one flow event from the host — to the caller.
      case `call_event`: {
        const call = this.callFor(conn)
        if (!call || call.host !== conn) return
        if (msg.event.t === `hello`) call.sealed = true
        this.noteHostEvent(call, msg.event)
        call.caller.sock.send(frame({ t: `call_event`, event: msg.event }))
        return
      }

      // NEW-55: either side hangs up (a ringing caller included).
      case `call_end`: {
        const call = this.callFor(conn)
        if (!call) return
        this.endCall(call, conn, msg.reason, true)
        return
      }
    }
  }

  // ── #EXP-1525: sealed tunnels ──────────────────────────────────────────────

  /** A `tunnel` ticket connected: pair it with the control socket of the
   *  session's host device (`deviceId` under `deviceOwnerId`), which must
   *  have announced `tunnel: 1`. Otherwise `tunnel_error` + close: the
   *  viewer reads it as `relayUnavailable` and stays on eNet. */
  private openTunnel(conn: Conn) {
    const { deviceId, deviceOwnerId, sessionId, sub } = conn.claims
    const control =
      deviceId && sessionId ? this.controlFor({ userId: deviceOwnerId ?? sub, deviceId }) : undefined
    const refusal = !control ? `device_offline` : !control.servesTunnels ? `device_unsupported` : null
    if (refusal || !control || !sessionId) {
      this.tunnelsRefused += 1
      conn.sock.send(frame({ t: `tunnel_error`, code: refusal ?? `device_offline` }))
      conn.sock.close(CLOSE_TUNNEL_ENDED, refusal ?? `device_offline`)
      return
    }
    const tunnelId = crypto.randomUUID()
    conn.tunnelId = tunnelId
    const tunnel: Tunnel = {
      tunnelId,
      viewer: conn,
      control,
      lengthTimer: setTimeout(() => this.cutTunnel(tunnel, `renew`), TUNNEL_MAX_MS),
    }
    this.tunnels.set(tunnelId, tunnel)
    this.tunnelsOpened += 1
    control.sock.send(frame({ t: `tunnel_open`, tunnelId, sessionId, userId: sub }))
  }

  /** Remove a tunnel and close its viewer socket. */
  private endTunnel(tunnel: Tunnel, reason: string) {
    clearTimeout(tunnel.lengthTimer)
    this.tunnels.delete(tunnel.tunnelId)
    tunnel.viewer.sock.close(CLOSE_TUNNEL_ENDED, reason)
  }

  /** End a tunnel from here: the viewer's socket, then the device's half. */
  private cutTunnel(tunnel: Tunnel, reason: string) {
    if (this.tunnels.get(tunnel.tunnelId) !== tunnel) return
    this.endTunnel(tunnel, reason)
    tunnel.control.sock.send(frame({ t: `tunnel_close`, tunnelId: tunnel.tunnelId }))
  }

  // ── Ending an account's sockets ────────────────────────────────────────────

  /** Close what `ask` names, and refuse its older tickets from here on.
   *  Whoever may still connect redials with a new one. Returns how many
   *  sockets were closed. */
  disconnect(ask: DisconnectAsk): number {
    const now = Date.now()
    for (const [key, entry] of [...this.disconnected]) {
      if (entry.until <= now) this.disconnected.delete(key)
    }
    const key = JSON.stringify([ask.userId, ask.teamId ?? null])
    const issuedBy = Math.max(ask.issuedBy, this.disconnected.get(key)?.ask.issuedBy ?? 0)
    this.disconnected.set(key, { ask: { ...ask, issuedBy }, until: now + DISCONNECT_MEMORY_MS })
    let closed = 0
    for (const conn of [...this.conns.values()]) {
      if (!disconnects(ask, conn.claims)) continue
      closed += 1
      const tunnel = conn.tunnelId ? this.tunnels.get(conn.tunnelId) : undefined
      if (tunnel?.viewer === conn) this.cutTunnel(tunnel, `ended`)
      else conn.sock.close(CLOSE_UNAUTHORIZED, `ended`)
    }
    return closed
  }

  private endedBefore(claims: SteerTicketClaims): boolean {
    const now = Date.now()
    for (const { ask, until } of this.disconnected.values()) {
      if (until > now && disconnects(ask, claims)) return true
    }
    return false
  }

  // ── Admin (server-to-server HTTP, secret-authed) ──────────────────────────

  /** The control socket of a device, or undefined when it is not connected. */
  private controlFor(device: DeviceRef): Conn | undefined {
    return this.devices.get(device.userId)?.get(device.deviceId)
  }

  /** EXP-481: fire-and-forget check-in nudge to a device's control socket.
   * Returns whether a live socket received it; the heartbeat pickup is the
   * durable path either way. */
  nudge(userId: string, deviceId: string): boolean {
    const control = this.controlFor({ userId, deviceId })
    if (!control) return false
    control.sock.send(frame({ t: `check_in` }))
    return true
  }

  /** Server-side kill (every end the server makes): `kill {sessionId}` down
   *  the control socket of the device running the session. The DB row flip
   *  the device watches is the durable path; this only cuts its latency.
   *  #EXP-2138: `reason` (held-gone.json) is passed on as it is. */
  killSession(sessionId: string, device: DeviceRef, reason?: string): boolean {
    const control = this.controlFor(device)
    if (!control) return false
    control.sock.send(frame({ t: `kill`, sessionId, ...(reason ? { reason } : {}) }))
    return true
  }

  /** EXP-1291: server-side Stop (`sessions.stop`): interrupt the running
   *  turn on the device; the session stays live. */
  interruptSession(sessionId: string, device: DeviceRef): boolean {
    const control = this.controlFor(device)
    if (!control) return false
    control.sock.send(frame({ t: `interrupt`, sessionId }))
    return true
  }

  /** EXP-936: relay the run's own `exponential_sessions_compact` down its
   *  device's control socket and wait for the host's verdict. The host
   *  decides — it holds the context meter, the turn count since the last
   *  compaction and the open-fold state — and the relay only carries the
   *  answer back. One ask per session at a time: a second one while the
   *  first waits reads `busy` rather than queueing behind a verdict that
   *  will answer it too. */
  requestCompaction(
    sessionId: string,
    device: DeviceRef,
    keep?: string
  ): Promise<CompactOutcome> {
    const control = this.controlFor(device)
    if (!control) {
      return Promise.resolve({ delivered: false, reason: `device_offline` })
    }
    if (this.compactAsks.has(sessionId)) {
      return Promise.resolve({ delivered: false, reason: `busy` })
    }
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.compactVerdictTimeouts += 1
        this.settleCompactAsk(sessionId, { delivered: false, reason: `no_verdict` })
      }, COMPACT_VERDICT_TIMEOUT_MS)
      this.compactAsks.set(sessionId, {
        control,
        ownerId: device.userId,
        deviceId: device.deviceId,
        resolve,
        timer,
      })
      this.compactRequests += 1
      control.sock.send(
        frame({
          t: `compact_request`,
          sessionId,
          ...(keep === undefined ? {} : { keep }),
        })
      )
    })
  }

  /** VAPP-239: send `upstream_call {callId}` down the device's control
   *  socket and wait for its sealed answer. */
  requestUpstreamCall(device: DeviceRef, callId: string): Promise<UpstreamCallOutcome> {
    const control = this.controlFor(device)
    if (!control) return Promise.resolve({ delivered: false, reason: `device_offline` })
    if (this.upstreamAsks.has(callId)) return Promise.resolve({ delivered: false, reason: `busy` })
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.upstreamTimeouts += 1
        this.settleUpstreamAsk(callId, { delivered: false, reason: `no_answer` })
      }, UPSTREAM_ANSWER_TIMEOUT_MS)
      this.upstreamAsks.set(callId, { control, ownerId: device.userId, deviceId: device.deviceId, resolve, timer })
      this.upstreamCalls += 1
      control.sock.send(frame({ t: `upstream_call`, callId }))
    })
  }

  /** #VAPP-325: send `hook_call {callId}` down the device's control socket
   *  and wait for its status. Only the id goes down, only a status comes up. */
  requestHookCall(device: DeviceRef, callId: string): Promise<HookCallOutcome> {
    const control = this.controlFor(device)
    if (!control) return Promise.resolve({ delivered: false, reason: `device_offline` })
    if (this.hookAsks.has(callId)) return Promise.resolve({ delivered: false, reason: `busy` })
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.hookTimeouts += 1
        this.settleHookAsk(callId, { delivered: false, reason: `no_answer` })
      }, HOOK_ANSWER_TIMEOUT_MS)
      this.hookAsks.set(callId, { control, ownerId: device.userId, deviceId: device.deviceId, resolve, timer })
      this.hookCalls += 1
      control.sock.send(frame({ t: `hook_call`, callId }))
    })
  }

  private settleHookAsk(callId: string, outcome: HookCallOutcome) {
    const ask = this.hookAsks.get(callId)
    if (!ask) return
    clearTimeout(ask.timer)
    this.hookAsks.delete(callId)
    ask.resolve(outcome)
  }

  private settleUpstreamAsk(callId: string, outcome: UpstreamCallOutcome) {
    const ask = this.upstreamAsks.get(callId)
    if (!ask) return
    clearTimeout(ask.timer)
    this.upstreamAsks.delete(callId)
    ask.resolve(outcome)
  }

  /** EXP-936: answer (or give up on) a session's pending compaction ask. A
   *  no-op when none is open, so every exit path may call it. */
  private settleCompactAsk(sessionId: string, outcome: CompactOutcome) {
    const ask = this.compactAsks.get(sessionId)
    if (!ask) return
    clearTimeout(ask.timer)
    this.compactAsks.delete(sessionId)
    ask.resolve(outcome)
  }

  stats() {
    return {
      connections: this.conns.size,
      devices: [...this.devices.values()].reduce((n, m) => n + m.size, 0),
      calls: this.calls.size,
      tunnels: this.tunnels.size,
    }
  }

  /** EXP-553: monotonic counters since process start (see the field block). */
  counters() {
    return {
      connectionsAccepted: this.connectionsAccepted,
      contentFramesRefused: this.contentFramesRefused,
      compactRequests: this.compactRequests,
      compactVerdictTimeouts: this.compactVerdictTimeouts,
      upstreamCalls: this.upstreamCalls,
      upstreamTimeouts: this.upstreamTimeouts,
      hookCalls: this.hookCalls,
      hookTimeouts: this.hookTimeouts,
      callRings: this.callRings,
      callDeviceOffline: this.callDeviceOffline,
      callBusy: this.callBusy,
      callNoAnswer: this.callNoAnswer,
      callsExpired: this.callsExpired,
      callsSealed: this.callsSealed,
      callsLegacy: this.callsLegacy,
      callFramesForwarded: this.callFramesForwarded,
      callFramesDropped: this.callFramesDropped,
      callFramesSkipped: this.callFramesSkipped,
      callPongs: this.callPongs,
      callReportsLost: this.callReportsLost,
      tunnelsOpened: this.tunnelsOpened,
      tunnelsRefused: this.tunnelsRefused,
      tunnelsOverflowed: this.tunnelsOverflowed,
      tunnelFramesUp: this.tunnelFramesUp,
      tunnelFramesDown: this.tunnelFramesDown,
    }
  }

  // ── NEW-55: voice calls ────────────────────────────────────────────────────

  /** The call room this socket is a MEMBER of (a refused socket never is). */
  private callFor(conn: Conn): CallRoom | undefined {
    if (!conn.callId) return undefined
    const call = this.calls.get(conn.callId)
    if (!call || (call.caller !== conn && call.host !== conn)) return undefined
    return call
  }

  /** A terminal answer on a call socket: error, `bye` with the same outcome,
   *  close — the shape EXP-773's history refusals use, so a client never
   *  mistakes it for a drop. */
  private refuseCall(conn: Conn, code: string) {
    // #FEED-268: who was refused and why (a host that joins after the ring
    // timed out reads `no_such_call` here).
    console.info(`[call ${callTag(conn.claims.callId)}] refused ${conn.claims.role}: ${code}`)
    conn.sock.send(frame({ t: `error`, code }))
    conn.sock.send(frame({ t: `bye`, outcome: code }))
    conn.sock.close(CLOSE_SESSION_ENDED, code)
  }

  /** A caller connected: ring the voice device its ticket names, on that
   *  device's CONTROL socket under its OWNER (`deviceOwnerId ?? sub`, the
   *  EXP-773 lookup) — both ids come from the signed ticket, so a caller can
   *  only ever ring the device the web app decided is the member's. */
  private ringCall(conn: Conn) {
    const { callId, deviceId, agentId } = conn.claims
    if (!callId || !deviceId || !agentId) {
      this.refuseCall(conn, `no_such_call`)
      return
    }
    const ownerId = conn.claims.deviceOwnerId ?? conn.claims.sub
    const control = this.devices.get(ownerId)?.get(deviceId)
    if (!control) {
      this.callDeviceOffline += 1
      this.reportRefused(callId, `device_offline`)
      this.refuseCall(conn, `device_offline`)
      return
    }
    const key = callDeviceKey(ownerId, deviceId)
    // One call per voice device; a replayed ticket (same callId) reads the
    // same way.
    if (this.callsByDevice.has(key) || this.calls.has(callId)) {
      this.callBusy += 1
      this.reportRefused(callId, `busy`)
      this.refuseCall(conn, `busy`)
      return
    }
    // #EXP-1935: its call rang before and is over: a replay, not a call.
    const now = Date.now()
    for (const [rung, until] of this.rungCalls) if (until < now) this.rungCalls.delete(rung)
    if (this.rungCalls.has(callId)) {
      this.refuseCall(conn, `no_such_call`)
      return
    }
    this.rungCalls.set(callId, conn.claims.exp * 1000)
    const call: CallRoom = {
      callId,
      ownerId,
      deviceId,
      caller: conn,
      host: null,
      ringTimer: null,
      lengthTimer: null,
      idleTimer: null,
      lastFrameAt: 0,
      sealed: false,
      rangAt: now,
      pairedAt: null,
      framesUp: 0,
      framesDown: 0,
      lastUpAt: null,
      lastDownAt: null,
      firstDownAt: null,
      framesDropped: 0,
      framesSkipped: 0,
      rang: false,
      ready: false,
      answeredAt: null,
      failedCode: null,
    }
    call.ringTimer = setTimeout(() => {
      call.ringTimer = null
      if (this.calls.get(callId) !== call) return
      this.callNoAnswer += 1
      console.info(`[call ${callTag(callId)}] no host joined within ${CALL_RING_TIMEOUT_MS} ms`)
      this.reportEnd(call, `relay`, `no_answer`)
      this.removeCall(call)
      conn.callId = undefined
      this.refuseCall(conn, `no_answer`)
    }, CALL_RING_TIMEOUT_MS)
    conn.callId = callId
    this.calls.set(callId, call)
    this.callsByDevice.set(key, callId)
    // EXP-1859: a TURN call (a wake phrase heard on the voice device) says
    // its mode and phrase; an ordinary call's ring carries neither.
    const { mode, phrase } = conn.claims
    control.sock.send(
      frame({
        t: `call_ring`,
        callId,
        agentId,
        ...(mode === `call` || mode === `turn` ? { mode } : {}),
        ...(typeof phrase === `string` && phrase ? { phrase } : {}),
      })
    )
    this.callRings += 1
    console.info(`[call ${callTag(callId)}] ring: sent to the device's control socket`)
  }

  /** The voice device answers: admitted only into a RINGING room, and only
   *  when the ticket's account IS the device's owner. */
  private answerCall(conn: Conn) {
    const callId = conn.claims.callId
    const call = callId ? this.calls.get(callId) : undefined
    if (
      !call ||
      call.host ||
      call.ownerId !== conn.claims.sub ||
      conn.claims.deviceId !== call.deviceId
    ) {
      this.refuseCall(conn, `no_such_call`)
      return
    }
    if (call.ringTimer) {
      clearTimeout(call.ringTimer)
      call.ringTimer = null
    }
    call.host = conn
    conn.callId = call.callId
    // NEW-55 review: a paired call ends at CALL_MAX_MS, or after
    // CALL_IDLE_TIMEOUT_MS without a frame either way. EXP-1929: or when
    // EITHER socket sent nothing at all (a frame, a pong) for as long: the
    // caller's stream no longer hides a host that vanished. Both ends get
    // `call_alive` and a ping every CALL_ALIVE_MS (a listening host answers
    // the ping; an end that got a beat ends a call gone quiet itself).
    call.lastFrameAt = Date.now()
    call.caller.lastSeenAt = call.lastFrameAt
    conn.lastSeenAt = call.lastFrameAt
    call.lengthTimer = setTimeout(() => {
      call.lengthTimer = null
      this.expireCall(call, `max_length`)
    }, CALL_MAX_MS)
    call.idleTimer = setInterval(() => {
      const now = Date.now()
      const quiet = (member: Conn) => now - (member.lastSeenAt ?? 0) >= CALL_IDLE_TIMEOUT_MS
      if (now - call.lastFrameAt >= CALL_IDLE_TIMEOUT_MS || quiet(call.caller) || quiet(conn)) {
        this.expireCall(call, `idle`)
        return
      }
      for (const member of [call.caller, conn]) {
        member.sock.send(CALL_ALIVE_FRAME)
        member.sock.ping?.()
      }
    }, CALL_ALIVE_MS)
    const ready = frame({ t: `call_ready` })
    call.caller.sock.send(ready)
    conn.sock.send(ready)
    call.pairedAt = call.lastFrameAt
    console.info(`[call ${callTag(call.callId)}] paired: the host joined ${call.pairedAt - call.rangAt} ms after the ring`)
  }

  /** #FEED-268: ONE line per call that ended: who ended it, why, and what
   *  the room saw (instants and counts only). */
  private logCallEnd(call: CallRoom, by: CallEndReport[`by`], reason: string) {
    // A host that failed the call ended it, whichever socket closed first.
    if (call.failedCode !== null) this.reportEnd(call, `host`, `failed:${call.failedCode}`)
    else this.reportEnd(call, by, reason)
    const now = Date.now()
    const ago = (at: number | null | undefined) => (at == null ? `never` : `${now - at} ms ago`)
    console.info(
      `[call ${callTag(call.callId)}] ended by=${by} reason=${reason} paired=${
        call.pairedAt === null ? `never` : `${call.pairedAt - call.rangAt} ms`
      } lasted=${now - call.rangAt} ms sealed=${call.sealed} up=${call.framesUp} down=${call.framesDown} last_up=${ago(
        call.lastUpAt
      )} last_down=${ago(call.lastDownAt)} caller_seen=${ago(call.caller.lastSeenAt)} host_seen=${ago(call.host?.lastSeenAt)}`
    )
  }

  /** EXP-2110: the host's own events the record counts (types, and the code
   *  of a `failed`; never a text). */
  private noteHostEvent(call: CallRoom, event: Record<string, unknown>) {
    if (event.t === `failed`) {
      call.failedCode = typeof event.code === `string` ? event.code : `other`
      return
    }
    if (event.t === `rang`) call.rang = true
    if (event.t === `ready`) call.ready = true
    if (call.rang && call.ready) call.answeredAt ??= Date.now()
  }

  /** EXP-2110: a ring that was refused. A REPLAY of a call that rings, runs
   *  or ended here says nothing about that call. */
  private reportRefused(callId: string, reason: string) {
    if (this.calls.has(callId) || this.rungCalls.has(callId)) return
    this.pushReport({
      callId,
      rangAt: null,
      pairedAt: null,
      answeredAt: null,
      firstDownAt: null,
      lastUpAt: null,
      lastDownAt: null,
      framesUp: 0,
      framesDown: 0,
      framesDropped: 0,
      framesSkipped: 0,
      endedAt: Date.now(),
      by: `relay`,
      reason,
    })
  }

  private reportEnd(call: CallRoom, by: CallEndReport[`by`], reason: string) {
    this.pushReport({
      callId: call.callId,
      rangAt: call.rangAt,
      pairedAt: call.pairedAt,
      answeredAt: call.answeredAt,
      firstDownAt: call.firstDownAt,
      lastUpAt: call.lastUpAt,
      lastDownAt: call.lastDownAt,
      framesUp: call.framesUp,
      framesDown: call.framesDown,
      framesDropped: call.framesDropped,
      framesSkipped: call.framesSkipped,
      endedAt: Date.now(),
      by,
      reason: reasonCode(reason),
    })
  }

  private pushReport(report: Omit<CallEndReport, `seq`>) {
    this.callReports.push({ seq: ++this.callReportSeq, ...report })
    if (this.callReports.length > CALL_REPORTS_MAX) {
      this.callReports.shift()
      this.callReportsLost += 1
    }
  }

  /** EXP-2110: every ended call not acknowledged yet and every call that
   *  rings or runs NOW, in one snapshot. `ack` = the last number the web
   *  server has stored of THIS process: those go. */
  collectCallReports(ack?: { boot: string; seq: number }) {
    if (ack && ack.boot === this.boot) {
      this.callReports = this.callReports.filter((report) => report.seq > ack.seq)
    }
    return {
      boot: this.boot,
      ended: this.callReports.slice(0, CALL_REPORTS_PAGE),
      more: this.callReports.length > CALL_REPORTS_PAGE,
      live: [...this.calls.values()].map((call) => ({ callId: call.callId, rangAt: call.rangAt, pairedAt: call.pairedAt, answeredAt: call.answeredAt })),
    }
  }

  /** Hang up: the OTHER side gets `call_end` (the sender's reason, or
   *  `dropped` when its socket simply went away) and both sockets close; the
   *  room and its timer are gone. `closeFrom` = false when `from` is the
   *  socket already closing. */
  private endCall(
    call: CallRoom,
    from: Conn,
    reason: string | undefined,
    closeFrom: boolean
  ) {
    // A socket that went away says `dropped`; a `call_end` without a reason
    // is that side's End call.
    this.logCallEnd(call, from === call.caller ? `caller` : `host`, closeFrom ? (reason ?? `hung_up`) : `socket_closed`)
    this.removeCall(call)
    const end = frame({
      t: `call_end`,
      ...(reason === undefined ? {} : { reason }),
    })
    for (const member of [call.caller, call.host]) {
      if (!member) continue
      member.callId = undefined
      if (member === from) {
        if (closeFrom) member.sock.close(CLOSE_SESSION_ENDED, `call_end`)
        continue
      }
      member.sock.send(end)
      member.sock.close(CLOSE_SESSION_ENDED, `call_end`)
    }
  }

  /** NEW-55 review: the relay itself ends a paired call (too long, idle):
   *  both sides get `call_end` with the reason and close. */
  private expireCall(call: CallRoom, reason: string) {
    if (this.calls.get(call.callId) !== call) return
    this.callsExpired += 1
    this.logCallEnd(call, `relay`, reason)
    this.removeCall(call)
    const end = frame({ t: `call_end`, reason })
    for (const member of [call.caller, call.host]) {
      if (!member) continue
      member.callId = undefined
      member.sock.send(end)
      member.sock.close(CLOSE_SESSION_ENDED, `call_end`)
    }
  }

  private removeCall(call: CallRoom) {
    if (call.ringTimer) {
      clearTimeout(call.ringTimer)
      call.ringTimer = null
    }
    if (call.lengthTimer) {
      clearTimeout(call.lengthTimer)
      call.lengthTimer = null
    }
    if (call.idleTimer) {
      clearInterval(call.idleTimer)
      call.idleTimer = null
    }
    if (this.calls.get(call.callId) === call) {
      this.calls.delete(call.callId)
      if (call.host) {
        if (call.sealed) this.callsSealed += 1
        else this.callsLegacy += 1
      }
    }
    const key = callDeviceKey(call.ownerId, call.deviceId)
    if (this.callsByDevice.get(key) === call.callId) {
      this.callsByDevice.delete(key)
    }
  }
}

/** A text frame's `t`, when it is JSON with a string `t`; null otherwise. */
function frameType(raw: string): string | null {
  try {
    const t = (JSON.parse(raw) as { t?: unknown } | null)?.t
    return typeof t === `string` ? t : null
  } catch {
    return null
  }
}
