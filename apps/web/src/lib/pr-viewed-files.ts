import { createHash } from "node:crypto"
import { and, eq, inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { pullRequestViewedFiles } from "@/db/schema"
import type { ForgeFile } from "@/lib/ecode/forge"

// #EXP-2975 (fixtures/diff/viewed.json): a person's private viewed marks on a
// pull request's files. A mark is on the PATCH, not on the path: its key is
// the hash of what the reader saw, so any change to it has no mark.

/** The patch carries every line its counts promise (a forge may cut one). */
function patchIsWhole(file: ForgeFile): boolean {
  if (!file.patch) return false
  let additions = 0
  let deletions = 0
  for (const line of file.patch.split(`\n`)) {
    if (line.startsWith(`+`)) additions += 1
    else if (line.startsWith(`-`)) deletions += 1
  }
  return additions === file.additions && deletions === file.deletions
}

/** The key of this file's patch. Without the whole patch (binary, too large)
 *  nothing proves the file unchanged, so the key also names the head commit
 *  and the base: the next push makes it unread. No commit known = null. */
export function viewedFileKey(file: ForgeFile, base: string): string | null {
  const whole = patchIsWhole(file)
  if (!whole && !file.headSha) return null
  return createHash(`sha256`)
    .update(
      JSON.stringify([
        file.path,
        file.previousPath,
        file.change,
        file.additions,
        file.deletions,
        file.patch,
        ...(whole ? [] : [file.headSha, base]),
      ])
    )
    .digest(`hex`)
}

/** Which of `keys` this person marked as viewed on this PR. */
export async function viewedFileKeys(
  args: { userId: string; pullRequestId: string },
  keys: readonly (string | null)[]
): Promise<Set<string>> {
  const known = keys.filter((key) => key !== null)
  if (known.length === 0) return new Set()
  const rows = await db
    .select({ fileKey: pullRequestViewedFiles.fileKey })
    .from(pullRequestViewedFiles)
    .where(
      and(
        eq(pullRequestViewedFiles.userId, args.userId),
        eq(pullRequestViewedFiles.pullRequestId, args.pullRequestId),
        inArray(pullRequestViewedFiles.fileKey, known)
      )
    )
  return new Set(rows.map((row) => row.fileKey))
}

export async function writeViewedFile(args: {
  userId: string
  pullRequestId: string
  viewKey: string
  viewed: boolean
}): Promise<void> {
  const row = { userId: args.userId, pullRequestId: args.pullRequestId, fileKey: args.viewKey }
  if (args.viewed) {
    await db.insert(pullRequestViewedFiles).values(row).onConflictDoNothing()
    return
  }
  await db
    .delete(pullRequestViewedFiles)
    .where(
      and(
        eq(pullRequestViewedFiles.userId, row.userId),
        eq(pullRequestViewedFiles.pullRequestId, row.pullRequestId),
        eq(pullRequestViewedFiles.fileKey, row.fileKey)
      )
    )
}
