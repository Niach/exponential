// #EXP-2366 (cloud-device.json WAKE): only a session send wakes a suspended
// cloud device. `sessions.send` (lib/sessions/send.ts) calls
// `wakeCloudDeviceForSend` with the device its send targets BEFORE it posts
// anything: the spec's `wake` action decides (`runCloudAction`), so a send
// the owner's plan or hours cannot carry, or that finds no room, is refused
// with THE refusal and nothing is posted. A send to a running device only
// marks it active (the idle clock); the wake writes state + event only when
// it actually wakes a suspended device, then kicks the scheduler (the
// host's `resume` goes out at once, not on the next minute).
import { TRPCError } from "@trpc/server"
import { and, eq, ne, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { cloudDevices, devices } from "@/db/schema"
import { CLOUD_DEVICE } from "@exp/domain-contract/cloud-device"
import { DEVICE_SIGNED_OUT } from "@exp/domain-contract/devices-list"
import { runCloudAction, sqlCloudStore } from "./devices"
import { kickCloudScheduler } from "./scheduler"

/** The live cloud device behind a steer deviceId, if it is one. */
export async function cloudDeviceOf(deviceId: string): Promise<{ id: string; state: string; signedOut: boolean } | null> {
  const [row] = await db
    .select({ id: cloudDevices.id, state: cloudDevices.state, signedOut: devices.signedOut })
    .from(cloudDevices)
    .innerJoin(devices, eq(devices.id, cloudDevices.deviceRowId))
    .where(and(eq(devices.deviceId, deviceId), ne(cloudDevices.state, `deleted`)))
    .limit(1)
  return row ?? null
}

class NoChange extends Error {}

/** Refusals the send's own device rules answer (it reports those itself). */
const LEFT_TO_SEND: ReadonlySet<string> = new Set([CLOUD_DEVICE.refusals.notFound.copy])

export type WakeOutcome = `none` | `active` | `woken`

/** Wake (or mark active) the cloud device a send targets; throws the
 *  spec's refusal when the send cannot run there. `none` = not a cloud
 *  device. `use` = work comes to its disk (a send; a sign-in is none): the
 *  first backup counts from there. */
export async function wakeCloudDeviceForSend(
  callerId: string,
  deviceId: string | null | undefined,
  now: Date = new Date(),
  use = true
): Promise<WakeOutcome> {
  if (!deviceId) return `none`
  const device = await cloudDeviceOf(deviceId)
  if (!device) return `none`
  // #EXP-2873: signed out it can take nothing, so nothing runs up its hours.
  if (device.signedOut) throw new TRPCError({ code: `PRECONDITION_FAILED`, message: DEVICE_SIGNED_OUT.refused })
  let woken = false
  try {
    await db.transaction(async (tx) => {
      const before = await sqlCloudStore(tx, now).device(device.id, true)
      if (!before || before.state === `deleted`) throw new NoChange()
      await runCloudAction(sqlCloudStore(tx, now), { action: `wake`, callerId, id: device.id })
      if (before.state !== `suspended`) {
        // Allowed, but nothing to wake: no event row per message.
        throw new NoChange()
      }
      woken = true
    })
  } catch (err) {
    if (err instanceof NoChange) {
      // fall through: only the activity mark
    } else if (err instanceof TRPCError && LEFT_TO_SEND.has(err.message)) {
      return `none`
    } else {
      throw err
    }
  }
  await db
    .update(cloudDevices)
    .set({ lastActiveAt: now, ...(use ? { firstUseAt: sql`coalesce(${cloudDevices.firstUseAt}, ${now})` } : {}) })
    .where(eq(cloudDevices.id, device.id))
  if (woken) kickCloudScheduler()
  return woken ? `woken` : `active`
}

/** After a send whose device was not known up front (an agent's, a root
 *  on the default device): best effort, never fails the send. */
export async function wakeCloudDeviceAfterSend(callerId: string, deviceId: string | null | undefined): Promise<string | null> {
  try {
    await wakeCloudDeviceForSend(callerId, deviceId)
    return null
  } catch (err) {
    return err instanceof TRPCError ? err.message : null
  }
}
