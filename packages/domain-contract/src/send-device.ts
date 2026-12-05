// #VAPP-341 (fixtures/send-device.json): the device id a `sessions.send`
// `deviceId` names, when an app handed it a devices ROW id. Server-only.
import fixture from "../fixtures-runtime/send-device.json"

export const SEND_DEVICE = fixture

export type SendDeviceRow = { id: string; deviceId: string; userId: string; sharedTeamIds: readonly string[] | null }

export function sendDeviceId<T extends string | null | undefined>(given: T, rows: readonly SendDeviceRow[], callers: readonly string[]): T | string {
  if (!given) return given
  if (rows.some((r) => r.deviceId === given)) return given
  const row = rows.find((r) => r.id === given && (callers.includes(r.userId) || (r.sharedTeamIds ?? []).length > 0))
  return row ? row.deviceId : given
}
