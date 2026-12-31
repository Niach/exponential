import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { useLocation, useNavigate, useRouter } from "@tanstack/react-router"
import { eq, useLiveQuery } from "@tanstack/react-db"
import {
  REPO_PAGE_COPY as COPY,
  REPO_TABS,
  repoTab,
  repoBranches,
  repoLinkRepo,
  repoPrFocus,
  repoSyncModes,
  repoSyncNeedsToken,
  type RepoPr,
  type RepoSyncMode,
  type RepoTab,
} from "@exp/domain-contract/repo-page"
import {
  Alert,
  AlertDescription,
  AlertTitle,
  MobileDetailHeader,
  EmptyState,
  GlassSectionHeader,
  GlassInputRow,
  ListRow,
  Pill,
  PrList,
  Prompt,
  SETTINGS_LIST_CLASS,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  SkeletonRows,
  Switch,
  conceptIcon,
  useIsMobile,
} from "@exp/ui"
import { pullRequestCollection, repositoryCollection } from "@/lib/collections"
import { GenuiTabs } from "@/components/genui-tabs"
import { cachedQuery } from "@/lib/cached-query"
import type { SyncedRepository } from "@/db/schema"
import { trpc } from "@/lib/trpc-client"
import { renamedRepoSlug } from "@/lib/ecode/repo-names"
import { promptActions, removeRepositoryPrompt } from "@/lib/prompts"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { PullRequestReview } from "@/components/pull-request-review"
import { PullRequestStatusPill } from "@/components/session-merge-button"
import { checksDotColor, checksLabel } from "@/components/repo/checks-dot"
import { RepoCiSection, RepoRunsTab } from "@/components/repo/repo-ci"
import { RepoCodeTab, RepoCommitsTab, codeRouteOf, useCodeRefs, useCodeSplat } from "@/components/repo/repo-code"
import type { CodeRouteKind } from "@/lib/code-view"
import { useSession } from "@/hooks/use-session"
import { useTeamInvites } from "@/hooks/use-team-data"
import { compactRelativeTime } from "@/lib/relative-time"
import { PageHeading, pageFrameClass } from "@/components/page-frame"
import { PushedTitle } from "@/components/team/mobile-page-header"

const RepositoriesIcon = conceptIcon(`settings-repositories`)
/** The danger row's pill: the prompt's own destructive action label. */
const REMOVE_LABEL = removeRepositoryPrompt(``).actions.find((action) => action.role === `destructive`)?.label ?? `Remove`

/** #EXP-2860: the web-only row (no other platform draws it). */
const PROTECT_DEFAULT_BRANCH = `Default branch only changes through pull requests`

type RepoList = Awaited<ReturnType<typeof trpc.repositories.list.query>>
/** What the page reads of a repository: the synced row's fields, plus the
 *  list's `remoteUrl` (behind the shape's allowlist) once it answered. */
interface Repo {
  id: string
  teamId: string
  slug: string
  fullName: string
  provider: string | null
  defaultBranch: string
  sharedByUserId: string | null
  remoteUrl?: string | null
}
type Settings = Awaited<ReturnType<typeof trpc.repositories.settings.query>>

/** The repo a `$name` route param names: #EXP-2171 its `slug` (repo-page
 *  .json THE ROUTE KEY), else #EXP-2742 a hosted repo's full-name segment
 *  (`repoLinkRepo`; a list row without a provider is never one). */
export function repoByName<T extends { slug: string; fullName?: string; provider?: string | null }>(repos: readonly T[], teamSlug: string, name: string): T | null {
  return repoLinkRepo(repos.map((repo) => ({ ...repo, fullName: repo.fullName ?? ``, provider: repo.provider ?? `` })), teamSlug, name) as T | null
}

/** The teams' last `repositories.list` answers of this page life (asked
 *  again on every visit: 0 = never fresh). */
const listedRepos = cachedQuery<RepoList>(0)

/**
 * #EXP-2241: the page's repository. It used to wait for `repositories.list`
 * (which also checks GitHub for the default branch) behind a placeholder on
 * every visit; the synced `repositories` row names everything the page
 * reads, so it shows at once. The list still runs in the background (its
 * GitHub check writes through to the row; it carries `remoteUrl`) and
 * stands in while the row has not synced. `loading` = neither answered.
 */
