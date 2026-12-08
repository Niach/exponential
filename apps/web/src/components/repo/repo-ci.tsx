import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import { eq, inArray, useLiveQuery } from "@tanstack/react-db"
import type { SurfaceActionEvent, SurfaceState } from "@exponential_app/eui-react"
import { REPO_CI_TEST_IDS, pipelineRows, requiredSuggestions } from "@exp/domain-contract/repo-ci"
import type { CiPageInput } from "@exp/domain-contract/ci-page"
import { SkeletonRows, useIsMobile } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { useCiPageRows, useCiFlakes, useCiRepos } from "@/hooks/use-ci-page"
import { useSession } from "@/hooks/use-session"
import { CI_PAGE_EVENTS, ciRepoRunsTree, type CiRepoTab } from "@/lib/ci-page-view"
import { useNow } from "@/hooks/use-now"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { ciJobCollection, ciRunCollection, pullRequestCollection } from "@/lib/collections"
import {
  REPO_CI_EVENTS,
  REPO_CI_PATHS,
  repoCiConfigAfter,
  repoCiSectionTree,
  repoRunInput,
  secretFromSubmit,
  type RepoCiSecret,
} from "@/lib/repo-ci-view"
import { trpc } from "@/lib/trpc-client"

// #EXP-1617 E4 part 4 (fixtures/repo-ci.json): the repo page's Runs tab and
// the CI section of its Settings tab, over the synced `ci_runs` / `ci_jobs`
// of the repository and `ci.repoSettings`.

/** The repository's synced runs (reference inputs) and their jobs. */
function useRepoRuns(repositoryId: string) {
  const { data: runs, isReady } = useLiveQuery(
    (q) => q.from({ r: ciRunCollection }).where(({ r }) => eq(r.repositoryId, repositoryId))
  )
  const runIds = useMemo(() => (runs ?? []).map((run) => run.id).sort(), [runs])
  const { data: jobs } = useLiveQuery(
    (q) => (runIds.length > 0 ? q.from({ j: ciJobCollection }).where(({ j }) => inArray(j.runId, runIds)) : undefined)
  )
  return useMemo(
    () => ({
      ready: Boolean(isReady),
      runs: (runs ?? []).map(repoRunInput),
      jobs: (jobs ?? []).map((job) => ({
        runId: job.runId,
        check: job.check,
        status: String(job.status),
        conclusion: job.conclusion == null ? null : String(job.conclusion),
      })),
    }),
    [isReady, runs, jobs]
  )
}

/** #EXP-2169 ("one look", ci-page-view.json `repositoryId` cases): THE CI
 *  page's runs of this repository, its day Sections and rows. */
