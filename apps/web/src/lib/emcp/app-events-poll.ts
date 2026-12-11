// #VAPP-347 (event core P4; @exp/eengine fixtures/express-events.json): the
// live data of an app running as an MCP App (the genUI view inside Claude,
// ChatGPT: packages/mcp-apps/src/genui/mcp-host.ts `pollAppEvents`).
// `exponential_events_poll` is APP-ONLY (SEP-1865 `#### Visibility:`
// `_meta.ui.visibility: ["app"]`: a host never lists it to the model and
// takes it from the view only): for the open screen's `params`, the events
// after `cursor` that one of the app's `on` handlers listens to in a VIEW
// (`matchHandlers` with the params), read through THE feed P2 serves
// `events/poll` from (`lib/events-feed.ts` `pollEvents`: the same teams,
// the same opaque cursor, the same horizon), answered in SEP-3415
// `### Poll-Based Delivery`'s result shape. The view re-reads its bindings
// on any event. External hosts only (`server.ts`), like the views.
//
// It also hands the apps' declared events to `events/list`
// (`registerEventDescriptorSource`, express-events.json `descriptorCases`).
import { and, eq, isNull } from "drizzle-orm"
import { z } from "zod"
import type { McpServer } from "@modelcontextprotocol/server"
import { handlerParams, matchHandlers, patternMatches } from "@exp/eengine/express-events"
import { EVENTS_LIMITS } from "@exp/emcp/events"
import { db } from "@/db/connection"
import { apps } from "@/db/schema"
import { eventDescriptors, EventFeedError, pollEvents, readableTeamIds, registerEventDescriptorSource, SERVER_EVENT_NAMES, type EventDescriptor } from "@/lib/events-feed"
import { logEvent, teamAppEventDescriptors } from "@/lib/apps/app-events"
import { err, ok } from "./helpers"
import type { McpAccess } from "./scope"

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

export const EVENTS_POLL_TOOL = `exponential_events_poll`

let registered = false
/** The apps' declared events in `events/list` (once per process). */
export function registerAppEventDescriptors(): void {
  if (registered) return
  registered = true
  registerEventDescriptorSource(async (teamIds): Promise<EventDescriptor[]> => {
    const out: EventDescriptor[] = []
    for (const teamId of teamIds) {
      for (const d of await teamAppEventDescriptors(teamId)) {
        out.push({ name: d.name, description: `An app's event`, delivery: [`poll`, `push`], inputSchema: { type: `object`, properties: {} }, payloadSchema: d.payloadSchema ?? { type: `object` } })
      }
    }
    return out
  })
}

type Handler = { event: string; args?: Record<string, unknown> }

/** The handlers a view with `params` listens with (every `$params` bound). */
export function activeHandlers(on: unknown, params: Record<string, string>): Handler[] {
  return (Array.isArray(on) ? on : []).filter((h): h is Handler => isObject(h) && typeof h.event === `string` && handlerParams(h).every((p) => params[p] !== undefined && params[p] !== ``))
}

/** The board every active handler pins (`boardId`), when they all pin the same one. */
export function pinnedBoard(handlers: readonly Handler[], params: Record<string, string>): string | null {
  const boards = handlers.map((h) => {
    const v = isObject(h.args) ? h.args.boardId : undefined
    const ref = typeof v === `string` ? /^\$params\.(\w+)$/.exec(v) : null
    return ref ? (params[ref[1]!] ?? null) : typeof v === `string` ? v : null
  })
  return boards.length > 0 && boards.every((b) => b !== null && b === boards[0]) ? boards[0]! : null
}

export async function appEventsPoll(userId: string, access: McpAccess, args: { slug: string; teamId: string; params?: Record<string, string>; cursor?: string | null; maxEvents?: number }) {
  const params = args.params ?? {}
  const [app] = await db
    .select({ slug: apps.slug, express: apps.express })
    .from(apps)
    .where(and(eq(apps.teamId, args.teamId), eq(apps.slug, args.slug), isNull(apps.deletedAt)))
    .limit(1)
  if (!app) throw new EventFeedError(`notFound`, `No app ${args.slug}`, { kind: `app`, slug: args.slug })
  const body = isObject(app.express) && isObject(app.express.body) ? app.express.body : {}
  const handlers = activeHandlers(body.on, params)
  const board = pinnedBoard(handlers, params)
  const filter = { teamId: args.teamId, ...(board ? { boardId: board } : {}) }
  const teams = await readableTeamIds(userId, access, filter)
  // The names the handlers' patterns cover among what the team can emit.
  const known = new Set([...SERVER_EVENT_NAMES, ...(await eventDescriptors(teams.includes(args.teamId) ? [args.teamId] : [])).map((d) => d.name)])
  const names = [...known].filter((n) => handlers.some((h) => patternMatches(h.event, n, app.slug)))
  if (names.length === 0) return { events: [], cursor: args.cursor ?? null, truncated: false, hasMore: false, nextPollMs: EVENTS_LIMITS.nextPollMs * 5 }
  const result = await pollEvents({ names, filter, visibleTeamIds: teams, cursor: args.cursor ?? null, maxEvents: args.maxEvents })
  const events = result.events
    .filter((e) => matchHandlers({ app: { slug: app.slug }, body, event: logEvent(e.row), params }).length > 0)
    .map(({ eventId, name, timestamp, data }) => ({ eventId, name, timestamp, data }))
  return { events, cursor: result.cursor, truncated: result.truncated, hasMore: result.hasMore, nextPollMs: EVENTS_LIMITS.nextPollMs }
}

export function registerAppEventsPoll(server: McpServer, userId: string, access: McpAccess): void {
  registerAppEventDescriptors()
  server.registerTool(
    EVENTS_POLL_TOOL,
    {
      title: `App events`,
      description: `App views only: the live events of an open app screen after cursor (SEP-3415 poll result).`,
      inputSchema: z.object({
        slug: z.string().min(1).max(64),
        teamId: z.uuid(),
        params: z.record(z.string(), z.string()).optional(),
        cursor: z.string().max(200).nullable().optional(),
        maxEvents: z.number().int().min(1).max(500).optional(),
      }),
      annotations: { readOnlyHint: true },
      _meta: { ui: { visibility: [`app`] } },
    } as never,
    (async (args: { slug: string; teamId: string; params?: Record<string, string>; cursor?: string | null; maxEvents?: number }) => {
      try {
        return ok(await appEventsPoll(userId, access, args))
      } catch (e) {
        return err(e)
      }
    }) as never
  )
}
