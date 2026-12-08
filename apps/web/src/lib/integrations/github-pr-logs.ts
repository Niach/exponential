// #EXP-2579 (emcp pr-get.json): `pr get`'s failing-job log excerpts. A
// GitHub integration module (forge-seam.test: lib/pull-requests.ts imports
// no GitHub module).
import type { PullRequest } from "@/db/schema"
import { jobIdFromUrl, logExcerpt, PR_GET_MAX_JOBS } from "@exp/emcp/pr-get"
import { githubLogText } from "@/lib/ci/github-runs"
import { githubApiHeaders } from "@/lib/integrations/github-app"
import { githubFetch } from "@/lib/integrations/github-client"
import { loadRepository, resolveGatedRepoToken } from "@/lib/trpc/repositories"

/** #EXP-2579 (emcp pr-get.json): the failing checks' GitHub Actions log
 *  excerpts (required first, at most PR_GET_MAX_JOBS). Never throws: a log
 *  that cannot be read answers `excerpt: null` with a note. */
export async function pullRequestFailingLogs(
  pr: PullRequest,
  failing: readonly { name: string; url: string | null; required: boolean }[]
): Promise<{ name: string; url: string | null; excerpt: string | null; note?: string }[]> {
  const picked = [...failing].sort((a, b) => Number(b.required) - Number(a.required)).slice(0, PR_GET_MAX_JOBS)
  if (picked.length === 0) return []
  let repo: Awaited<ReturnType<typeof loadRepository>> | null = null
  let token: string | null = null
  try {
    repo = await loadRepository(pr.repositoryId)
    token = repo.provider === `ecode` ? null : await resolveGatedRepoToken(repo)
  } catch {
    // Answered per job below.
  }
  return Promise.all(
    picked.map(async (check) => {
      const jobId = jobIdFromUrl(check.url)
      if (!jobId || !repo) return { ...check, excerpt: null, note: `No GitHub Actions job log behind this check: open its url.` }
      if (!token) return { ...check, excerpt: null, note: `The GitHub App has no access to ${repo.fullName}.` }
      try {
        const res = await githubFetch(`/repos/${repo.fullName}/actions/jobs/${jobId}/logs`, { headers: githubApiHeaders(token) })
        if (res.status === 403) return { ...check, excerpt: null, note: `The GitHub App cannot read workflow logs on ${repo.fullName}: it needs the Actions permission.` }
        if (!res.ok) return { ...check, excerpt: null, note: `GitHub returned ${res.status} reading the log (still running, or gone).` }
        return { ...check, excerpt: logExcerpt(githubLogText(await res.text())) }
      } catch (e) {
        return { ...check, excerpt: null, note: e instanceof Error ? e.message : String(e) }
      }
    })
  )
}
