import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"

/** #EXP-2994 (pr-checks.json FIRST): an owner's Run checks first | Stop
 *  running first; a refusal or a failure is a toast. */
export async function setChecksFirst(pullRequestId: string, first: boolean): Promise<void> {
  try {
    const { refused } = await trpc.pullRequests.runFirst.mutate({ pullRequestId, first }, SKIP_ERROR_TOAST)
    if (refused) failedAction(`update`, `the order of the checks`, refused)
  } catch (error) {
    failedAction(`update`, `the order of the checks`, error, { retry: () => void setChecksFirst(pullRequestId, first) })
  }
}
