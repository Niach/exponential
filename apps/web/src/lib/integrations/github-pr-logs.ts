// #EXP-2579 (emcp pr-get.json): `pr get`'s failing-job log excerpts. A
// GitHub integration module (forge-seam.test: lib/pull-requests.ts imports
// no GitHub module). #FEED-407: a check our own CI wrote reads its job's log
// from our log store instead.
import type { PullRequest } from "@/db/schema"
import { jobIdFromUrl, logExcerpt, ownJobIdFromUrl, PR_GET_MAX_JOBS, PR_GET_OWN_LOG_TAIL_BYTES } from "@exp/emcp/pr-get"
import { githubLogText } from "@/lib/ci/github-runs"
import { readLogTail } from "@/lib/ci/logs"
import { ownCiJobOfPullRequest } from "@/lib/ci/own-checks"
import { githubApiHeaders } from "@/lib/integrations/github-app"
import { githubFetch } from "@/lib/integrations/github-client"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { loadRepository, resolveGatedRepoToken } from "@/lib/trpc/repositories"

/** #EXP-2579 (emcp pr-get.json): the failing checks' log excerpts: GitHub
 *  Actions jobs and (#FEED-407) our own CI's jobs of this PR's head commit;
 *  required first, at most PR_GET_MAX_JOBS. Never throws: a log that cannot
 *  be read answers `excerpt: null` with a note. */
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
      // Only a URL on this server (`ciRunUrl`) names one of our jobs.
      const ownJobId = check.url?.startsWith(`${appBaseUrl()}/t/`) ? ownJobIdFromUrl(check.url) : null
      if (ownJobId) return { ...check, ...(await ownJobExcerpt(pr, ownJobId)) }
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

/** #FEED-407: an own-CI job's excerpt, read only when the job is one of
 *  this PR's at its head commit (the caller already reads that PR). */
async function ownJobExcerpt(pr: PullRequest, jobId: string): Promise<{ excerpt: string | null; note?: string }> {
  try {
    const job = await ownCiJobOfPullRequest(pr, jobId)
    if (!job) return { excerpt: null, note: `This check's CI job is not one of this pull request's: open its url.` }
    const text = await readLogTail(job, PR_GET_OWN_LOG_TAIL_BYTES)
    if (!text.trim()) return { excerpt: null, note: `The job wrote no log (yet): open its url.` }
    return { excerpt: logExcerpt(text) }
  } catch {
    // A bucket error can name internal paths: never pass it on.
    return { excerpt: null, note: `The log could not be read: open its url.` }
  }
}
