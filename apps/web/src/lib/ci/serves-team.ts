import { arrayContains, or, sql } from "drizzle-orm"
import { devices, teamMembers } from "@/db/schema"

/** #EXP-2305: a CI runner (or eCode job device) serves a team its owner
 *  belongs to, or one the device is shared with. */
export function servesTeam(teamId: string) {
  return or(
    sql`EXISTS (SELECT 1 FROM ${teamMembers} WHERE ${teamMembers.userId} = ${devices.userId} AND ${teamMembers.teamId} = ${teamId})`,
    arrayContains(devices.sharedTeamIds, [teamId])
  )!
}
