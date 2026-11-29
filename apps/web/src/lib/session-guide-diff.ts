// EXP-1251: the diff a Guide write checks its listed files against, so the
// tool answer names the paths the branch never changed (a typo, a file not
// pushed yet, a section describing another PR). The run's OWN PR files when
// it has one (or the topic's PR, same repository only: an agent-supplied url
// must never read another repository), else its pushed branch compared with
// the board's default branch. Best effort: null whenever nothing can be read.
// GitHub helpers load lazily: they open the db connection at module scope.

export interface GuideDiffFile {
  path: string
  previousPath?: string | null
}

export interface GuideDiffRun {
  prUrl: string | null
  branch: string | null
  boardId: string | null
}

const PR_URL = /github\.com\/([^/]+\/[^/]+)\/pull\/(\d+)/
// #EXP-2192: a hosted PR's page, `/t/<team>/repos/<name>/pulls/<n>`.
const ECODE_PR_URL = /\/t\/([^/]+)\/repos\/([^/]+)\/pulls\/(\d+)$/

function parsePrUrl(url: string | null | undefined): { repo: string; number: number } | null {
  const match = url?.match(PR_URL)
  if (match) return { repo: match[1]!, number: Number(match[2]) }
  const hosted = url?.match(ECODE_PR_URL)
  return hosted ? { repo: `${hosted[1]}/${hosted[2]}`, number: Number(hosted[3]) } : null
}

/** The PR the check reads: the topic's when it sits in the run's PR
 *  repository, else the run's own; null without a run PR. */
export function guideDiffPrUrl(run: GuideDiffRun, topicPrUrl: string | null): string | null {
  const own = parsePrUrl(run.prUrl)
  if (!own) return null
  const topic = parsePrUrl(topicPrUrl)
  return topic && topic.repo === own.repo ? topicPrUrl : run.prUrl
}

export async function loadGuideDiff(
  run: GuideDiffRun,
  topicPrUrl: string | null
): Promise<GuideDiffFile[] | null> {
  try {
    const prUrl = guideDiffPrUrl(run, topicPrUrl)
    const pr = parsePrUrl(prUrl)
    if (pr) {
      // FRESH, never the 60s PR-files cache: an agent that fixed its paths
      // and pushed seconds ago must not be told they are still missing.
      // #EXP-1614: through the repo's forge.
      const { forgeFor } = await import(`@/lib/ecode/forge`)
      const { forgeRepoOf } = await import(`@/lib/ecode/provider-config`)
      const at = await forgeRepoOf({ fullName: pr.repo })
      const files = await (await forgeFor(at)).files(at, pr.number, { fresh: true })
      return files.map((file) => ({ path: file.path, previousPath: file.previousPath }))
    }
    if (!run.branch || !run.boardId) return null
    const { resolveBoardRepository } = await import(`@/lib/trpc/repositories`)
    const repo = await resolveBoardRepository(run.boardId)
    if (!repo) return null
    const { forgeFor } = await import(`@/lib/ecode/forge`)
    const { forgeRepoOf } = await import(`@/lib/ecode/provider-config`)
    const at = await forgeRepoOf({ id: repo.repositoryId, fullName: repo.fullName })
    const files = await (await forgeFor(at)).branchFiles(at, { base: repo.defaultBranch, branch: run.branch })
    if (!files) return null
    return files.map((file) => ({ path: file.path, previousPath: file.previousPath }))
  } catch (err) {
    console.warn(`[session-guide-diff] diff read failed`, err)
    return null
  }
}
