import { TRPCError } from "@trpc/server"
import { and, eq } from "drizzle-orm"
import {
  DEVICE_SANDBOX_COPY,
  isSandboxed,
  sandboxAvailable,
  sandboxDoctorState,
} from "@exp/domain-contract/device-sandbox"
import { db } from "@/db/connection"
import { devices, sessions } from "@/db/schema"

// #EXP-2231 (fixtures/device-sandbox.json STARTS + COMPUTER USE): every
// session start (a root, a child, a move, a continuation) decides here
// whether it runs in its device's sandbox, from the HOST row (the account
// that runs it) and the person its TREE works for (the root's `user_id`).

type Exec = Pick<typeof db, `select`>

/** What a start needs of its host row's sandbox. */
export interface HostSandbox {
  on: boolean
  available: boolean
  label: string
}

/** The sandbox facts of a host `devices` row. */
export function hostSandbox(row: {
  sandbox: boolean | null
  platform: string | null
  doctor: unknown
  label: string | null
}): HostSandbox {
  return {
    on: row.sandbox === true,
    available: sandboxAvailable(row.platform, sandboxDoctorState(row.doctor)),
    label: row.label?.trim() || `This device`,
  }
}

export const sandboxUnavailableMessage = (label: string): string =>
  DEVICE_SANDBOX_COPY.unavailable.replace(`{device}`, label)

/** `sessions.sandboxed` for a start on `device` for the tree of
 *  `treeUserId`; a start it would sandbox where the sandbox is unavailable is
 *  refused (PRECONDITION_FAILED, nothing stored). The owner's own trees never
 *  look at it. A host without the facts (none read) is full access. */
export function startSandboxed(device: { ownerId: string; sandbox?: HostSandbox | null }, treeUserId: string): boolean {
  const sandbox = device.sandbox
  if (!sandbox || !isSandboxed(sandbox.on, treeUserId === device.ownerId)) return false
  if (!sandbox.available) {
    throw new TRPCError({ code: `PRECONDITION_FAILED`, message: sandboxUnavailableMessage(sandbox.label) })
  }
  return true
}

/** The host row's facts read by its (machine, account): for starts that do
 *  not come through `resolveSessionDevice`. */
export async function loadHostSandbox(exec: Exec, deviceId: string, ownerId: string): Promise<HostSandbox | null> {
  const [row] = await exec
    .select({ sandbox: devices.sandbox, platform: devices.platform, doctor: devices.doctor, label: devices.label })
    .from(devices)
    .where(and(eq(devices.deviceId, deviceId), eq(devices.userId, ownerId)))
    .limit(1)
  return row ? hostSandbox(row) : null
}

/** The person a session's tree works for: its root's `user_id`. */
export async function treeUserIdOf(
  exec: Exec,
  session: { id: string; rootId: string; userId: string }
): Promise<string> {
  if (session.rootId === session.id) return session.userId
  const [root] = await exec.select({ userId: sessions.userId }).from(sessions).where(eq(sessions.id, session.rootId)).limit(1)
  return root?.userId ?? session.userId
}

/** A sandboxed session never gets computer use: an explicit request over
 *  MCP is FORBIDDEN (`copy.computerUseOff`); a person's pick is dropped. */
export function assertSandboxComputerUse(args: { sandboxed: boolean; pick: boolean | undefined; viaMcp: boolean }): void {
  if (args.sandboxed && args.viaMcp && args.pick === true) {
    throw new TRPCError({ code: `FORBIDDEN`, message: DEVICE_SANDBOX_COPY.computerUseOff })
  }
}
