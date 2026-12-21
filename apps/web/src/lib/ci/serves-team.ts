import { arrayContains } from "drizzle-orm"
import { devices } from "@/db/schema"

/** #EXP-2305 (device-sharing.json `dispatchCases`): a CI runner or an eCode
 *  job device serves exactly the teams its owner picked (`runner_team_ids`);
 *  the owner's membership and the session shares are not read. */
export function servesTeam(teamId: string) {
  return arrayContains(devices.runnerTeamIds, [teamId])
}
