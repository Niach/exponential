// EXP-1507: eMCP's LOCAL HUB, several MCP servers behind one loopback
// endpoint with a grant per run and an `mcp_calls` row per call. Pure and
// locked by `fixtures/hub.json` (its `$comment` is the spec); the `emcp`
// crate's `hub` replays the same cases.

import fixture from "../fixtures/hub.json" with { type: "json" }
import { type Level, toolVisible } from "./access"
import { argsHash, type CallStatus } from "./audit"
import { listToolNames, splitToolName, type UpstreamAnnotations, upstreamAccess } from "./exposes"

export type HubOutcome = keyof typeof fixture.outcomes

/** What a run may reach: a level per mounted server (not named = none). */
export interface HubGrant {
  servers: Record<string, Exclude<Level, `none`>>
  teamId: string | null
  userId: string | null
}

export interface HubTool {
  name: string
  annotations?: UpstreamAnnotations | null
}

export interface HubServer {
  name: string
  tools: readonly HubTool[]
}

export interface HubRoute {
  server: string
  tool: string
}

const SERVER_NAME = new RegExp(fixture.serverNamePattern)

/** May a server be mounted under `name`? */
export function hubServerNameValid(name: string): boolean {
  return name.length <= fixture.serverNameMax && SERVER_NAME.test(name)
}

/** The run's tools/list: every tool its grant lets it see, qualified. */
export function hubToolList(grant: HubGrant, servers: readonly HubServer[]): { app: string; tool: string; name: string }[] {
  const visible = servers.map((server) => {
    const level: Level = grant.servers[server.name] ?? `none`
    return {
      slug: server.name,
      exposes: server.tools.filter(
        (tool) => !tool.name.includes(`__`) && toolVisible(level, upstreamAccess(tool.annotations)),
      ),
    }
  })
  return listToolNames(visible).filter((listed) => splitToolName(listed.name) !== null)
}

/** Where a call goes: a name on the run's own list, else null (unknown). */
export function hubRoute(grant: HubGrant, servers: readonly HubServer[], name: string): HubRoute | null {
  const listed = hubToolList(grant, servers).find((tool) => tool.name === name)
  return listed ? { server: listed.app, tool: listed.tool } : null
}

/** The row's status and error code for an outcome. */
export function hubOutcomeStatus(outcome: HubOutcome): { status: CallStatus; error: string | null } {
  return { status: fixture.outcomes[outcome] as CallStatus, error: fixture.errors[outcome] }
}

export interface HubAuditRow {
  id: string
  teamId: string | null
  userId: string | null
  clientId: string
  appId: null
  tool: string
  status: CallStatus
  error: string | null
  latencyMs: number
  argsHash: string
  createdAt: string
}

/** The `mcp_calls` row of one hub call (`outcome` = `unknown` when it was
 *  not routed). */
export function hubAuditRow(input: {
  id: string
  grant: HubGrant
  run: string
  name: string
  args: unknown
  outcome: HubOutcome
  latencyMs: number
  createdAtMs: number
}): HubAuditRow {
  const { status, error } = hubOutcomeStatus(input.outcome)
  return {
    id: input.id,
    teamId: input.grant.teamId,
    userId: input.grant.userId,
    clientId: input.run,
    appId: null,
    tool: input.name,
    status,
    error,
    latencyMs: Math.max(0, Math.floor(input.latencyMs)),
    argsHash: argsHash(input.args),
    createdAt: new Date(input.createdAtMs).toISOString(),
  }
}

// #EXP-2680 (event core P5, fixtures/hub.json `events`): the hub forwards an
// upstream's `list_changed` and, for a device-routed server, its
// `events/stream` (SEP-3415 §Push-Based Delivery) to the server.

export const HUB_EVENTS = fixture.events

