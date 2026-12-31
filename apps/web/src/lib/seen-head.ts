import { TRPCClientError } from "@trpc/client"
import { approvalChanges, approvalRefused, NO_CHANGES_SEEN, type ApprovalChanges, type ApprovalEvent } from "@exp/domain-contract/merge-train"

// #EXP-3000 (merge-train.json `approvalChanges`): what this tab showed of a
// pull request's changes; an approval names that commit. A refusal ("has new
// commits") takes it back until the changes were on screen again.
const states = new Map<string, ApprovalChanges>()

/** `refused` / `shown` = the state moved; `look` = a press asks for the
 *  changes. */
export type SeenChange = `refused` | `shown` | `look`
type Listener = (pullRequestId: string, change: SeenChange) => void
const listeners = new Set<Listener>()

const emit = (pullRequestId: string, change: SeenChange) => {
  for (const listener of [...listeners]) listener(pullRequestId, change)
}

const step = (pullRequestId: string, event: ApprovalEvent) => {
  states.set(pullRequestId, approvalChanges(seenChanges(pullRequestId), event))
}

export const seenChanges = (pullRequestId: string): ApprovalChanges => states.get(pullRequestId) ?? NO_CHANGES_SEEN

export function noteChangesLoaded(pullRequestId: string, headSha: string | null | undefined, files: number): void {
  step(pullRequestId, { type: `loaded`, headSha: headSha ?? null, files })
}

/** The changes themselves are on screen. */
export function noteChangesShown(pullRequestId: string, headSha: string | null): void {
  step(pullRequestId, { type: `shown`, headSha })
  emit(pullRequestId, `shown`)
}

export function noteApprovalRefused(pullRequestId: string): void {
  step(pullRequestId, { type: `refused` })
  emit(pullRequestId, `refused`)
}

/** A press opens the changes: a view whose load failed loads them again. */
export const askForChanges = (pullRequestId: string): void => emit(pullRequestId, `look`)

export function onSeenChanges(listener: Listener): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

/** Whether an approval of `landing` was refused because another commit is
 *  newest by now; then the person looks at that PR first (no Retry). */
export function approvalRefusedAsOld(landing: readonly { id: string; number: number }[], error: unknown): boolean {
  if (!(error instanceof TRPCClientError) || error.data?.code !== `CONFLICT`) return false
  for (const id of approvalRefused(error.message, landing)) noteApprovalRefused(id)
  return true
}
