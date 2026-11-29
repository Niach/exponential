import { TRPCError } from "@trpc/server"
import { z } from "zod"
import { PR_BODY_MAX } from "@/lib/pr-body"
import { ForgeError, forgeFor } from "@/lib/ecode/forge"
import { forgeRepoOf } from "@/lib/ecode/provider-config"

// EXP-1139: rewriting a pull request's title/body on GitHub, for
// `updatePullRequest`, `openPullRequest`'s idempotent re-open and the Guide
// body sync (lib/pull-requests.ts, which owns the guards: membership,
// open-state, the installation link-gate). This maps GitHub's refusal onto
// the same error vocabulary retarget/close use.
//
// EXP-1291: every PR body of a chat is its Guide (`lib/pr-body.ts`,
// re-synced by `syncPullRequestBodies` on every Guide write); a person's
// edit holds until the chat's next Guide write.

/** The `pr_open` limits, so an update can never be refused for a size the
 *  open accepted. */
export const PR_TITLE_MAX = 255
export { PR_BODY_MAX }

export const prUpdateFields = {
  title: z.string().trim().min(1).max(PR_TITLE_MAX).optional(),
  body: z.string().max(PR_BODY_MAX).optional(),
}

export type PrUpdateFields = {
  title?: string
  body?: string
}

/** Nothing to change is a caller mistake, not a no-op: GitHub would accept an
 *  empty PATCH and the agent would believe the description changed. */
export function assertPrUpdateHasFields(fields: PrUpdateFields): void {
  if (fields.title === undefined && fields.body === undefined) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `Pass a title, a body, or both.`,
    })
  }
}

export async function patchPullDescription(opts: {
  /** The repository row (#EXP-2192: its provider picks the forge). */
  repositoryId: string | null
  repoFullName: string
  prNumber: number
  token: string
  fields: PrUpdateFields
}): Promise<void> {
  // #EXP-1614: through the repo's forge.
  const at = await forgeRepoOf({ id: opts.repositoryId, fullName: opts.repoFullName }, opts.token)
  try {
    await (await forgeFor(at)).update(at, {
      number: opts.prNumber,
      title: opts.fields.title,
      body: opts.fields.body,
    })
  } catch (err) {
    if (err instanceof ForgeError) {
      if (err.status === 404) {
        throw new TRPCError({
          code: `NOT_FOUND`,
          message: `Pull request not found on GitHub`,
        })
      }
      if (err.status === 422) {
        throw new TRPCError({
          code: `PRECONDITION_FAILED`,
          message: `GitHub refused the update: ${err.message}`,
        })
      }
      throw new TRPCError({
        code: `INTERNAL_SERVER_ERROR`,
        // FEED-74: the status is the first diagnosis; the message is GitHub's
        // own (never empty — `empty response body (request …)` on a bare 500).
        message: `GitHub update failed (HTTP ${err.status}): ${err.message}`,
      })
    }
    throw err
  }
}