/** What a `list_changed` notification of a mounted upstream does. */
export function listChangedAction(method: string): `refreshTools` | `refreshEvents` | null {
  if (method === `notifications/tools/list_changed`) return `refreshTools`
  if (method === `notifications/events/list_changed`) return `refreshEvents`
  return null
}

/** The wait before reopening a stream after `attempt` failures (no jitter). */
export function reconnectDelayMs(attempt: number): number {
  return Math.min(HUB_EVENTS.reconnect.maxMs, HUB_EVENTS.reconnect.baseMs * 2 ** Math.min(attempt, 30))
}

export type StreamForward =
  | { kind: `event`; eventId: string; name: string; timestamp: string; data: unknown; cursor: string | null }
  | { kind: `gap`; cursor: string }
  | { kind: `terminated`; error: Record<string, unknown> }

export interface EventStreamState {
  subscriptionId: string | number
  cursor: string | null
  heartbeatMs: number
  lastAt: number
  ended: `terminated` | `graceful` | `dead` | null
  lastError: string | null
}

export type EventStreamInput =
  | { at: number; notification: { method: string; params?: Record<string, unknown> } }
  | { at: number; result: Record<string, unknown> }
  | { at: number; tick: true }

const SUBSCRIPTION_ID_KEY = `io.modelcontextprotocol/subscriptionId`

/** A stream just opened from `cursor` at `at`. */
export function eventStreamOpen(subscriptionId: string | number, cursor: string | null, at = 0): EventStreamState {
  return { subscriptionId, cursor, heartbeatMs: HUB_EVENTS.heartbeatMs, lastAt: at, ended: null, lastError: null }
}

/** One input into the stream: the next state and what to forward. */
export function eventStreamStep(state: EventStreamState, input: EventStreamInput): { state: EventStreamState; forward: StreamForward[] } {
  if (state.ended) return { state, forward: [] }
  if (`tick` in input) {
    const dead = input.at - state.lastAt >= HUB_EVENTS.deadAfterHeartbeats * state.heartbeatMs
    return { state: dead ? { ...state, ended: `dead` } : state, forward: [] }
  }
  if (`result` in input) return { state: { ...state, ended: `graceful` }, forward: [] }
  const params = input.notification.params ?? {}
  const meta = params._meta as Record<string, unknown> | undefined
  if (meta?.[SUBSCRIPTION_ID_KEY] !== state.subscriptionId) return { state, forward: [] }
  const next: EventStreamState = { ...state, lastAt: input.at }
  const cursor = typeof params.cursor === `string` ? params.cursor : null
  switch (input.notification.method) {
    case `notifications/events/active`: {
      if (cursor !== null) next.cursor = cursor
      if (typeof params.heartbeatMs === `number` && params.heartbeatMs > 0) next.heartbeatMs = params.heartbeatMs
      return { state: next, forward: params.truncated === true && cursor !== null ? [{ kind: `gap`, cursor }] : [] }
    }
    case `notifications/events/event`: {
      if (typeof params.eventId !== `string` || typeof params.name !== `string` || typeof params.timestamp !== `string`) return { state: next, forward: [] }
      if (cursor !== null) next.cursor = cursor
      return {
        state: next,
        forward: [{ kind: `event`, eventId: params.eventId, name: params.name, timestamp: params.timestamp, data: params.data ?? null, cursor }],
      }
    }
    case `notifications/events/heartbeat`:
      if (cursor !== null) next.cursor = cursor
      return { state: next, forward: [] }
    case `notifications/events/error`: {
      const error = params.error as { message?: unknown } | undefined
      next.lastError = typeof error?.message === `string` ? error.message : `error`
      return { state: next, forward: [] }
    }
    case `notifications/events/terminated`: {
      const error = (params.error && typeof params.error === `object` ? params.error : {}) as Record<string, unknown>
      return { state: { ...next, ended: `terminated` }, forward: [{ kind: `terminated`, error }] }
    }
    default:
      return { state: next, forward: [] }
  }
}
