// The one authority for whether a sign-in acts from a device the account has
// vouched for. Read-only; it never throws a refusal — each caller decides
// what to do with the answer (steer.tunnelTicket, install-approvals, and the
// sign-in rule all share it). Grouped with resolveTeamAccess as the access
// surface.
import { and, eq, inArray, isNull } from "drizzle-orm"
import { installApprovals, installs } from "@/db/schema"
import { apikeys, authSessions } from "@/db/auth-schema"
import type { Reader } from "@/lib/sessions/tree-keys"

/** Install approval launched on this day. An install whose row predates it
 *  may be in daily use without an approve chain the server ever learned (its
 *  account's trusted devices send the missing rows only on their next pass),
 *  so it counts as already-vouched until then. The date is fixed in code and
 *  the server never reads a timestamp the device sends — the row's own
 *  `created_at`, which `installs.register` leaves untouched for an existing
 *  install, is the only input. */
export const APPROVAL_CUTOFF = new Date(`2026-11-24T00:00:00.000Z`)

/** The day `installs.sign_in_id` began to be recorded. A sign-in made before
 *  it may have a daily-use device that registered without the field, so such a
 *  sign-in can stand in for a vouched legacy device; a sign-in made on or after
 *  it always carries the field, so a later sign-in that never registered a
 *  device cannot stand in for one. Read only from the sign-in row's own
 *  `created_at` (`auth_sessions` or `apikeys`); a row that cannot be found
 *  counts as made after. */
export const SIGN_IN_TRACKING_CUTOFF = new Date(`2026-12-27T00:00:00.000Z`)

export type SignInApproval = `approved` | `old` | `waiting` | `none`

type ReachRow = { id: string; approver: string | null; subject: string; kind: string }

/** The install ids of `userId` reachable by following `approve` edges out
 *  from a valid `root` of the account. A root seeds the set (self-signed:
 *  subject === approver). Removed installs still count as LINKS — a device
 *  removed later does not break the chain under it — so approvers are not
 *  filtered by liveness; `liveOnly` (the default) then keeps only installs
 *  that are themselves still live. This mirrors the client's own
 *  `reconcile_trust` chain (install-trust.json): the server decides nothing
 *  about trust, it only reports the same reachability its checks need. */
export async function reachableFromRoot(database: Reader, userId: string, liveOnly = true): Promise<Set<string>> {
  const all = await database.select({ id: installs.id, revokedAt: installs.revokedAt }).from(installs).where(eq(installs.userId, userId))
  if (all.length === 0) return new Set()
  const ids = all.map((row) => row.id)
  const rows: ReachRow[] = (
    await database
      .select({ id: installApprovals.id, approver: installApprovals.approverInstallId, subject: installApprovals.subjectInstallId, kind: installApprovals.kind })
      .from(installApprovals)
      .where(inArray(installApprovals.subjectInstallId, ids))
  ).filter((row) => ids.includes(row.subject))
  const reach = new Set<string>(rows.filter((row) => row.kind === `root`).map((row) => row.subject))
  const edges = rows.filter((row) => row.kind === `approve`)
  for (let changed = true; changed; ) {
    changed = false
    for (const edge of edges) {
      if (edge.approver && reach.has(edge.approver) && !reach.has(edge.subject)) {
        reach.add(edge.subject)
        changed = true
      }
    }
  }
  if (!liveOnly) return reach
  const live = new Set(all.filter((row) => !row.revokedAt).map((row) => row.id))
  return new Set([...reach].filter((id) => live.has(id)))
}

/** Whether the sign-in row itself was made before the field was recorded. The
 *  id is an `auth_sessions` id or an API key's id, so both are tried; a row
 *  that is not found counts as made after the cut-off (the safe side). */
async function signInPredatesTracking(database: Reader, signInId: string): Promise<boolean> {
  const session = await database.select({ createdAt: authSessions.createdAt }).from(authSessions).where(eq(authSessions.id, signInId)).limit(1)
  if (session.length > 0) return session[0]!.createdAt.getTime() < SIGN_IN_TRACKING_CUTOFF.getTime()
  const key = await database.select({ createdAt: apikeys.createdAt }).from(apikeys).where(eq(apikeys.id, signInId)).limit(1)
  if (key.length > 0) return key[0]!.createdAt.getTime() < SIGN_IN_TRACKING_CUTOFF.getTime()
  return false
}

/** What the caller's sign-in acts as. `signInId` is an `auth_sessions` id or
 *  an API key's id, as stored in `installs.sign_in_id`.
 *  - `approved`: a live install on this sign-in is reachable from a root.
 *  - `old`: none approved, but a live install on it predates the approval
 *    cut-off; or (the legacy case) the sign-in was itself made before the
 *    field was recorded, has never had a device of its own, and the account
 *    still holds a vouched live device that carries no `sign_in_id`.
 *  - `waiting`: only new, un-approved installs on this sign-in.
 *  - `none`: no live install on this sign-in and no legacy device to stand in. */
export async function signInApproval(database: Reader, args: { userId: string; signInId: string | null | undefined }): Promise<SignInApproval> {
  if (!args.signInId) return `none`
  const rows = await database
    .select({ id: installs.id, createdAt: installs.createdAt })
    .from(installs)
    .where(and(eq(installs.userId, args.userId), eq(installs.signInId, args.signInId), isNull(installs.revokedAt)))
  if (rows.length === 0) {
    // A sign-in with no live device of its own stands in for a vouched device
    // only when ALL THREE hold, else `none`:
    //  1. the sign-in itself was made before the field was recorded — a sign-in
    //     made after always carries it, so one that simply never registered a
    //     device cannot stand in for one;
    //  2. it has NEVER had a device of its own (removed ones included), so
    //     removing a device cannot move a sign-in from `waiting` to `old`;
    //  3. the account still holds a live device with no `sign_in_id` that is
    //     itself vouched (reachable from a root, or registered before the
    //     approval cut-off) — the real legacy computer this stands in for.
    if (!(await signInPredatesTracking(database, args.signInId))) return `none`
    const everHad =
      (await database.select({ id: installs.id }).from(installs).where(and(eq(installs.userId, args.userId), eq(installs.signInId, args.signInId))).limit(1)).length > 0
    if (everHad) return `none`
    const legacy = await database
      .select({ id: installs.id, createdAt: installs.createdAt })
      .from(installs)
      .where(and(eq(installs.userId, args.userId), isNull(installs.signInId), isNull(installs.revokedAt)))
    if (legacy.length === 0) return `none`
    const reach = await reachableFromRoot(database, args.userId)
    return legacy.some((row) => reach.has(row.id) || row.createdAt.getTime() < APPROVAL_CUTOFF.getTime()) ? `old` : `none`
  }
  const reach = await reachableFromRoot(database, args.userId)
  if (rows.some((row) => reach.has(row.id))) return `approved`
  if (rows.some((row) => row.createdAt.getTime() < APPROVAL_CUTOFF.getTime())) return `old`
  return `waiting`
}

/** Whether the account has ever had an approved device — a live or REMOVED
 *  install reachable from a root. A relay ticket is still served while this is
 *  false (the account has no vouched device to protect yet, and a first
 *  device may still claim the root); step 2 needs it for `claimRoot`. */
export async function accountHadApproved(database: Reader, userId: string): Promise<boolean> {
  return (await reachableFromRoot(database, userId, false)).size > 0
}
