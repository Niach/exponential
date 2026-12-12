// #EXP-2715: the agent's device in SQL, read from `agents.defaults` (the
// legacy `agents.device_id` is gone).
import { sql, type SQL } from "drizzle-orm"
import { agents } from "@/db/schema"

/** Its device id; '' = none, like the legacy column. */
export const agentDeviceIdSql = sql<string>`coalesce(${agents.defaults}->>'deviceId', '')`

/** The agents on `deviceId` ('' = the ones with none), over
 *  `idx_agents_defaults_device`. */
export function agentOnDevice(deviceId: string): SQL {
  return deviceId
    ? sql`(${agents.defaults}->>'deviceId') = ${deviceId}`
    : sql`(${agents.defaults}->>'deviceId') IS NULL`
}
