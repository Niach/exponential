import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import { eq, useLiveQuery } from "@tanstack/react-db"
import type { SurfaceActionEvent, SurfaceState } from "@exponential_app/eui-react"
import { REPO_CI_TEST_IDS, checkSuggestions, pipelineRows } from "@exp/domain-contract/repo-ci"
import { CI_RUNS_ALL, type CiPageInput, type CiRunsFilter } from "@exp/domain-contract/ci-page"
import { SkeletonRows, useIsMobile } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"
import { useCiPageRows, useCiRepos } from "@/hooks/use-ci-page"
import { CiPageView } from "@/components/ci/ci-page"
import { useNow } from "@/hooks/use-now"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { ciRunCollection } from "@/lib/collections"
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

/** The repository's synced runs (reference inputs). #EXP-2724: no jobs:
 *  the required-checks suggestions come from `ci.repoSettings` → `checks`. */
function useRepoRuns(repositoryId: string) {
  const { data: runs, isReady } = useLiveQuery(
    (q) => q.from({ r: ciRunCollection }).where(({ r }) => eq(r.repositoryId, repositoryId))
  )
  return useMemo(() => ({ ready: Boolean(isReady), runs: (runs ?? []).map(repoRunInput) }), [isReady, runs])
}

/** #EXP-2665: THE CI page's runs list over this one repository (its
 *  pickers without the repository one). */
export function RepoRunsTab({ repository, teamSlug }: { repository: { id: string; fullName: string }; teamSlug: string }) {
  const repositoryId = repository.id
  const navigate = useNavigate()
  const rows = useCiPageRows()
  const repos = useCiRepos()
  const [filter, setFilter] = useState<CiRunsFilter>(CI_RUNS_ALL)
  const running = rows.runs.some((run) => run.repositoryId === repositoryId && run.state === `pending`)
  const now = useNow(running ? 1_000 : 60_000)
  const input = useMemo<CiPageInput>(
    () => ({ ...rows, repos, now: now.toISOString() }),
    [rows, repos, now]
  )
  if (!rows.ready) return <SkeletonRows rowHeight={52} />
  return (
    <div data-testid={REPO_CI_TEST_IDS.runs} className="w-full min-w-0">
      <CiPageView
        input={input}
        filter={filter}
        repositoryId={repositoryId}
        onFilter={setFilter}
        onOpenRun={(runId) => void navigate({ to: `/t/$teamSlug/ci/$runId`, params: { teamSlug, runId } })}
      />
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
export function RepoCiSection({ repositoryId, provider, manager, owner }: { repositoryId: string; provider: string; manager: boolean; owner: boolean }) {
  const phone = useIsMobile()
  const { runs } = useRepoRuns(repositoryId)
  const [config, setConfig] = useState<CiConfig | null>(null)
  const [checks, setChecks] = useState<string[]>([])
  const [secrets, setSecrets] = useState<RepoCiSecret[] | null>(null)
  const [busy, setBusy] = useState(false)
  const surfaceRef = useRef<SurfaceState | null>(null)
  const deleting = useRef<string | null>(null)

  const load = useCallback(async () => {
    try {
      const next = await trpc.ci.repoSettings.query({ repositoryId }, SKIP_ERROR_TOAST)
      setConfig(configOf(next.config))
      setChecks(next.checks ?? [])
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
  const suggestions = useMemo(() => checkSuggestions(checks, current.requiredChecks), [checks, current.requiredChecks])
  const tree = useMemo(
    () => repoCiSectionTree({ phone, provider, manager, owner, pipelines, suggestions, secrets, config: current, busy }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [phone, provider, manager, owner, pipelines, suggestions, secrets, current.githubStatuses, current.actionsRunners, current.pullRequestSecrets, busy]
  )
  // #EXP-2861: the pull request secrets Switch is bound too: the stored value wins.
  useEffect(() => {
    surfaceRef.current?.setData(REPO_CI_PATHS.pullRequestSecrets, current.pullRequestSecrets)
  }, [current.pullRequestSecrets])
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
        // #EXP-2861: turning pull request secrets on asks first.
        if (patch.pullRequestSecrets === true) {
          // The Switch shows on while the warning asks; Cancel puts it back.
          if (owner) set(REPO_CI_PATHS.pullRequestSecretsOpen, true)
          else set(REPO_CI_PATHS.pullRequestSecrets, false)
          return
        }
        setConfig({ ...current, ...patch })
        void act(`save`, `the CI settings`, () => trpc.ci.setRepoConfig.mutate({ repositoryId, ...patch }, SKIP_ERROR_TOAST))
        return
      }
      case REPO_CI_EVENTS.confirmPullRequestSecrets:
        set(REPO_CI_PATHS.pullRequestSecretsOpen, false)
        if (!owner || !manager) return
        setConfig({ ...current, pullRequestSecrets: true })
        void act(`save`, `the CI settings`, () => trpc.ci.setRepoConfig.mutate({ repositoryId, pullRequestSecrets: true }, SKIP_ERROR_TOAST))
        return
      case REPO_CI_EVENTS.cancelPullRequestSecrets:
        set(REPO_CI_PATHS.pullRequestSecretsOpen, false)
        set(REPO_CI_PATHS.pullRequestSecrets, current.pullRequestSecrets)
        return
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
        data={{ required: [...current.requiredChecks], secretOpen: false, secret: { name: ``, value: `` }, deleteOpen: false, pullRequestSecretsOpen: false, pullRequestSecrets: current.pullRequestSecrets }}
        onAction={onAction}
        surfaceRef={surfaceRef}
      />
    </div>
  )
}
