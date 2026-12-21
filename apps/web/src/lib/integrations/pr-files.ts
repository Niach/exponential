import { TRPCError } from "@trpc/server"
import { fetchPullFiles, type PullFile } from "@/lib/integrations/github-pr"
import { resolveRepoInstallationTokenInfo } from "@/lib/integrations/github-app"
import { TtlPromiseCache } from "@/lib/ttl-promise-cache"

// EXP-1154: every view with an open PR asks for its files, so a warm answer
// must not first resolve an installation token (an uncached App-JWT
// round-trip). Keyed by entry and PR, same 60s as `fetchPullFiles`' own cache, which
// still holds the per-auth-posture answers underneath. Rejections evict.
// EXP-1291: the ONE reader is `pullRequestFiles` (lib/pull-requests.ts).
const prFilesAnswerCache = new TtlPromiseCache<PullFile[]>({
  ttlMs: 60_000,
  maxEntries: 200,
})

export function _clearPrFilesAnswerCache() {
  prFilesAnswerCache.clear()
}

export type PrFilesAnswer = {
  repo: string | null
  prNumber: number | null
  files: PullFile[]
}

/** The changed files of pull request `prNumber` of the entry `repo` (the
 *  diff view's one GitHub read). The caller has already gated membership.
 *  #EXP-2863: read with a token of the entry's own installation only, and
 *  the answer is the entry's (keyed by entry and installation). */
export async function loadPrFiles(
  repo: { id: string; fullName: string; installationId?: number | null; githubId?: number | null },
  prNumber: number | null
): Promise<PrFilesAnswer> {
  if (prNumber == null) {
    return { repo: null, prNumber: null, files: [] }
  }
  try {
    const key = `${repo.id}@${repo.installationId ?? ``}#${repo.fullName}#${prNumber}`
    const files = await prFilesAnswerCache.get(key, async () => {
      const resolved = await resolveRepoInstallationTokenInfo(repo.fullName, {
        fallbackInstallationId: repo.installationId ?? null,
        sameInstallation: true,
        ...(repo.githubId != null ? { repositoryId: repo.githubId } : {}),
      })
      return fetchPullFiles(repo.fullName, prNumber, resolved?.token ?? null)
    })
    return { repo: repo.fullName, prNumber, files }
  } catch (err) {
    throw new TRPCError({
      code: `BAD_GATEWAY`,
      message:
        err instanceof Error ? err.message : `Failed to load changes from GitHub`,
    })
  }
}