export function useRepo(teamId: string, teamSlug: string, name: string): { repo: Repo | null; loading: boolean; renamedTo: string | null } {
  const { data: rows } = useLiveQuery(
    (q) => q.from({ r: repositoryCollection }).where(({ r }) => eq(r.teamId, teamId))
  )
  const [listed, setListed] = useState<{ teamId: string; repos: RepoList | null; failed: boolean }>(() => ({
    teamId,
    repos: listedRepos.peek(teamId) ?? null,
    failed: false,
  }))
  useEffect(() => {
    let live = true
    setListed({ teamId, repos: listedRepos.peek(teamId) ?? null, failed: false })
    listedRepos
      .load(teamId, () => trpc.repositories.list.query({ teamId }, SKIP_ERROR_TOAST))
      .then((repos) => {
        if (live) setListed({ teamId, repos, failed: false })
      })
      .catch((err: unknown) => {
        if (!live) return
        setListed((current) => ({ ...current, failed: true }))
        // Nothing to show instead: say so (the synced row covers the rest).
        const synced = [...repositoryCollection.values()].some((row) => row.teamId === teamId && row.slug === name)
        if (!synced && listedRepos.peek(teamId) === undefined) failedAction(`load`, `the repository`, err)
      })
    return () => {
      live = false
    }
    // `name` only picks the failure's toast.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [teamId])
  const answer = listed.teamId === teamId ? listed : { repos: listedRepos.peek(teamId) ?? null, failed: false }
  const synced = repoByName((rows ?? []) as unknown as SyncedRepository[], teamSlug, name)
  const fromList = answer.repos ? repoByName(answer.repos, teamSlug, name) : null
  const repo = useMemo<Repo | null>(
    () =>
      synced
        ? {
            id: synced.id,
            teamId: synced.teamId,
            slug: synced.slug,
            fullName: synced.fullName,
            provider: synced.provider,
            // `effectiveDefaultBranch` (lib/trpc/repositories.ts).
            defaultBranch: synced.defaultBranchOverride ?? synced.defaultBranch,
            sharedByUserId: synced.sharedByUserId,
            remoteUrl: fromList?.remoteUrl ?? null,
          }
        : fromList,
    [synced, fromList]
  )
  const renamedTo = !repo && answer.repos ? renamedRepoSlug(answer.repos, name) : null
  return { repo, loading: !repo && ((answer.repos === null && !answer.failed) || renamedTo !== null), renamedTo }
}

/** `Badge` naming the provider (repo-page.json `copy.provider`). */
export function ProviderBadge({ provider }: { provider: string | null | undefined }) {
  return (
    <Pill size="sm" className="shrink-0" data-testid="repo-provider">
      {provider === `ecode` ? COPY.provider.ecode : COPY.provider.github}
    </Pill>
  )
}

/** A code URL (#EXP-2227, code-view.json): `tree|blob|blame|find|commits/<splat>`. */
export interface RepoCodeUrl {
  kind: CodeRouteKind | `commits`
  splat: string
  plain: boolean
}

/** The repo page (#EXP-1616, repo-page.json): AppBar + pill Tabs over Code
 *  · Pull requests · Commits · Runs · Branches · Settings (#EXP-2227). */
export function RepoPage({
  teamId,
  teamSlug,
  name,
  tab,
  isOwner,
  isMember,
  code = null,
  focusPr = null,
}: {
  teamId: string
  teamSlug: string
  name: string
  /** The `?tab=` param (null = the default: repoTab). */
  tab: RepoTab | null
  isOwner: boolean
  isMember: boolean
  code?: RepoCodeUrl | null
  /** #EXP-2742: `?pr=<n>`, the PR a link focuses on Pull requests. */
  focusPr?: number | null
}) {
  const navigate = useNavigate()
  const { repo, loading, renamedTo } = useRepo(teamId, teamSlug, name)
  const location = useLocation()
  // #EXP-2745: a renamed repo's old link: the same place under its new slug.
  useEffect(() => {
    if (!renamedTo) return
    const prefix = `/t/${teamSlug}/repos/${encodeURIComponent(name)}`
    if (!location.pathname.startsWith(prefix)) return
    void navigate({ href: `/t/${teamSlug}/repos/${encodeURIComponent(renamedTo)}${location.pathname.slice(prefix.length)}${location.searchStr ?? ``}${location.hash ? `#${location.hash}` : ``}`, replace: true })
  }, [renamedTo, teamSlug, name, location.pathname, location.searchStr, location.hash, navigate])

  const { data: prRows = [] } = useLiveQuery(
    (q) => (repo ? q.from({ prs: pullRequestCollection }).where(({ prs }) => eq(prs.repositoryId, repo.id)) : undefined)
  )

  const phone = useIsMobile()
  const refs = useCodeRefs(repo?.id ?? null)
  const hasCommits = refs === null ? null : refs.refs.length > 0
  const shown: RepoTab = code ? (code.kind === `commits` ? `commits` : `code`) : repoTab(tab, hasCommits)
  const setTab = (next: RepoTab) =>
    void navigate({ to: `/t/$teamSlug/repos/$name`, params: { teamSlug, name }, search: { tab: next }, replace: !code })
  const hash = (location.hash ?? ``).replace(/^#/, ``)
  const [chrome, setChrome] = useState<{ title: string; tabs: boolean; back: (() => void) | null }>({ title: ``, tabs: true, back: null })
  const codeKind: CodeRouteKind = code && code.kind !== `commits` ? code.kind : `tree`
  // #EXP-2236: the server resolves the splat's ref (no full ref list).
  const splat = useCodeSplat(repo?.id ?? null, code?.splat ?? null)
  const codeRoute = repo ? codeRouteOf(codeKind, code && code.kind !== `commits` ? splat : { ref: ``, path: `` }, refs, repo.defaultBranch, hash, code?.plain ?? false) : null
  const commitsAt = repo ? codeRouteOf(`tree`, code?.kind === `commits` ? splat : { ref: ``, path: `` }, refs, repo.defaultBranch, ``, false) : null
  const pushed = phone && shown === `code` && !chrome.tabs

  const router = useRouter()
  const back = () =>
    router.history.canGoBack()
      ? router.history.back()
      : void navigate({ to: `/t/$teamSlug/settings/repositories`, params: { teamSlug } })

  // #EXP-2169 ("one look"): phones = the pushed page header (back + the
  // name), wide = the entity heading of the device and CI pages.
  return (
    <div className="h-full overflow-y-auto max-md:h-dvh" data-testid="repo-page">
      {phone && (
        <div className="sticky top-0 z-20 pt-[env(safe-area-inset-top)]">
          <MobileDetailHeader
            title={<PushedTitle>{pushed ? chrome.title : (repo?.fullName ?? name)}</PushedTitle>}
            onBack={pushed && chrome.back ? chrome.back : back}
          />
        </div>
      )}
      <div className={pageFrameClass()}>
        {!phone && <PageHeading icon={RepositoriesIcon} title={repo?.fullName ?? name} />}
        {!pushed && (
          // #EXP-2227: six tabs; on phones the switcher scrolls sideways.
          <div className="max-md:-mx-4 max-md:overflow-x-auto max-md:px-4 max-md:[scrollbar-width:none]" data-testid="repo-tabs">
            <GenuiTabs
              surfaceId="repo-tabs"
              value={shown}
              onChange={(value) => setTab(value as RepoTab)}
              tabs={REPO_TABS.map((t) => ({ value: t.id, label: t.label }))}
            />
          </div>
        )}
        {loading ? (
          <div className={SETTINGS_LIST_CLASS}>
            <SkeletonRows rowHeight={52} />
          </div>
        ) : !repo ? (
          <EmptyState size="list" icon={RepositoriesIcon} title={`Repository not found`} />
        ) : shown === `code` && codeRoute ? (
          <RepoCodeTab repo={repo} teamSlug={teamSlug} name={name} refs={refs} route={codeRoute} phone={phone} onChrome={setChrome} />
        ) : shown === `commits` && commitsAt ? (
          <RepoCommitsTab repo={repo} teamSlug={teamSlug} name={name} refs={refs} ref={commitsAt.ref} path={commitsAt.path} phone={phone} />
        ) : shown === `pulls` ? (
          <PullsTab prs={prRows} member={isMember} focus={focusPr} />
        ) : shown === `runs` ? (
          <RepoRunsTab repository={repo} teamSlug={teamSlug} />
        ) : shown === `branches` ? (
          <BranchesTab repo={repo} prs={prRows} />
        ) : (
          <SettingsTab
            repo={repo}
            isOwner={isOwner}
            onRemoved={() => void navigate({ to: `/t/$teamSlug/settings/repositories`, params: { teamSlug }, replace: true })}
          />
        )}
      </div>
    </div>
  )
}

type PrRow = (typeof pullRequestCollection)[`toArray`][number]

function PullsTab({ prs, member, focus }: { prs: PrRow[]; member: boolean; focus: number | null }) {
  // The PR whose changes are looked at before it can be approved.
  const [review, setReview] = useState<{ id: string; file: string | null } | null>(null)
  const byId = useMemo(() => new Map(prs.map((pr) => [pr.id, pr])), [prs])
  // #EXP-2742 (repo-page.json `repoPrFocus`): a PR link's row, merged or
  // closed ones included, wears the active wash and scrolls into view once.
  const { rows, focus: focused } = repoPrFocus(prs as unknown as RepoPr[], focus)
  const listRef = useRef<HTMLDivElement>(null)
  const scrolledTo = useRef<number | null>(null)
  useEffect(() => {
    if (focused === null || scrolledTo.current === focus) return
    const row = listRef.current?.querySelector(`[data-slot="pr-list"]`)?.children[focused]
    if (!row) return
    scrolledTo.current = focus
    row.scrollIntoView({ block: `center` })
  }, [focus, focused])
  if (review) {
    return (
      <PullRequestReview
        key={review.id}
        pullRequestId={review.id}
        backLabel={REPO_TABS.find((t) => t.id === `pulls`)!.label}
        selected={review.file}
        onSelect={(file) => setReview({ id: review.id, file })}
        onBack={() => setReview(null)}
      />
    )
  }
  if (rows.length === 0) return <EmptyState size="list" title={COPY.pulls.empty} />
  return (
    // Section{tree}: the rows nest with tree guides by depth, on the
    // grouped surface ×4.
    <div ref={listRef} data-testid="repo-pulls">
    <PrList
      rows={rows.map((row, index) => {
        const pr = byId.get(row.id)!
        return {
          key: row.id,
          identifier: row.identifier,
          title: row.title,
          depth: row.depth,
          subtitle: row.subtitle,
          active: index === focused,
          trailing: (
            <span className="flex shrink-0 items-center gap-1.5">
              {row.checks && (
                <Pill size="sm" dot={checksDotColor(row.checks)}>
                  {/* Phones: the dot alone (the label stays for screen readers). */}
                  <span className="max-md:sr-only">{checksLabel(row.checks)}</span>
                </Pill>
              )}
              <PullRequestStatusPill pr={pr} member={member} onLook={(id) => setReview({ id, file: null })} />
            </span>
          ),
        }
      })}
    />
    </div>
  )
}

function BranchesTab({ repo, prs }: { repo: Repo; prs: PrRow[] }) {
  const [branches, setBranches] = useState<Array<{ name: string; sha: string }> | null>(null)
  useEffect(() => {
    let live = true
    const load =
      repo.provider === `ecode`
        ? trpc.repositories.branches.query({ repositoryId: repo.id }, SKIP_ERROR_TOAST).then((r) => r.branches)
        : trpc.repositories.listBranches
            .query({ repositoryId: repo.id }, SKIP_ERROR_TOAST)
            .then((r) => r.branches.map((name) => ({ name, sha: `` })))
    load
      .then((rows) => live && setBranches(rows))
      .catch((err: unknown) => {
        if (!live) return
        setBranches([])
        failedAction(`load`, `the branches`, err)
      })
    return () => {
      live = false
    }
  }, [repo.id, repo.provider])
  if (branches === null) return <SkeletonRows rowHeight={52} />
  const rows = repoBranches(branches, repo.defaultBranch, prs as unknown as RepoPr[])
  if (rows.length === 0) return <EmptyState size="list" title={COPY.branches.empty} />
  return (
    <div className={SETTINGS_LIST_CLASS} data-testid="repo-branches">
      {rows.map((row) => (
        <ListRow key={row.name} className="gap-2 px-3 py-2">
          <div className="min-w-0 flex-1">
            <div className="truncate font-mono text-sm">{row.name}</div>
            {row.sha && <div className="truncate font-mono text-xs text-muted-foreground">{row.sha}</div>}
          </div>
          {row.prNumber !== null && <span className="shrink-0 text-xs text-muted-foreground">#{row.prNumber}</span>}
          {row.isDefault && <Pill size="sm">{COPY.branches.default}</Pill>}
        </ListRow>
      ))}
    </div>
  )
}

/** repo-ci.json: the repo's managers = the member who shared it or a team
 *  owner (the server's `assertRepoManager`). */
export function isRepoManager(repo: { sharedByUserId?: string | null }, userId: string | null | undefined, isOwner: boolean): boolean {
  return isOwner || (Boolean(userId) && repo.sharedByUserId === userId)
}

/** #EXP-2176 (repo-page.json SYNC): Mirror to GitHub or Import once, its
 *  URL, the deploy token a non-GitHub remote needs, and the last outcome. */
function RepoSyncSection({
  settings,
  isOwner,
  busy,
  empty,
  act,
  repositoryId,
}: {
  settings: Settings
  isOwner: boolean
  busy: boolean
  empty: boolean
  act: (verb: string, thing: string, fn: () => Promise<unknown>) => Promise<void>
  repositoryId: string
}) {
  const sync = settings.sync
  const [url, setUrl] = useState(sync.url ?? ``)
  const [token, setToken] = useState(``)
  useEffect(() => setUrl(sync.url ?? ``), [sync.url])
  const save = (patch: { mode?: RepoSyncMode; url?: string | null; token?: string }) =>
    act(`save`, `the sync`, () =>
      trpc.repositories.setSync.mutate(
        { repositoryId, mode: patch.mode ?? sync.mode, url: patch.url === undefined ? url.trim() || null : patch.url, ...(patch.token ? { token: patch.token } : {}) },
        SKIP_ERROR_TOAST
      )
    )
  const modes = repoSyncModes({ mode: sync.mode, empty })
  return (
    <div data-testid="repo-sync">
      <GlassSectionHeader label={COPY.settings.sync} />
      <div className={SETTINGS_LIST_CLASS}>
        <ListRow className="gap-3 px-4 py-3">
          <span className="flex-1 text-sm">{COPY.settings.syncMode}</span>
          <Select
            value={sync.mode}
            disabled={!isOwner || busy}
            onValueChange={(mode) => void save({ mode: mode as RepoSyncMode })}
          >
            <SelectTrigger size="sm" className="w-auto">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {modes.map((mode) => (
                <SelectItem key={mode} value={mode} disabled={mode !== `none` && !url.trim()}>
                  {COPY.sync[mode]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </ListRow>
        <GlassInputRow
          id="repo-sync-url"
          label={COPY.settings.syncUrl}
          value={url}
          disabled={!isOwner || busy}
          placeholder="https://github.com/owner/name"
          onChange={(e) => setUrl(e.target.value)}
          onKeyDown={(e) => e.key === `Enter` && e.currentTarget.blur()}
          onBlur={() => url.trim() !== (sync.url ?? ``) && void save({ url: url.trim() || null, ...(url.trim() ? {} : { mode: `none` }) })}
        />
        {repoSyncNeedsToken(url) && (
          <GlassInputRow
            id="repo-sync-token"
            type="password"
            autoComplete="off"
            label={COPY.settings.syncToken}
            value={token}
            disabled={!isOwner || busy}
            placeholder={settings.sync.hasToken ? COPY.sync.tokenSaved : ``}
            onChange={(e) => setToken(e.target.value)}
            onKeyDown={(e) => e.key === `Enter` && e.currentTarget.blur()}
            onBlur={() => {
              if (!token.trim()) return
              const value = token.trim()
              setToken(``)
              void save({ token: value })
            }}
          />
        )}
        {sync.mode !== `none` && (
          <ListRow className="gap-3 px-4 py-3">
            <span className="flex-1 text-sm">{COPY.settings.lastSynced}</span>
            <span className="text-xs text-muted-foreground">{sync.lastSyncedAt ? compactRelativeTime(sync.lastSyncedAt) : COPY.sync.never}</span>
          </ListRow>
        )}
      </div>
      {sync.lastError && (
        <Alert variant="destructive" className="mt-2">
          <AlertTitle>{COPY.sync.failed}</AlertTitle>
          <AlertDescription className="break-words">{sync.lastError}</AlertDescription>
        </Alert>
      )}
    </div>
  )
}

function SettingsTab({ repo, isOwner, onRemoved }: { repo: Repo; isOwner: boolean; onRemoved?: () => void }) {
  const [removeOpen, setRemoveOpen] = useState(false)
  const removeCopy = removeRepositoryPrompt(repo.fullName)
  const { data: session } = useSession()
  const manager = isRepoManager(repo, session?.user?.id, isOwner)
  const [settings, setSettings] = useState<Settings | null>(null)
  const [branches, setBranches] = useState<string[]>([])
  const [restoreId, setRestoreId] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const ecode = repo.provider === `ecode`
  // #EXP-2860: owner invites still open, shown when the protection goes on.
  const [protectOpen, setProtectOpen] = useState(false)
  const ownerInvites = useTeamInvites(isOwner && ecode ? repo.teamId : undefined).filter(
    (invite) => invite.role === `owner` && !invite.acceptedAt && new Date(invite.expiresAt).getTime() > Date.now()
  )

  const load = useCallback(async () => {
    if (!ecode) return
    try {
      const [next, list] = await Promise.all([
        trpc.repositories.settings.query({ repositoryId: repo.id }, SKIP_ERROR_TOAST),
        trpc.repositories.branches.query({ repositoryId: repo.id }, SKIP_ERROR_TOAST),
      ])
      setSettings(next)
      setBranches(list.branches.map((b) => b.name))
    } catch (err) {
      failedAction(`load`, `the repository settings`, err)
    }
  }, [ecode, repo.id])
  useEffect(() => {
    void load()
  }, [load])

  const act = async (verb: string, thing: string, fn: () => Promise<unknown>) => {
    setBusy(true)
    try {
      await fn()
      await load()
    } catch (err) {
      failedAction(verb, thing, err, { retry: () => void act(verb, thing, fn) })
    } finally {
      setBusy(false)
    }
  }

  const protect = (on: boolean, withdraw: readonly string[] = []) =>
    act(`save`, `the repository settings`, async () => {
      for (const id of withdraw) await trpc.teamInvites.revoke.mutate({ id }, SKIP_ERROR_TOAST)
      await trpc.repositories.setDefaultBranchProtection.mutate({ repositoryId: repo.id, protected: on }, SKIP_ERROR_TOAST)
    })

  if (ecode && !settings) return <SkeletonRows rowHeight={52} />
  const options = branches.length > 0 ? branches : [repo.defaultBranch]

  return (
    <div className="space-y-4" data-testid="repo-settings">
      <div className={SETTINGS_LIST_CLASS}>
        <ListRow className="gap-3 px-4 py-3">
          <span className="flex-1 text-sm">{COPY.settings.provider}</span>
          <ProviderBadge provider={repo.provider} />
        </ListRow>
        <ListRow className="gap-3 px-4 py-3">
          <span className="flex-1 text-sm">{COPY.settings.defaultBranch}</span>
          <Select
            value={settings?.defaultBranch ?? repo.defaultBranch}
            disabled={!isOwner || !ecode || busy}
            onValueChange={(branch) =>
              void act(`set`, `the default branch`, () =>
                trpc.repositories.setDefaultBranch.mutate({ repositoryId: repo.id, branch }, SKIP_ERROR_TOAST)
              )
            }
          >
            <SelectTrigger size="sm" className="w-auto font-mono">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {options.map((name) => (
                <SelectItem key={name} value={name} className="font-mono">
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </ListRow>
        {/* #EXP-2860: web only, and an owner's. */}
        {settings && (
          <ListRow className="gap-3 px-4 py-3">
            <label htmlFor="repo-protect-default-branch" className="flex-1 text-sm">
              {PROTECT_DEFAULT_BRANCH}
            </label>
            <Switch
              id="repo-protect-default-branch"
              data-testid="repo-protect-default-branch"
              checked={settings.defaultBranchProtected}
              disabled={!isOwner || busy}
              onCheckedChange={(on) =>
                on && ownerInvites.length > 0 ? setProtectOpen(true) : void protect(on)
              }
            />
          </ListRow>
        )}
        {settings?.remoteUrl && (
          <ListRow className="gap-3 px-4 py-3">
            <span className="flex-1 text-sm">{COPY.settings.cloneUrl}</span>
            <code className="truncate text-xs text-muted-foreground">{settings.remoteUrl}</code>
          </ListRow>
        )}
      </div>

      {ecode && settings && (
        <>
          <div>
            <GlassSectionHeader label={COPY.settings.backups} count={settings.backups.length} />
            <div className={SETTINGS_LIST_CLASS} data-testid="repo-backups">
              {settings.backups.length === 0 ? (
                <EmptyState size="list" title={COPY.settings.noBackups} />
              ) : (
                settings.backups.map((backup) => (
                  <ListRow key={backup.id} className="gap-3 px-4 py-2.5">
                    <span className="flex-1 text-sm">{new Date(backup.createdAt).toLocaleString()}</span>
                    <span className="text-xs text-muted-foreground">{formatBytes(backup.bytes)}</span>
                    {isOwner && (
                      <Pill mode="action" size="sm" disabled={busy} onClick={() => setRestoreId(backup.id)}>
                        {COPY.settings.restore}
                      </Pill>
                    )}
                  </ListRow>
                ))
              )}
            </div>
          </div>
          <RepoSyncSection settings={settings} isOwner={isOwner} busy={busy} empty={branches.length === 0} act={act} repositoryId={repo.id} />
        </>
      )}

      <RepoCiSection repositoryId={repo.id} provider={repo.provider ?? `github`} manager={manager} owner={isOwner} />

      {/* #EXP-2171 (sidebar-tree.json REMOVING): the repository's own
          Settings tab removes it, behind prompts.json `remove-repository`;
          boards naming it as their default keep none. */}
      {manager && (
        <div className={SETTINGS_LIST_CLASS}>
          <ListRow className="gap-3 px-4 py-3">
            <span className="flex-1 text-sm">{COPY.settings.remove}</span>
            <Pill mode="action" size="sm" disabled={busy} onClick={() => setRemoveOpen(true)} data-testid="repo-remove">
              {REMOVE_LABEL}
            </Pill>
          </ListRow>
        </div>
      )}
      <Prompt
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title={removeCopy.title}
        body={removeCopy.body}
        busy={busy}
        actions={promptActions(removeCopy, {
          remove: {
            onSelect: () => {
              setRemoveOpen(false)
              setBusy(true)
              trpc.repositories.remove
                .mutate({ repositoryId: repo.id }, SKIP_ERROR_TOAST)
                .then(() => onRemoved?.())
                .catch((err: unknown) => failedAction(`remove`, `the repository`, err))
                .finally(() => setBusy(false))
            },
          },
        })}
      />

      <Prompt
        open={protectOpen}
        onOpenChange={setProtectOpen}
        title="Withdraw open owner invites?"
        body={`Whoever accepts an owner invite can switch this setting off. Still open: ${ownerInvites.map((invite) => invite.email ?? `an invite link`).join(`, `)}.`}
        busy={busy}
        actions={[
          { label: `Cancel`, role: `cancel` },
          {
            label: `Keep`,
            onSelect: () => {
              setProtectOpen(false)
              void protect(true)
            },
          },
          {
            label: `Withdraw`,
            role: `destructive`,
            onSelect: () => {
              setProtectOpen(false)
              void protect(true, ownerInvites.map((invite) => invite.id))
            },
          },
        ]}
      />

      <Prompt
        open={restoreId !== null}
        onOpenChange={(open) => !open && setRestoreId(null)}
        title={COPY.settings.restoreTitle}
        busy={busy}
        actions={[
          { label: `Cancel`, role: `cancel` },
          {
            label: COPY.settings.restoreConfirm,
            role: `destructive`,
            onSelect: () => {
              const backupId = restoreId!
              setRestoreId(null)
              void act(`restore`, `the backup`, () =>
                trpc.repositories.restore.mutate({ repositoryId: repo.id, backupId }, SKIP_ERROR_TOAST)
              )
            },
          },
        ]}
      />
    </div>
  )
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}