export function RepoRunsTab({ repository, teamSlug }: { repository: { id: string; fullName: string }; teamSlug: string }) {
  const repositoryId = repository.id
  const navigate = useNavigate()
  const phone = useIsMobile()
  const { data: session } = useSession()
  const rows = useCiPageRows(session?.user?.id ?? ``)
  const flakes = useCiFlakes(repositoryId)
  const repos = useCiRepos()
  const [tab, setTab] = useState<CiRepoTab>(`overview`)
  const running = rows.runs.some((run) => run.repositoryId === repositoryId && run.state === `pending`)
  const now = useNow(running ? 1_000 : 60_000)
  const input = useMemo<CiPageInput>(
    () => ({ ...rows, repos, flakes, now: now.toISOString(), utcOffsetMinutes: -now.getTimezoneOffset() }),
    [rows, repos, flakes, now]
  )
  const tree = useMemo(() => ciRepoRunsTree(input, repositoryId, tab, phone), [input, repositoryId, tab, phone])
  if (!rows.ready) return <SkeletonRows rowHeight={52} />
  const onAction = (event: SurfaceActionEvent) => {
    const context = (key: string) => (typeof event.context[key] === `string` ? (event.context[key] as string) : null)
    const value = typeof event.payload?.value === `string` ? event.payload.value : null
    const runId = context(`run`)
    switch (event.name) {
      case CI_PAGE_EVENTS.tab:
        if (value === `overview` || value === `train`) setTab(value)
        return
      case CI_PAGE_EVENTS.openRun:
        if (runId) void navigate({ to: `/t/$teamSlug/ci/$runId`, params: { teamSlug, runId } })
        return
      case CI_PAGE_EVENTS.openJob: {
        const job = context(`job`)
        if (runId && job) void navigate({ to: `/t/$teamSlug/ci/$runId`, params: { teamSlug, runId }, search: { job } })
        return
      }
      case CI_PAGE_EVENTS.openUrl: {
        const url = context(`url`)
        if (url) window.open(url, `_blank`, `noopener`)
        return
      }
      case CI_PAGE_EVENTS.openPr: {
        const pr = context(`pr`)
        const row = pr ? pullRequestCollection.get(pr) : undefined
        if (row) window.open(row.url, `_blank`, `noopener`)
        return
      }
      case CI_PAGE_EVENTS.queueMenu: {
        const pr = context(`pr`)
        if (!pr) return
        if (value === `merge-now`) void trpc.pullRequests.mergeNow.mutate({ pullRequestId: pr }).catch((error) => failedAction(`merge`, `the pull request now`, error))
        if (value === `hold`) void trpc.pullRequests.hold.mutate({ pullRequestId: pr, hold: true }).catch((error) => failedAction(`hold`, `the pull request`, error))
        return
      }
      case CI_PAGE_EVENTS.resume: {
        const pr = context(`pr`)
        if (pr) void trpc.pullRequests.hold.mutate({ pullRequestId: pr, hold: false }).catch((error) => failedAction(`resume`, `the pull request`, error))
      }
    }
  }
  return (
    <div data-testid={REPO_CI_TEST_IDS.runs} className="w-full min-w-0">
      <CiSurface key={tab} surfaceId={`repo-runs-${repositoryId}-${tab}`} tree={tree} onAction={onAction} />
    </div>
  )
}

type CiConfig = { requiredChecks: string[]; githubStatuses: boolean; actionsRunners: boolean; pullRequestSecrets: boolean }

const configOf = (
  raw: { requiredChecks?: string[]; githubStatuses?: boolean; actionsRunners?: boolean; pullRequestSecrets?: boolean } | null | undefined
): CiConfig => ({
  requiredChecks: raw?.requiredChecks ?? [],
  githubStatuses: raw?.githubStatuses ?? false,
  actionsRunners: raw?.actionsRunners ?? false,
  pullRequestSecrets: raw?.pullRequestSecrets ?? false,
})

const iso = (value: Date | string): string => (typeof value === `string` ? value : value.toISOString())

/** The CI section of the Settings tab. `manager` = the member who shared
 *  the repo or a team owner (everyone else: disabled, no secret actions). */
