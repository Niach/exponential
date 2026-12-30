import { TRPCError } from "@trpc/server"
import { and, eq } from "drizzle-orm"
import {
  DEVICE_SANDBOX_COPY,
  isSandboxed,
  sandboxAvailable,
  sandboxDoctorState,
} from "@exp/domain-contract/device-sandbox"
import { sessions, type Session } from "@/db/schema"
import { isMemberInTx } from "@/lib/auth/membership"
import type { Tx } from "@/lib/sessions/tx"

// #EXP-2231 (fixtures/device-sandbox.json STARTS + COMPUTER USE): every
// session start (a root, a child, a move, a continuation) decides here
// whether it runs in its device's sandbox, from the HOST row (the account
// that runs it) and the person its TREE works for (the root's `user_id`).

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

export const SANDBOXED_CHAT_OVER = `The person who started this chat is no longer in the team. Start a new chat to go on.`

type TreeRoot = Pick<Session, `id` | `userId` | `teamId` | `endReason`>

/** A tree with anything that ran in the sandbox for its starter goes on only
 *  while they are in the team. Once they left, or their account's deletion
 *  handed the tree to the device's owner (`handed_over`), nothing starts in it
 *  again, on any device. */
export async function assertSandboxedTreeGoesOn(tx: Tx, root: TreeRoot): Promise<void> {
  if (root.endReason !== `handed_over`) {
    if (await isMemberInTx(tx, root.userId, root.teamId)) return
    const [boxed] = await tx
      .select({ id: sessions.id })
      .from(sessions)
      .where(and(eq(sessions.rootId, root.id), eq(sessions.sandboxed, true)))
      .limit(1)
    if (!boxed) return
  }
  throw new TRPCError({ code: `PRECONDITION_FAILED`, message: SANDBOXED_CHAT_OVER })
}

/** `startSandboxed` for a start inside `session`'s tree. */
export async function startSandboxedInTree(
  tx: Tx,
  device: { ownerId: string; sandbox?: HostSandbox | null },
  session: { id: string; rootId: string; userId: string }
): Promise<boolean> {
  const [root] = await tx.select().from(sessions).where(eq(sessions.id, session.rootId)).limit(1)
  if (root) await assertSandboxedTreeGoesOn(tx, root)
  return startSandboxed(device, root?.userId ?? session.userId)
}

/** A sandboxed session never gets computer use: an explicit request over
 *  MCP is FORBIDDEN (`copy.computerUseOff`); a person's pick is dropped. */
export function assertSandboxComputerUse(args: { sandboxed: boolean; pick: boolean | undefined; viaMcp: boolean }): void {
  if (args.sandboxed && args.viaMcp && args.pick === true) {
    throw new TRPCError({ code: `FORBIDDEN`, message: DEVICE_SANDBOX_COPY.computerUseOff })
  }
}
