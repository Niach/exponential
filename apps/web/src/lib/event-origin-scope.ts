// #EXP-2677 (@exp/emcp fixtures/events.json `origin`): what caused the
// writes of the current call stack when it was not a person or session
// acting directly: `app:<appId>` (an app binding, the apps broker's
// `viaAppId`) or `upstream:<serverId>` (an upstream MCP server's event).
// Every event emitted inside stamps `events.origin` (echo suppression).
// #VAPP-347: `run:<appId>` = written by an app's handler or trigger run
// (@exp/eengine fixtures/express-events.json, the loop guard): it holds
// through every binding the run passes (an app call inside it stays a run's).
// Free of server imports: `lib/trpc.ts` wraps calls in it.
import { AsyncLocalStorage } from "node:async_hooks"

const scope = new AsyncLocalStorage<string>()

export const appOrigin = (appId: string) => `app:${appId}`
export const upstreamOrigin = (serverId: string) => `upstream:${serverId}`
export { runOrigin } from "@exp/eengine/express-events"

/** Runs `fn` with `origin` stamped on every event it emits (null = none). */
export function runWithEventOrigin<T>(origin: string | null, fn: () => T): T {
  if (scope.getStore()?.startsWith(`run:`)) return fn()
  return origin ? scope.run(origin, fn) : fn()
}

/** The origin of the current call stack, if any. */
export function currentEventOrigin(): string | null {
  return scope.getStore() ?? null
}