export function RepoCiSection({ repositoryId, provider, manager }: { repositoryId: string; provider: string; manager: boolean }) {
  const phone = useIsMobile()
  const { runs, jobs } = useRepoRuns(repositoryId)
  const [config, setConfig] = useState<CiConfig | null>(null)
  const [secrets, setSecrets] = useState<RepoCiSecret[] | null>(null)
  const [busy, setBusy] = useState(false)
  const surfaceRef = useRef<SurfaceState | null>(null)
  const deleting = useRef<string | null>(null)

  const load = useCallback(async () => {
    try {
      const next = await trpc.ci.repoSettings.query({ repositoryId }, SKIP_ERROR_TOAST)
      setConfig(configOf(next.config))
      setSecrets(next.secrets.map((s) => ({ name: s.name, updatedAt: iso(s.updatedAt) })))
    } catch (err) {
      setConfig((c) => c ?? configOf(null))
      setSecrets((s) => s ?? [])
      failedAction(`load`, `the CI settings`, err)
    }
  }, [repositoryId])
  useEffect(() => {
    void load()
  }, [load])

  const current = config ?? configOf(null)
  const pipelines = useMemo(() => pipelineRows(runs), [runs])
  const suggestions = useMemo(() => requiredSuggestions(runs, jobs, current.requiredChecks), [runs, jobs, current.requiredChecks])
  const tree = useMemo(
    () => repoCiSectionTree({ phone, provider, manager, pipelines, suggestions, secrets, config: current, busy }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [phone, provider, manager, pipelines, suggestions, secrets, current.githubStatuses, current.actionsRunners, current.pullRequestSecrets, busy]
  )
  // The ChipInput's `values` is bound: the stored list wins.
  const requiredKey = current.requiredChecks.join(`\n`)
  useEffect(() => {
    surfaceRef.current?.setData(REPO_CI_PATHS.required, [...current.requiredChecks])
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requiredKey])

  const act = async (verb: string, thing: string, fn: () => Promise<unknown>) => {
    setBusy(true)
    try {
      await fn()
      await load()
    } catch (err) {
      failedAction(verb, thing, err, { retry: () => void act(verb, thing, fn) })
      await load()
    } finally {
      setBusy(false)
    }
  }

  const onAction = (event: SurfaceActionEvent) => {
    const set = (path: string, value: unknown) => surfaceRef.current?.setData(path, value)
    switch (event.name) {
      case REPO_CI_EVENTS.required:
      case REPO_CI_EVENTS.githubStatuses:
      case REPO_CI_EVENTS.actionsRunners:
      case REPO_CI_EVENTS.pullRequestSecrets: {
        const patch = repoCiConfigAfter(current, event.name, event.payload)
        if (!patch || !manager) return
        setConfig({ ...current, ...patch })
        void act(`save`, `the CI settings`, () => trpc.ci.setRepoConfig.mutate({ repositoryId, ...patch }, SKIP_ERROR_TOAST))
        return
      }
      case REPO_CI_EVENTS.addSecret:
        if (!manager || busy) return
        set(REPO_CI_PATHS.secretName, ``)
        set(REPO_CI_PATHS.secretValue, ``)
        set(REPO_CI_PATHS.secretOpen, true)
        return
      case REPO_CI_EVENTS.saveSecret: {
        const secret = secretFromSubmit(event.payload)
        if (!secret) return
        set(REPO_CI_PATHS.secretOpen, false)
        set(REPO_CI_PATHS.secretName, ``)
        set(REPO_CI_PATHS.secretValue, ``)
        void act(`save`, `the secret`, () => trpc.ci.setSecret.mutate({ repositoryId, ...secret }, SKIP_ERROR_TOAST))
        return
      }
      case REPO_CI_EVENTS.cancelSecret:
        set(REPO_CI_PATHS.secretOpen, false)
        set(REPO_CI_PATHS.secretName, ``)
        set(REPO_CI_PATHS.secretValue, ``)
        return
      case REPO_CI_EVENTS.deleteSecret: {
        const name = event.context.name
        if (typeof name !== `string`) return
        deleting.current = name
        set(REPO_CI_PATHS.deleteOpen, true)
        return
      }
      case REPO_CI_EVENTS.confirmDelete: {
        const name = deleting.current
        deleting.current = null
        set(REPO_CI_PATHS.deleteOpen, false)
        if (name) void act(`delete`, `the secret`, () => trpc.ci.deleteSecret.mutate({ repositoryId, name }, SKIP_ERROR_TOAST))
        return
      }
      case REPO_CI_EVENTS.cancelDelete:
        deleting.current = null
        set(REPO_CI_PATHS.deleteOpen, false)
        return
    }
  }

  return (
    <div data-testid={REPO_CI_TEST_IDS.ci} className="w-full min-w-0">
      <CiSurface
        surfaceId={`repo-ci-${repositoryId}`}
        tree={tree}
        data={{ required: [...current.requiredChecks], secretOpen: false, secret: { name: ``, value: `` }, deleteOpen: false }}
        onAction={onAction}
        surfaceRef={surfaceRef}
      />
    </div>
  )
}
