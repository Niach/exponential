// #FEED-334: an app is team-scoped (its records, `~/` links and the viewer
// all resolve to the app's team), so an `exponential_*` call an app runs (an
// action step or function on a host's checked claim, or the broker's exposed
// tool: the request `via-app.ts` tags) defaults a missing `teamId` to the
// APP's team wherever a session's call would default it to its session's
// team (or fail without one). An explicit `teamId` always wins and keeps the
// handler's own access checks; a teamId that only FILTERS across teams (an
// issues or boards list) stays unset, so the call reads what it read before.
import { and, eq, isNull } from "drizzle-orm"
import type { z } from "zod"
import { db } from "@/db/connection"
import { apps } from "@/db/schema"
import { viaAppOf } from "./via-app"

const present = (v: unknown) => v !== undefined && v !== null && v !== ``

/** The `teamId` field of an op's input schema: absent, required or optional. */
function teamIdField(schema: z.ZodType | undefined): `none` | `required` | `optional` {
  const field = (schema as { shape?: Record<string, z.ZodType> } | undefined)?.shape?.teamId
  if (!field) return `none`
  return field.safeParse(undefined).success ? `optional` : `required`
}

/** Does an app-run call of `tool` (the per-operation name, `sessions_send`,
 *  `events_emit`) default its missing `teamId` to the app's team? */
export function defaultsToAppTeam(tool: string, schema: z.ZodType | undefined, args: Record<string, unknown>, confined: boolean): boolean {
  if (present(args.teamId)) return false
  // A start is a new root only without a target (a session, a parent, an
  // agent's conversation, an app's editor): those carry their own team.
  if (tool === `sessions_send`) return !present(args.sessionId) && !present(args.parentId) && !present(args.agentId) && !present(args.appId)
  const field = teamIdField(schema)
  if (field === `none`) return false
  if (field === `required`) return true
  // Optional = "your session's team" (else an error outside a session).
  if (tool.startsWith(`apps_`) || tool === `events_emit` || tool === `events_list` || tool === `devices_list`) return true
  if (tool === `repositories_runs`) return !present(args.repositoryId)
  // A full connection lists every team's sessions; a confined one needs one.
  if (tool === `sessions_list`) return confined
  return false
}

/** The live app's team (null = deleted or unknown). */
export async function appTeamId(appId: string): Promise<string | null> {
  const [row] = await db.select({ teamId: apps.teamId }).from(apps).where(and(eq(apps.id, appId), isNull(apps.deletedAt))).limit(1)
  return row?.teamId ?? null
}

/** The call's arguments with the app's team filled in when the request runs
 *  for an app and the op defaults it; the arguments themselves otherwise. */
export async function withAppTeam(
  request: Request,
  tool: string,
  schema: z.ZodType | undefined,
  args: Record<string, unknown>,
  confined: boolean,
  teamOf: (appId: string) => Promise<string | null> = appTeamId
): Promise<Record<string, unknown>> {
  const appId = viaAppOf(request)
  if (!appId || !defaultsToAppTeam(tool, schema, args, confined)) return args
  const teamId = await teamOf(appId)
  return teamId ? { ...args, teamId } : args
}
