import { approvalCall } from "@exp/domain-contract/merge-train"
import { pullRequestCheckCollection } from "@/lib/collections"
import { seenChanges } from "@/lib/seen-head"

/** The commits an approval names, as `pullRequests.merge` takes them. */
export interface SeenHeads {
  headSha?: string
  heads?: Record<string, string>
}

/** #EXP-3000 (merge-train.json `approvalCall`): the PR whose changes the
 *  person opens first, else the commits an approval of `landing` (bottom
 *  first) names. */
export function approvalHeads(landing: readonly { id: string }[], stack: boolean): { look: string | null; seen: SeenHeads } {
  const checks = pullRequestCheckCollection.toArray
  const { look, headSha, heads } = approvalCall(
    landing.map(({ id }) => ({
      id,
      ...seenChanges(id),
      checks: checks.filter((row) => row.pullRequestId === id).map((row) => row.headSha),
    })),
    stack
  )
  return { look, seen: { ...(headSha ? { headSha } : {}), ...(heads ? { heads } : {}) } }
}
