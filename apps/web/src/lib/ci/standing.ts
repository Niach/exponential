// #EXP-2942: whether a team's CI runners are there. A device whose owner
// switched its CI off (the tray: `runner_paused_team_ids`) is still a runner
// that is set up; it only takes no job until it is switched on again.
import { and, arrayContains, isNull, or, sql } from "drizzle-orm"
import { RUNNER_LOST_MS } from "@exp/ecode"
import { db } from "@/db/connection"
import { devices } from "@/db/schema"
import { ownersDevice, ownersOnly } from "@/lib/ci/owner-devices"
import { servesTeam } from "@/lib/ci/serves-team"

/** The device cap of a build that runs `ci_job` commands. */
export const CI_RUNNER_CAP = `ci-runner`

/** `ci_jobs.held_reason` while none of the team's runners is online. */
export const OFFLINE = `offline`
/** #EXP-2866: one is, but none of an owner's, and only those may take it. */
export const OWNER = `owner`

export type RunnerStanding =
  /** No member's device was ever set up as the team's runner. */
  | { state: `none` }
  | { state: `online` }
  /** Set up, but none is online or switched on; `since` = the last sign of
   *  life of one that is switched on (null = every one is switched off);
   *  `owner` = others are online, but only an owner's may take the work. */
  | { state: `away`; since: Date | null; owner?: true }

/** `owners` (#EXP-2866) = of the owners' own devices only. */
export async function runnerStanding(teamId: string, now: Date = new Date(), owners = false): Promise<RunnerStanding> {
  const rows = await db
    .select({ on: sql<boolean>`${servesTeam(teamId)}`, lastSeenAt: devices.lastSeenAt })
    .from(devices)
    .where(
      and(
        or(servesTeam(teamId), arrayContains(devices.runnerPausedTeamIds, [teamId])),
        isNull(devices.spaceHostId),
        owners ? ownersDevice(teamId) : undefined,
        sql`${devices.caps} ? ${CI_RUNNER_CAP}`
      )
    )
  if (rows.length === 0) return { state: `none` }
  const seen = rows.filter((row) => row.on).map((row) => row.lastSeenAt.getTime())
  if (seen.length === 0) return { state: `away`, since: null }
  const last = Math.max(...seen)
  return now.getTime() - last < RUNNER_LOST_MS ? { state: `online` } : { state: `away`, since: new Date(last) }
}

/** #EXP-2866: the runners a repository's own jobs may go to (`ownersOnly`);
 *  the team having others only = away. */
export async function repositoryStanding(repo: { id: string; teamId: string }, now: Date = new Date()): Promise<RunnerStanding> {
  const team = await runnerStanding(repo.teamId, now)
  if (team.state !== `online` || !(await ownersOnly(repo.id))) return team
  const owners = await runnerStanding(repo.teamId, now, true)
  if (owners.state === `online`) return owners
  return { state: `away`, since: owners.state === `away` ? owners.since : null, owner: true }
}
