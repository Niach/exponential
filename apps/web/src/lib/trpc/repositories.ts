import { z } from "zod"
import { REPO_FULL_NAME_RE } from "@/lib/repo-full-name"
import { TRPCError } from "@trpc/server"
import { and, asc, eq, inArray, isNull, sql } from "drizzle-orm"
import {
  githubProviderConfig,
  installationIdOf,
  providerConfigWithGithubId,
  providerConfigWithInstallation,
  repoGithubId,
  repoInstallationId,
} from "@/lib/ecode/provider-config"
import { githubRemote } from "@/lib/ecode/forge-github"
import type { db } from "@/db/connection"
import { router, authedProcedure, standingProcedure } from "@/lib/trpc"
import { boardVisible } from "@/lib/board-visibility"
import {
  issues,
  boards,
  pullRequests,
  repoRefs,
  repositories,
  users,
} from "@/db/schema"
import { assertTeamMember, getIssueTeamContext } from "@/lib/team-membership"
import {
  fetchBranchDiff,
  githubAppConfigured,
  listRepoBranches,
  peekBranchDiff,
  resolveRepoDefaultBranch,
  resolveRepoDefaultBranchCached,
  resolveRenamedRepo,
  type LiveRepoMeta,
  installationPermissions,
  resolveRepoInstallationTokenInfo,
  memberPermissions,
} from "@/lib/integrations/github-app"
import { forgeFor, type ForgeRepo } from "@/lib/ecode/forge"
import { assertWebForProtected, setDefaultBranchProtection } from "@/lib/ecode/protected-branch"
import { branchName, ecodeRepoName, formerNamesOf } from "@/lib/ecode/repo-names"

/** The open-PR list's row (desktop 0.14.65 reads exactly this shape). */
export interface OpenPull {
  number: number
  url: string
  title: string
  branch: string
  baseBranch: string
  draft: boolean
  authorLogin: string | null
  authorAvatarUrl: string | null
  createdAt: string
}

/** #EXP-1614: a row on its forge, acting with `token`. */
async function forgeAt(repo: { id: string; fullName: string; installationId?: number | null; githubId?: number | null }, token: string | null) {
  const at: ForgeRepo = { id: repo.id, fullName: repo.fullName, installationId: repo.installationId ?? null, githubId: repo.githubId ?? null, token }
  return { forge: await forgeFor(at), at }
}
import { resolveRepoForConnect } from "@/lib/trpc/integrations"

// The default branch-name prefix for issue worktrees: `exp/<IDENTIFIER>`.
export const BRANCH_PREFIX_DEFAULT = `exp/`

// The worktree branch a coding session pushes for an issue identifier.
export function issueBranchName(identifier: string): string {
  return `${BRANCH_PREFIX_DEFAULT}${identifier}`
}

// Postgres FK `restrict` violation (SQLSTATE 23503). node-postgres surfaces the
// code on the thrown error; drizzle rethrows it unwrapped.
export function isForeignKeyViolation(err: unknown): boolean {
  const code = (err as { code?: string; cause?: { code?: string } })?.code
  const causeCode = (err as { cause?: { code?: string } })?.cause?.code
  return code === `23503` || causeCode === `23503`
}

const fullNameSchema = z
  .string()
  .min(1)
  .max(255)
  .regex(REPO_FULL_NAME_RE, `Expected "owner/name"`)

// Repo-backed capabilities (list/forIssue/branchDiff reads, JIT token minting)
// reach into the backing GitHub repo. Member-gated: since v7 every membership
// is an explicit invite (the self-service public join is gone), so the old
// moderator-only clamp for self-joined public-team members is obsolete —
// anonymous callers never reach these procedures at all.
async function assertRepoCapability(userId: string, teamId: string) {
  await assertTeamMember(userId, teamId)
}

// EXP-557 per-user sharing: a connected repo is MANAGED (remove, branch pin)
// by the member who shared it or a team owner. Pre-EXP-557 rows carry a NULL
// sharer and fall back to owners only. Exported for tests.
export async function assertRepoManager(
  userId: string,
  repo: { teamId: string; sharedByUserId: string | null }
) {
  const member = await assertTeamMember(userId, repo.teamId)
  if (repo.sharedByUserId === userId || member?.role === `owner`) return
  throw new TRPCError({
    code: `FORBIDDEN`,
    message: `Only the member who shared this repository or a team owner can manage it.`,
  })
}

type Db = typeof db
type Tx = Parameters<Parameters<Db[`transaction`]>[0]>[0]

// The exact `repositories.add` validation + upsert, reusable inside another
// transaction (boards.create's inline connect path). SLOP-7: the gate is
// `resolveRepoForConnect` — the CALLER's own GitHub token must see the repo
// with push access and the App must be installed on it; the installation it
// resolves is what the row persists (never a client-supplied id), and its
// default branch wins over a client-supplied one (GitHub is authoritative,
// L30). Upserts + un-archives, returns the repository id. Plan-cap checks are
// the caller's responsibility (done before opening the tx). The gate talks to
// GitHub BEFORE any row is written, so a GitHub hang never sits on a lock.
export async function connectRepositoryInTx(
  tx: Tx,
  input: {
    userId: string
    teamId: string
    fullName: string
    defaultBranch?: string
    private?: boolean
  }
): Promise<string> {
  const resolved = await resolveRepoForConnect(input.userId, input.fullName)
  const installationId = resolved.installationId
  const defaultBranch = resolved.defaultBranch || input.defaultBranch || `main`

  const [inserted] = await tx
    .insert(repositories)
    .values({
      teamId: input.teamId,
      fullName: input.fullName,
      defaultBranch,
      private: resolved.private || (input.private ?? false),
      providerConfig: githubProviderConfig(installationId, resolved.githubId),
      inaccessibleAt: null,
      // EXP-557: the connector becomes the repo's sharer (manages it
      // alongside owners).
      sharedByUserId: input.userId,
    })
    .onConflictDoNothing({
      target: [repositories.teamId, repositories.fullName],
    })
    .returning({ id: repositories.id })
  if (inserted) return inserted.id

  // Already registered — un-archive, refresh the installation binding, clear
  // any stale no-access flag (a re-connect just proved access), and return the
  // existing row. The sharer only changes when the row was archived or never
  // had one (EXP-557): re-adding a live repo must not quietly transfer its
  // manage rights away from the original sharer. SET expressions read the OLD
  // row, so referencing archived_at next to its own reset is sound.
  const [existing] = await tx
    .update(repositories)
    .set({
      archivedAt: null,
      providerConfig: providerConfigWithInstallation(installationId, resolved.githubId),
      inaccessibleAt: null,
      // #FEED-322: the connect gate just read GitHub's visibility.
      private: resolved.private,
      sharedByUserId: sql`case when ${repositories.archivedAt} is not null or ${repositories.sharedByUserId} is null then ${input.userId} else ${repositories.sharedByUserId} end`,
    })
    .where(
      and(
        eq(repositories.teamId, input.teamId),
        eq(repositories.fullName, input.fullName)
      )
    )
    .returning({ id: repositories.id })
  // A concurrent delete between the onConflictDoNothing INSERT and this UPDATE
  // leaves nothing to un-archive — surface a retryable CONFLICT rather than
  // dereferencing undefined.
  if (!existing) {
    throw new TRPCError({
      code: `CONFLICT`,
      message: `Repository was removed concurrently. Retry.`,
    })
  }
  return existing.id
}

// Heal a batch of repo rows against GitHub's authoritative default branch (L30)
// and visibility (#FEED-322): return each row carrying the live values when
// they're known and disagree, and
// persist the fix best-effort (`persist` failures never fail the read). A
// resolved live branch also proves the App can still reach the repo, so it
// clears a stale `inaccessibleAt` flag; a null result never SETS the flag —
// the lookup is too flaky to be evidence of lost access (only webhooks and the
// verified token mint set it). The `resolve` lookup defaults to the
// short-cached resolver so a fan-out read can't hammer GitHub; both `resolve`
// and `persist` are injectable for tests.
export type RepoHealPatch = {
  defaultBranch?: string
  private?: boolean
  clearInaccessible?: boolean
}

export async function healRepoDefaultBranches<
  R extends {
    id: string
    fullName: string
    defaultBranch: string
    private?: boolean
    inaccessibleAt?: Date | null
    installationId?: number | null
  },
>(
  repos: R[],
  persist: (id: string, patch: RepoHealPatch) => Promise<void>,
  resolve: (
    fullName: string,
    installationId: number | null
  ) => Promise<LiveRepoMeta | null> = (fullName, installationId) => resolveRepoDefaultBranchCached(fullName, { installationId })
): Promise<R[]> {
  return Promise.all(
    repos.map(async (repo) => {
      let live: LiveRepoMeta | null = null
      try {
        live = await resolve(repo.fullName, repo.installationId ?? null)
      } catch (err) {
        console.warn(
          `[repositories] default-branch heal lookup failed for ${repo.fullName}`,
          err
        )
      }
      if (!live) return repo
      // #EXP-2863: an answer under another name is another repository's.
      if (live.fullName && live.fullName.toLowerCase() !== repo.fullName.toLowerCase()) return repo
      const patch: RepoHealPatch = {}
      if (live.defaultBranch !== repo.defaultBranch) patch.defaultBranch = live.defaultBranch
      if (repo.private !== undefined && live.private !== repo.private) patch.private = live.private
      if (repo.inaccessibleAt != null) patch.clearInaccessible = true
      if (!patch.defaultBranch && patch.private === undefined && !patch.clearInaccessible) return repo
      try {
        await persist(repo.id, patch)
      } catch (err) {
        console.warn(
          `[repositories] default-branch heal write failed for ${repo.fullName}`,
          err
        )
      }
      return {
        ...repo,
        defaultBranch: live.defaultBranch,
        ...(patch.private !== undefined ? { private: patch.private } : {}),
        ...(patch.clearInaccessible ? { inaccessibleAt: null } : {}),
      }
    })
  )
}

/** #FEED-367: what a GitHub row GitHub renamed (or transferred) becomes:
 *  `rename` = it takes the new name; `archive` = the team already connected
 *  the new name as its own row, so this one is a dead duplicate (its boards
 *  move to that row). */
export type RenamedRepoFix = { kind: `rename`; fullName: string } | { kind: `archive`; fullName: string; intoId: string }

export function renamedRepoFix(
  row: { id: string },
  now: string,
  team: ReadonlyArray<{ id: string; fullName: string }>
): RenamedRepoFix {
  const taken = team.find((other) => other.id !== row.id && other.fullName.toLowerCase() === now.toLowerCase())
  return taken ? { kind: `archive`, fullName: now, intoId: taken.id } : { kind: `rename`, fullName: now }
}

/** #FEED-367: a GitHub row the App lost access to may only have been
 *  RENAMED on GitHub (its webhook missed, or the new name connected first):
 *  GitHub's redirect names it now, and the row is renamed or, a duplicate,
 *  archived (the shape drops it on every platform). → the rows still live. */
export async function healRenamedRepos<
  R extends { id: string; fullName: string; provider: string; inaccessibleAt?: Date | null; providerConfig?: unknown },
>(
  repos: R[],
  persist: (row: R, fix: RenamedRepoFix) => Promise<void>,
  resolve: (fullName: string, installationId: number | null) => Promise<string | null> = resolveRenamedRepo
): Promise<R[]> {
  const out: R[] = []
  for (const repo of repos) {
    if (repo.provider !== `github` || repo.inaccessibleAt == null) {
      out.push(repo)
      continue
    }
    const now = await resolve(repo.fullName, installationIdOf(repo.providerConfig)).catch(() => null)
    if (!now) {
      out.push(repo)
      continue
    }
    const fix = renamedRepoFix(repo, now, repos)
    try {
      await persist(repo, fix)
    } catch (err) {
      console.warn(`[repositories] renamed-repo heal failed for ${repo.fullName}`, err)
      out.push(repo)
      continue
    }
    if (fix.kind === `rename`) out.push({ ...repo, fullName: fix.fullName })
  }
  return out
}

// The branch the product treats as "the default branch" (EXP-462): the
// team-chosen override when set, GitHub's healed default otherwise. Every
// payload named `defaultBranch` that a consumer acts on (worktree base, PR
// base, trunk reset, diffs) carries THIS value — the raw GitHub column only
// surfaces as `githubDefaultBranch` in the settings payloads.
export function effectiveDefaultBranch(repo: {
  defaultBranch: string
  defaultBranchOverride: string | null
}): string {
  return repo.defaultBranchOverride ?? repo.defaultBranch
}

// EXP-712: the branch a BOARD develops on — its own `default_branch` when
// set, else the repo's effective default. Every board-scoped consumer
// (worktree base, PR base, conflict-fix rebase target, branch diffs) resolves
// through this so two boards on one repo can target different branches.
export function effectiveBoardBranch(
  board: { defaultBranch: string | null },
  repo: { defaultBranch: string; defaultBranchOverride: string | null }
): string {
  return board.defaultBranch ?? effectiveDefaultBranch(repo)
}

// The board's own branch pin, but ONLY while the board still points at
// `fullName` — the PR paths derive their repo from the PR URL, and a board
// since retargeted to another repo must not lend its branch to a PR that
// lives elsewhere. Null = fall through to the repo-level resolution.
export async function boardBranchOverride(
  boardId: string,
  fullName: string
): Promise<string | null> {
  const { db } = await import(`@/db/connection`)
  const [row] = await db
    .select({ defaultBranch: boards.defaultBranch })
    .from(boards)
    .innerJoin(repositories, eq(repositories.id, boards.repositoryId))
    .where(and(eq(boards.id, boardId), eq(repositories.fullName, fullName)))
    .limit(1)
  return row?.defaultBranch ?? null
}

// Board → repo resolution (v4): a board is backed by exactly one repo via
// `boards.repositoryId`. Returns null only for dangling data (archived repo).
// Shared by repositories.forIssue and steer.startSession's precondition.
// `defaultBranch` is the EFFECTIVE branch: the board's own pin (EXP-712),
// else the repo's override-aware default.
export async function resolveBoardRepository(boardId: string) {
  const { db } = await import(`@/db/connection`)
  const [row] = await db
    .select({
      repositoryId: repositories.id,
      provider: repositories.provider,
      fullName: repositories.fullName,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
      boardDefaultBranch: boards.defaultBranch,
      installationId: repoInstallationId(),
      githubId: repoGithubId(),
    })
    .from(boards)
    .innerJoin(repositories, eq(repositories.id, boards.repositoryId))
    .where(and(eq(boards.id, boardId), isNull(repositories.archivedAt)))
    .limit(1)
  if (!row) return null
  const { defaultBranchOverride, boardDefaultBranch, ...rest } = row
  return {
    ...rest,
    defaultBranch: effectiveBoardBranch(
      { defaultBranch: boardDefaultBranch },
      row
    ),
  }
}

export async function loadRepository(repositoryId: string) {
  const { db } = await import(`@/db/connection`)
  const [repo] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      provider: repositories.provider,
      fullName: repositories.fullName,
      remoteUrl: repositories.remoteUrl,
      defaultBranch: repositories.defaultBranch,
      defaultBranchOverride: repositories.defaultBranchOverride,
      private: repositories.private,
      installationId: repoInstallationId(),
      githubId: repoGithubId(),
      inaccessibleAt: repositories.inaccessibleAt,
      sharedByUserId: repositories.sharedByUserId,
      archivedAt: repositories.archivedAt,
    })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  if (!repo) {
    throw new TRPCError({ code: `NOT_FOUND`, message: `Repository not found` })
  }
  return repo
}

// EXP-626: the repo-by-id lookup a repository-named PR open needs — the
// `loadRepository` row minus archived repos (a PR must never be opened
// against a repo the team retired), with the EFFECTIVE default branch
// already resolved so the caller can use it as the PR base.
// Authorization stays with the caller (membership + scope + link-gate); this
// only resolves the row.
export async function loadRepositoryForTeam(repositoryId: string): Promise<{
  id: string
  teamId: string
  fullName: string
  defaultBranch: string
}> {
  const repo = await loadRepository(repositoryId)
  if (repo.archivedAt) {
    throw new TRPCError({
      code: `PRECONDITION_FAILED`,
      message: `${repo.fullName} is archived for this team. Restore it in team settings → Repositories.`,
    })
  }
  return {
    id: repo.id,
    teamId: repo.teamId,
    fullName: repo.fullName,
    defaultBranch: effectiveDefaultBranch(repo),
  }
}

// The Reviews queue's "everything else" source: open PRs listed live from
// GitHub for every team repo. Short in-process cache so tab switches and
// re-mounts don't hammer the GitHub API; busted when a PR gets recorded.
const OPEN_PULLS_TTL_MS = 60_000
interface CachedOpenPulls {
  expiresAt: number
  repos: Array<{ repositoryId: string; fullName: string; pulls: OpenPull[] }>
}
const openPullsCache = new Map<string, CachedOpenPulls>()

/** EXP-1244: drop a team's cached `openPulls` once one of its PRs gets linked
 *  (the MCP `pr_open` paths, the webhook's PR-opened stamping, a merge). */
export function invalidateOpenPulls(teamId: string): void {
  openPullsCache.delete(teamId)
}

/**
 * Every PR url recorded in these repositories (EXP-1291: `pull_requests`),
 * ACROSS teams: a recorded PR renders from the synced rows no matter whose
 * team holds it. Exported for `openPulls`' test.
 */
export async function linkedPrUrls(
  database: Pick<typeof db, `select`>,
  repositoryIds: ReadonlyArray<string>,
  repoFullNames: ReadonlyArray<string> = []
): Promise<Set<string>> {
  if (repositoryIds.length === 0 && repoFullNames.length === 0) return new Set()
  const byRepo = repositoryIds.length
    ? await database
        .select({ url: pullRequests.url })
        .from(pullRequests)
        .where(inArray(pullRequests.repositoryId, [...repositoryIds]))
    : []
  // Another team's row for the same GitHub repo records its PRs too.
  const byName = repoFullNames.length
    ? await database
        .select({ url: pullRequests.url })
        .from(pullRequests)
        .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
        .where(inArray(repositories.fullName, [...repoFullNames]))
    : []
  return new Set([...byRepo, ...byName].map((row) => row.url))
}

/** Pure: GitHub now names a DIFFERENT installation for the row's full name
 * than the one it was connected through (the repo was transferred, or deleted
 * and re-created under someone else's installation). The row's authorization
 * came from the old installation, so it is not healed onto the new one: the
 * team reconnects it. A NULL stored id (legacy rows) still heals. */
export function installationDrifted(
  storedInstallationId: number | null,
  resolvedInstallationId: number
): boolean {
  return (
    storedInstallationId != null &&
    storedInstallationId !== resolvedInstallationId
  )
}

async function markRepoInaccessible(repoId: string): Promise<void> {
  const { db } = await import(`@/db/connection`)
  await db
    .update(repositories)
    .set({ inaccessibleAt: new Date() })
    .where(and(eq(repositories.id, repoId), isNull(repositories.inaccessibleAt)))
}

// Resolve the App installation token for a repo row. The row's existence IS
// the team's authorization (SLOP-7: a member with push access connected it);
// the token is repo-scoped at mint. Returns null when no token is available
// (callers may still read public repos unauthenticated / via GITHUB_TOKEN),
// including a drifted installation, which also flags the row.
export async function resolveGatedRepoToken(repo: {
  id: string
  teamId: string
  fullName: string
  installationId: number | null
  /** GitHub's id of the repository, once known (`repoGithubId()`). */
  githubId: number | null
  provider?: string | null
}): Promise<string | null> {
  // #EXP-1616: eCode's own forge needs no GitHub token.
  if (repo.provider === `ecode`) return null
  if (!githubAppConfigured()) return null
  const resolved = await resolveRepoInstallationTokenInfo(repo.fullName, {
    fallbackInstallationId: repo.installationId,
    // #EXP-2863: once GitHub's id is known, the token names the repository by it.
    ...(repo.githubId != null ? { repositoryId: repo.githubId } : {}),
  })
  if (!resolved) return null
  if (installationDrifted(repo.installationId, resolved.installationId)) {
    await markRepoInaccessible(repo.id)
    return null
  }
  return resolved.token
}

/** The JIT credential behind `installationToken` and `credentials`
 *  (#EXP-1614): the gated mint, the row's bookkeeping, the effective
 *  default branch, and where git reaches the repo. */
async function mintRepoCredentials(
  db: Pick<typeof import("@/db/connection")[`db`], `update`>,
  userId: string,
  input: { repositoryId: string; boardId?: string }
) {
  const repo = await loadRepository(input.repositoryId)
  if (repo.provider === `ecode`) {
    // #EXP-1616: eCode's own git: a repo-scoped token for git-remote-exp.
    const { ecodeCredentials } = await import(`@/lib/ecode/repos`)
    const minted = await ecodeCredentials(userId, repo.id)
    const boardBranch = input.boardId ? await boardBranchOverride(input.boardId, repo.fullName) : null
    return { ...minted, defaultBranch: boardBranch ?? minted.defaultBranch }
  }
  // Team coding: any member of the repo's team may mint a JIT token
  // (assertRepoCapability = plain team membership).
  // Per-installer attribution is intentionally NOT required here: the repo
  // is only present in this team because a member legitimately
  // connected it (connectRepositoryInTx proved their push access). The
  // team's ownership of the repo row is the authorization; requiring the
  // caller to also be the original connector would break coding for every
  // other teammate.
  await assertRepoCapability(userId, repo.teamId)
  if (!githubAppConfigured()) {
    throw new TRPCError({
      code: `PRECONDITION_FAILED`,
      message: `GitHub App is not configured on this instance`,
    })
  }

  // Fall back to the installation persisted at connect time when GitHub's
  // per-repo lookup misses — see resolveRepoInstallationTokenInfo (fixes
  // the spurious 412 when the repo IS covered by a known installation). The
  // fallback token is VERIFIED against the repo, so a null here means the
  // App genuinely lost access (repo removed from the installation's
  // selection, or uninstalled) — stamp the row so the settings UI shows the
  // no-access badge, and tell the caller how to fix it. A repo GitHub now
  // places under a DIFFERENT installation is refused the same way
  // (installationDrifted): the team reconnects it.
  // #EXP-2863: the token carries the member rights the installation granted
  // (`memberPermissions`; runner registration stays the server's own call).
  let grant: `unknown` | `empty` | null = null
  const resolved = await resolveRepoInstallationTokenInfo(repo.fullName, {
    fallbackInstallationId: repo.installationId,
    // #EXP-2863: once GitHub's id is known, the token names the repository by it.
    repositoryId: repo.githubId,
    permissions: async (installationId) => {
      const granted = await installationPermissions(installationId)
      const kept = granted ? memberPermissions(granted) : null
      if (!kept || Object.keys(kept).length === 0) {
        grant = kept ? `empty` : `unknown`
        throw new Error(`No member rights to ask for`)
      }
      return kept
    },
  }).catch((err: unknown) => {
    if (grant) return null
    throw err
  })
  if (grant === `unknown`) {
    throw new TRPCError({
      code: `INTERNAL_SERVER_ERROR`,
      message: `GitHub did not answer which rights the App has on ${repo.fullName}. Try again in a moment.`,
    })
  }
  if (grant === `empty`) {
    throw new TRPCError({
      code: `PRECONDITION_FAILED`,
      message: `The GitHub App has none of the rights a member's token carries on ${repo.fullName}.`,
    })
  }
  if (
    !resolved ||
    installationDrifted(repo.installationId, resolved.installationId)
  ) {
    await db
      .update(repositories)
      .set({ inaccessibleAt: new Date() })
      .where(
        and(
          eq(repositories.id, repo.id),
          isNull(repositories.inaccessibleAt)
        )
      )
    throw new TRPCError({
      code: `PRECONDITION_FAILED`,
      message: resolved
        ? `${repo.fullName} now belongs to a different GitHub App installation. Reconnect it in team settings → Repositories, then retry.`
        : `The GitHub App no longer has access to ${repo.fullName}. Re-grant it on GitHub (team settings → Repositories), then retry.`,
    })
  }
  const token = resolved.token
  // The mint just proved access — fill a legacy NULL installation id and
  // clear a stale no-access flag (best-effort bookkeeping). A different
  // stored id was refused above.
  if (repo.installationId == null || repo.inaccessibleAt != null) {
    await db
      .update(repositories)
      .set({
        providerConfig: providerConfigWithInstallation(resolved.installationId),
        inaccessibleAt: null,
      })
      .where(eq(repositories.id, repo.id))
  }
  // GitHub is authoritative on the default branch — a stale/misseeded row
  // (e.g. `main` for a `master` repo) would break the launcher's
  // `git worktree add … origin/<default>`. Prefer the live value; heal the
  // row when it drifted; fall back to the stored value if the lookup fails.
  // A team-chosen override (EXP-462) wins over both — the launcher must
  // base worktrees on the branch the team actually develops on.
  // #EXP-2863: read with the token just minted (bound to the entry's
  // installation, and to its id once known). Without a stored id the answer
  // is what binds the entry: no answer, no token.
  const live = await resolveRepoDefaultBranch(repo.fullName, { token })
  if (!live && repo.githubId == null) {
    throw new TRPCError({
      code: `PRECONDITION_FAILED`,
      message: `GitHub did not answer for ${repo.fullName}. Try again in a moment.`,
    })
  }
  // #EXP-2863: GitHub answers for a renamed or transferred repository under
  // its new name (and its id): the entry is the repository it was connected
  // as, so another name or id is refused; the first answer stores the id.
  const moved =
    (live?.fullName != null && live.fullName.toLowerCase() !== repo.fullName.toLowerCase()) ||
    (live?.githubId != null && repo.githubId != null && live.githubId !== repo.githubId)
  if (moved) {
    throw new TRPCError({
      code: `PRECONDITION_FAILED`,
      message: `This repository was renamed or moved on GitHub. Reconnect it in team settings → Repositories.`,
    })
  }
  if (live?.githubId != null && repo.githubId == null) {
    await db.update(repositories).set({ providerConfig: providerConfigWithGithubId(live.githubId) }).where(eq(repositories.id, repo.id))
  }
  const liveDefaultBranch = live?.defaultBranch ?? null
  if (live && (live.defaultBranch !== repo.defaultBranch || live.private !== repo.private)) {
    await db
      .update(repositories)
      .set({ defaultBranch: live.defaultBranch, private: live.private })
      .where(eq(repositories.id, repo.id))
  }
  const boardBranch = input.boardId
    ? await boardBranchOverride(input.boardId, repo.fullName)
    : null
  return {
    token,
    fullName: repo.fullName,
    defaultBranch:
      boardBranch ??
      repo.defaultBranchOverride ??
      liveDefaultBranch ??
      repo.defaultBranch,
    // GitHub's REAL expiry for the (possibly cache-served) token — EXP-73:
    // a synthetic now+55min here once labeled a nearly-dead cached token
    // "fresh", and every desktop freshness check trusted the fiction. The
    // desktop schedules its credential refresh from this value.
    expiresAt: new Date(resolved.expiresAt),
    remoteUrl: repo.remoteUrl ?? githubRemote(repo.fullName).remoteUrl,
    username: githubRemote(repo.fullName).username,
  }
}

/** #EXP-1614: a row as clients see it: `provider_config` is server-only. */
function clientRepository<T extends { providerConfig?: unknown; syncTokenCiphertext?: unknown }>(
  row: T
): Omit<T, `providerConfig` | `syncTokenCiphertext`> & { installationId: number | null; formerSlugs: string[] } {
  // #EXP-2176: the sealed deploy token never leaves the server.
  const { providerConfig, syncTokenCiphertext: _sealed, ...rest } = row
  // The installation stays on the wire (the settings rows name it) though
  // the column moved into provider_config. #EXP-2745: the slugs a renamed
  // hosted repo had (the repo page sends `/repos/<old slug>/…` on to it).
  return {
    ...rest,
    installationId: installationIdOf(providerConfig),
    formerSlugs: formerNamesOf(providerConfig).map((entry) => entry.slug),
  }
}

/** #EXP-2176: a sync's mode, the other side and its deploy token. */
const syncInput = z.object({
  mode: z.enum([`mirror`, `import`]),
  url: z.string().max(400).nullish(),
  token: z.string().max(4096).nullish(),
  // #EXP-2534: false = a mirror keeps the other side's own branches.
  prune: z.boolean().optional(),
})

/** A Code tab read's place: a ref (branch, tag, sha) and a repo path ('' = root). */
const codeAt = z.object({
  repositoryId: z.string().uuid(),
  ref: z.string().min(1).max(255),
  path: z.string().max(4096).optional(),
})

export const repositoriesRouter = router({
  // Member-readable: the team's repos + the boards each one backs (for the
  // settings "in use by" chips and mobile pickers).
  list: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertRepoCapability(ctx.session.user.id, input.teamId)

      const rawRepos = await ctx.db
        .select()
        .from(repositories)
        .where(
          and(
            eq(repositories.teamId, input.teamId),
            isNull(repositories.archivedAt)
          )
        )
        .orderBy(asc(repositories.sortOrder), asc(repositories.fullName))

      // Heal a stale/misseeded `defaultBranch` the same way `installationToken`
      // does — GitHub is authoritative (L30). Bounded by a short in-process
      // cache so a fan-out read can't hammer GitHub; the write is best-effort but
      // the returned rows always carry the live value when known. A successful
      // lookup doubles as an accessibility proof and clears a stale no-access
      // flag.
      // #EXP-1616: an ecode repo has no GitHub to heal from.
      // #FEED-367: first a row GitHub renamed: renamed, or archived when the
      // team already connected the new name.
      const live = await healRenamedRepos(rawRepos, async (row, fix) => {
        if (fix.kind === `rename`) {
          await ctx.db
            .update(repositories)
            .set({ fullName: fix.fullName, inaccessibleAt: null })
            .where(
              and(
                eq(repositories.id, row.id),
                sql`not exists (select 1 from repositories as taken where taken.team_id = "repositories"."team_id" and taken.full_name = ${fix.fullName})`
              )
            )
          return
        }
        await ctx.db.transaction(async (tx) => {
          await tx.update(boards).set({ repositoryId: fix.intoId }).where(eq(boards.repositoryId, row.id))
          await tx.update(repositories).set({ archivedAt: new Date() }).where(eq(repositories.id, row.id))
        })
      })
      const healed = await healRepoDefaultBranches(live.filter((repo) => repo.provider !== `ecode`), (id, patch) =>
        ctx.db
          .update(repositories)
          .set({
            ...(patch.defaultBranch
              ? { defaultBranch: patch.defaultBranch }
              : {}),
            ...(patch.private !== undefined ? { private: patch.private } : {}),
            ...(patch.clearInaccessible ? { inaccessibleAt: null } : {}),
          })
          .where(eq(repositories.id, id))
          .then(() => {})
      )
      const healedById = new Map(healed.map((repo) => [repo.id, repo]))
      const repos = live.map((repo) => healedById.get(repo.id) ?? repo)

      // Boards that point at these repos, computed from boards.repositoryId.
      const boardRows = await ctx.db
        .select({
          id: boards.id,
          name: boards.name,
          slug: boards.slug,
          repositoryId: boards.repositoryId,
        })
        .from(boards)
        // Trashed/archived boards are gone for the "used by …" tag too.
        .where(and(eq(boards.teamId, input.teamId), boardVisible()))

      // The sharers' display identity for the ×4 "Shared by" rows (EXP-557).
      const sharerIds = [
        ...new Set(
          repos
            .map((repo) => repo.sharedByUserId)
            .filter((id): id is string => Boolean(id))
        ),
      ]
      const sharerRows =
        sharerIds.length > 0
          ? await ctx.db
              .select({
                id: users.id,
                name: users.name,
                email: users.email,
              })
              .from(users)
              .where(inArray(users.id, sharerIds))
          : []
      const sharerById = new Map(sharerRows.map((row) => [row.id, row]))

      // `defaultBranch` = the effective branch every consumer should act on
      // (old desktop builds included); the raw healed GitHub value rides along
      // as `githubDefaultBranch` for the settings picker.
      return repos.map((repo) => ({
        ...clientRepository(repo),
        defaultBranch: effectiveDefaultBranch(repo),
        githubDefaultBranch: repo.defaultBranch,
        sharedBy: repo.sharedByUserId
          ? (sharerById.get(repo.sharedByUserId) ?? null)
          : null,
        boards: boardRows
          .filter((p) => p.repositoryId === repo.id)
          .map((p) => ({ id: p.id, name: p.name, slug: p.slug })),
      }))
    }),

  // Member-readable: every open pull request across the team's repos
  // that is NOT recorded in `pull_requests` (those render from the synced
  // rows; `pullRequests.*` acts on them after `resolvePullRequest` records one). Listed live from GitHub so PRs opened outside the issue
  // flow — PRs on other branches, manual PRs, external contributors —
  // still land in the Reviews queue.
  openPulls: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertRepoCapability(ctx.session.user.id, input.teamId)

      const cached = openPullsCache.get(input.teamId)
      if (cached && cached.expiresAt > Date.now()) {
        return { repos: cached.repos }
      }

      const repos = await ctx.db
        .select({
          id: repositories.id,
          fullName: repositories.fullName,
          teamId: repositories.teamId,
          installationId: repoInstallationId(),
          githubId: repoGithubId(),
        })
        .from(repositories)
        .where(
          and(
            eq(repositories.teamId, input.teamId),
            isNull(repositories.archivedAt)
          )
        )
        .orderBy(asc(repositories.sortOrder), asc(repositories.fullName))

      // Recorded PRs (`pull_requests`) are excluded by URL — they render
      // from the synced rows. EXP-1244: recorded by ANY team, keyed on the
      // repo, not the caller's team; the exclusion only HIDES a row.
      const linkedUrls = await linkedPrUrls(
        ctx.db,
        repos.map((repo) => repo.id),
        repos.map((repo) => repo.fullName)
      )

      const results = await Promise.all(
        repos.map(async (repo) => {
          try {
            const { forge, at } = await forgeAt(repo, await resolveGatedRepoToken(repo))
            const pulls: OpenPull[] = (await forge.listOpen(at)).map((pull) => ({
              number: pull.number,
              url: pull.url,
              title: pull.title,
              branch: pull.headRef,
              baseBranch: pull.baseRef,
              draft: pull.draft,
              authorLogin: pull.authorLogin,
              authorAvatarUrl: pull.authorAvatarUrl,
              createdAt: pull.createdAt,
            }))
            return {
              repositoryId: repo.id,
              fullName: repo.fullName,
              pulls: pulls.filter((pull) => !linkedUrls.has(pull.url)),
            }
          } catch {
            // Unreachable repo (App access revoked, private repo without a
            // token, GitHub hiccup) — the queue shows what it can.
            return { repositoryId: repo.id, fullName: repo.fullName, pulls: [] }
          }
        })
      )

      openPullsCache.set(input.teamId, {
        expiresAt: Date.now() + OPEN_PULLS_TTL_MS,
        repos: results,
      })
      return { repos: results }
    }),

  // Any member: register a repo THEIR OWN GitHub connection grants (EXP-557 —
  // connecting shares it with the team; the actor becomes its sharer). The
  // installation id is resolved server-side from GitHub — clients never
  // supply it.
  add: standingProcedure
    .input(
      z.object({
        teamId: z.string().uuid(),
        fullName: fullNameSchema,
        defaultBranch: z.string().min(1).max(255).optional(),
        private: z.boolean().optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      await assertTeamMember(ctx.session.user.id, input.teamId)

      // The install-check + upsert + un-archive sequence is connectRepositoryInTx
      // (shared with boards.create's inline connect) — call it, then load the
      // full row to hand back.
      const repository = await ctx.db.transaction(async (tx) => {
        const repositoryId = await connectRepositoryInTx(tx, {
          userId: ctx.session.user.id,
          teamId: input.teamId,
          fullName: input.fullName,
          defaultBranch: input.defaultBranch,
          private: input.private,
        })
        const [row] = await tx
          .select()
          .from(repositories)
          .where(eq(repositories.id, repositoryId))
          .limit(1)
        return row ? clientRepository(row) : row
      })
      return { repository }
    }),

  // Sharer or owner: hard-delete. #EXP-2171: a board naming it as its
  // DEFAULT loses the default (`boards.repository_id` is `set null`); the
  // clients confirm first, naming those boards.
  remove: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid() }))
    .mutation(async ({ ctx, input }) => {
      const repo = await loadRepository(input.repositoryId)
      if (repo.provider === `ecode`) {
        // #EXP-1616: owners only; the bucket objects go with it.
        await assertWebForProtected(ctx, repo.id)
        const { removeEcodeRepository } = await import(`@/lib/ecode/repos`)
        await removeEcodeRepository(ctx.session.user.id, repo.id)
        return { ok: true as const }
      }
      await assertRepoManager(ctx.session.user.id, repo)
      await ctx.db.delete(repositories).where(eq(repositories.id, input.repositoryId))
      return { ok: true as const }
    }),

  // Any member: the repo's branch names for the default-branch picker
  // (EXP-462). Listed live from GitHub — never persisted. A read on a shared
  // repo, so plain membership (the PIN itself stays sharer/owner).
  listBranches: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const repo = await loadRepository(input.repositoryId)
      if (repo.provider === `ecode`) {
        const { ecodeBranches } = await import(`@/lib/ecode/repos`)
        return { branches: (await ecodeBranches(ctx.session.user.id, repo.id)).map((b) => b.name) }
      }
      await assertRepoCapability(ctx.session.user.id, repo.teamId)
      const token = await resolveGatedRepoToken(repo)
      let branches: string[]
      try {
        branches = await listRepoBranches(repo.fullName, token)
      } catch {
        throw new TRPCError({
          code: `BAD_GATEWAY`,
          message: `Could not list branches of ${repo.fullName} from GitHub`,
        })
      }
      return { branches }
    }),

  // Sharer or owner: pin the branch the product treats as the repo's default
  // (EXP-462) — PR base, worktree base, trunk sync, diffs. `branch: null`
  // clears the pin (follow GitHub again), and picking GitHub's current
  // default normalizes to null so such a repo keeps tracking GitHub renames.
  // The GitHub-truth `defaultBranch` column keeps being healed underneath.
  setDefaultBranch: authedProcedure
    .input(
      z.object({
        repositoryId: z.string().uuid(),
        branch: z.string().min(1).max(255).nullable(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const repo = await loadRepository(input.repositoryId)
      if (repo.provider === `ecode`) {
        // #EXP-1616: no forge default to follow: the branch IS the default.
        await assertWebForProtected(ctx, repo.id)
        const { setEcodeDefaultBranch } = await import(`@/lib/ecode/repos`)
        const updated = await setEcodeDefaultBranch(ctx.session.user.id, repo.id, input.branch ?? `main`)
        return {
          repository: {
            ...clientRepository(updated),
            defaultBranch: effectiveDefaultBranch(updated),
            githubDefaultBranch: updated.defaultBranch,
          },
        }
      }
      await assertRepoManager(ctx.session.user.id, repo)

      let override = input.branch
      let live: string | null = null
      let livePrivate: boolean | null = null
      if (override != null) {
        // Validate against GitHub so a typo can't brick every worktree/PR
        // base. Verified with the same gated token the reads use; an
        // unreachable repo surfaces as a real error, not a silent save.
        const { forge, at } = await forgeAt(repo, await resolveGatedRepoToken(repo))
        let exists: boolean
        try {
          exists = (await forge.readBranch(at, override)) !== null
        } catch {
          throw new TRPCError({
            code: `BAD_GATEWAY`,
            message: `Could not verify '${override}' on ${repo.fullName} — GitHub is unreachable`,
          })
        }
        if (!exists) {
          throw new TRPCError({
            code: `BAD_REQUEST`,
            message: `'${override}' is not a branch of ${repo.fullName}`,
          })
        }
        // Normalize against GitHub's LIVE default, not the possibly-stale
        // stored column (EXP-466): right after a GitHub default-branch
        // rename, pinning the stale-stored name must store the pin, not
        // silently clear it. Unresolvable (App can't reach the repo right
        // now) degrades to the stored value.
        const meta = await resolveRepoDefaultBranchCached(repo.fullName, { installationId: repo.installationId, githubId: repo.githubId })
        live = meta?.defaultBranch ?? null
        livePrivate = meta?.private ?? null
        if (override === (live ?? repo.defaultBranch)) override = null
      }

      // Heal the GitHub-truth column in the same write when the live lookup
      // disagreed, so the returned `githubDefaultBranch` is fresh (same
      // spirit as healRepoDefaultBranches).
      const [updated] = await ctx.db
        .update(repositories)
        .set({
          defaultBranchOverride: override,
          ...(live && live !== repo.defaultBranch
            ? { defaultBranch: live }
            : {}),
          ...(livePrivate != null && livePrivate !== repo.private
            ? { private: livePrivate }
            : {}),
        })
        .where(eq(repositories.id, repo.id))
        .returning()
      if (!updated) {
        throw new TRPCError({
          code: `NOT_FOUND`,
          message: `Repository was removed concurrently`,
        })
      }
      return {
        repository: {
          ...clientRepository(updated),
          defaultBranch: effectiveDefaultBranch(updated),
          githubDefaultBranch: updated.defaultBranch,
        },
      }
    }),

  // #EXP-2175 (getting-started.json `push`): whether the team has code: a
  // linked GitHub repository, or a hosted one holding a ref. One cheap
  // existence query (never `list`, which heals against GitHub).
  hasCode: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      await assertTeamMember(ctx.session.user.id, input.teamId)
      const [row] = await ctx.db
        .select({ id: repositories.id })
        .from(repositories)
        .where(
          and(
            eq(repositories.teamId, input.teamId),
            isNull(repositories.archivedAt),
            sql`(${repositories.provider} = 'github' OR EXISTS (SELECT 1 FROM ${repoRefs} WHERE ${repoRefs.repositoryId} = ${repositories.id}))`
          )
        )
        .limit(1)
      return { hasCode: row !== undefined }
    }),

  // #EXP-1616 (eCode's own git): an owner creates an EMPTY repo on the
  // team bucket; its first `git push exp://<team>/<name>` fills it.
  create: standingProcedure
    .input(
      z.object({
        teamId: z.string().uuid(),
        name: ecodeRepoName,
        defaultBranch: branchName.optional(),
        mirrorUrl: z.string().max(400).nullable().optional(),
        // #EXP-2171 (New › Repository): a line under the name.
        description: z.string().max(400).nullable().optional(),
        // #EXP-2176: Sync with GitHub from the start (mirror), or Import
        // once into the new, empty repository.
        sync: syncInput.optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const { createEcodeRepository } = await import(`@/lib/ecode/repos`)
      const { sync, ...create } = input
      // A mirror of its own deploy token needs no connection.
      const mirrorNext = sync?.mode === `mirror` && !sync.token ? sync.url?.trim() : null
      const row = await createEcodeRepository(ctx.session.user.id, sync ? { ...create, mirrorUrl: null, mirrorNext } : create)
      if (sync) {
        const { setRepositorySync } = await import(`@/lib/ecode/sync`)
        await setRepositorySync(ctx.session.user.id, { repositoryId: row.id, ...sync })
      }
      return { repository: clientRepository(row) }
    }),

  // #EXP-2745: owner: a hosted repository's new name (its id, PRs, CI and
  // sessions stay; the old name keeps resolving, `renameEcodeRepository`).
  rename: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid(), name: ecodeRepoName }))
    .mutation(async ({ ctx, input }) => {
      await assertWebForProtected(ctx, input.repositoryId)
      const { renameEcodeRepository } = await import(`@/lib/ecode/repos`)
      return { repository: clientRepository(await renameEcodeRepository(ctx.session.user.id, input)) }
    }),

  // ── #EXP-2225 / #EXP-2226: the Code tab (member-readable, both forges;
  // lib/ecode/code-reads.ts gates, caches and rate-limits every read) ──
  // #EXP-2236: ONE page + the repo's counts; `query` = the ref picker's
  // server search.
  refs: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid(), query: z.string().max(200).nullish() }))
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeRefs(ctx.session.user.id, input)),

  // #EXP-2236: a URL splat (`shepherd/phones-121/src`) → {ref, path, commit}:
  // the longest prefix that is a real ref wins, checked on the forge.
  resolveSplat: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid(), splat: z.string().max(4096) }))
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeResolveSplat(ctx.session.user.id, input)),

  tree: authedProcedure
    .input(codeAt)
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeTree(ctx.session.user.id, input)),

  blob: authedProcedure
    .input(codeAt)
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeBlob(ctx.session.user.id, input)),

  readme: authedProcedure
    .input(codeAt)
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeReadme(ctx.session.user.id, input)),

  lastCommits: authedProcedure
    .input(codeAt)
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeLastCommits(ctx.session.user.id, input)),

  log: authedProcedure
    .input(codeAt.extend({ cursor: z.string().max(400).nullish(), limit: z.number().int().min(1).max(100).optional() }))
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeLog(ctx.session.user.id, input)),

  blame: authedProcedure
    .input(codeAt)
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeBlame(ctx.session.user.id, input)),

  files: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid(), ref: z.string().min(1).max(255) }))
    .query(async ({ ctx, input }) => (await import(`@/lib/ecode/code-reads`)).codeFiles(ctx.session.user.id, input)),

  // #EXP-1616: the repo page's Settings tab (member-readable).
  settings: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const { ecodeRepositorySettings } = await import(`@/lib/ecode/repos`)
      return ecodeRepositorySettings(ctx.session.user.id, input.repositoryId)
    }),

  // #EXP-2860: owner, web app only: the default branch changes only through
  // a pull request (protected-branch.ts).
  setDefaultBranchProtection: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid(), protected: z.boolean() }))
    .mutation(async ({ ctx, input }) => {
      await setDefaultBranchProtection(ctx, input)
      return { protected: input.protected }
    }),

  // #EXP-1616: the repo page's Branches tab (member-readable).
  branches: authedProcedure
    .input(z.object({ repositoryId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const { ecodeBranches } = await import(`@/lib/ecode/repos`)
      return { branches: await ecodeBranches(ctx.session.user.id, input.repositoryId) }
    }),

  // #EXP-2176: owner: the GitHub sync (`repositories.sync`): `mirror`
  // pushes every ref change, `import` copies the URL once into an empty
  // repository, `none` stops. `token` = a deploy token for a non-GitHub
  // remote (sealed; undefined keeps it, null clears it). Answers the
  // Settings tab's `sync` (never the token).
  setSync: standingProcedure
    .input(syncInput.extend({ repositoryId: z.string().uuid(), mode: z.enum([`none`, `mirror`, `import`]) }))
    .mutation(async ({ ctx, input }) => {
      await assertWebForProtected(ctx, input.repositoryId)
      const { setRepositorySync } = await import(`@/lib/ecode/sync`)
      return setRepositorySync(ctx.session.user.id, input)
    }),

  // #EXP-2176: owner: Import once (`setSync` with mode `import`).
  import: standingProcedure
    .input(z.object({ repositoryId: z.string().uuid(), url: z.string().min(1).max(400), token: z.string().max(4096).nullish() }))
    .mutation(async ({ ctx, input }) => {
      await assertWebForProtected(ctx, input.repositoryId)
      const { setRepositorySync } = await import(`@/lib/ecode/sync`)
      return setRepositorySync(ctx.session.user.id, { ...input, mode: `import` })
    }),

  // #EXP-1616: owner: the optional mirror. #EXP-2176: the released
  // clients' call, now `setSync` (mirror | none).
  setMirror: standingProcedure
    .input(z.object({ repositoryId: z.string().uuid(), mirrorUrl: z.string().max(400).nullable(), enabled: z.boolean() }))
    .mutation(async ({ ctx, input }) => {
      await assertWebForProtected(ctx, input.repositoryId)
      const { setEcodeMirror } = await import(`@/lib/ecode/repos`)
      return setEcodeMirror(ctx.session.user.id, input)
    }),

  // #EXP-1616: owner: restore a bundle backup (a device job).
  restore: authedProcedure
    // #EXP-2201: `force` unset = a person confirmed the restore in the
    // repo's Settings (the clients' AlertDialog): forced. Agents (MCP) pass
    // false and get the refusal naming the refs.
    .input(z.object({ repositoryId: z.string().uuid(), backupId: z.string().uuid(), force: z.boolean().optional() }))
    .mutation(async ({ ctx, input }) => {
      await assertWebForProtected(ctx, input.repositoryId)
      const { restoreEcodeBackup } = await import(`@/lib/ecode/repos`)
      return restoreEcodeBackup(ctx.session.user.id, { ...input, force: input.force ?? true })
    }),

  // The launcher's clone-target resolution: issue → board → repositoryId.
  // Member-readable.
  forIssue: authedProcedure
    .input(z.object({ issueId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const issueCtx = await getIssueTeamContext(input.issueId)
      await assertRepoCapability(ctx.session.user.id, issueCtx.teamId)
      return resolveBoardRepository(issueCtx.boardId)
    }),

  // Member-gated middle tier of remote Changes visibility (§4.8, L18): the
  // issue's `exp/<IDENTIFIER>` branch compared against the repo default branch,
  // returned in the shared `prFiles` shape. Null when the branch was never
  // pushed (GitHub 404). ~60s per-branch cache lives in github-app.fetchBranchDiff.
  branchDiff: authedProcedure
    .input(z.object({ issueId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      const issueCtx = await getIssueTeamContext(input.issueId)
      await assertRepoCapability(ctx.session.user.id, issueCtx.teamId)

      const [issue] = await ctx.db
        .select({ identifier: issues.identifier })
        .from(issues)
        .where(eq(issues.id, input.issueId))
        .limit(1)
      if (!issue?.identifier) return null

      const repo = await resolveBoardRepository(issueCtx.boardId)
      // #EXP-2863: GitHub's comparison is for a connected GitHub repository;
      // a hosted one has none there.
      if (!repo || repo.provider !== `github`) return null

      const branch = issueBranchName(issue.identifier)
      // Warm-cache hit short-circuits BEFORE the token/installation lookups
      // (both uncached GitHub round-trips) — fetchBranchDiff would peek the same
      // cache, but only after the token's /repos/{repo}/installation call.
      // #EXP-2863: the answer is this entry's (entry and installation key it).
      const scope = `${repo.repositoryId}@${repo.installationId ?? ``}`
      const cached = peekBranchDiff(scope, repo.fullName, repo.defaultBranch, branch)
      if (cached) return cached

      // No token (an unresolved or changed installation) degrades to an
      // unauthenticated public-repo read.
      const token = await resolveGatedRepoToken({ ...repo, id: repo.repositoryId, teamId: issueCtx.teamId })
      return fetchBranchDiff({
        scope,
        repo: repo.fullName,
        base: repo.defaultBranch,
        branch,
        token,
      })
    }),

  // Session-gated JIT push token for the native launcher's ambient git
  // credentials (repo-local credential helper — EXP-73; the token no longer
  // rides the remote URL). Never persisted server-side — minted per session
  // and expires. Replaces the deleted companion.repoToken.
  // EXP-712: `boardId` (optional) names the board the launch is for, so the
  // returned `defaultBranch` is that board's branch when it pins one. A board
  // that no longer points at this repo is ignored (repo-level resolution).
  installationToken: standingProcedure
    .input(
      z.object({
        repositoryId: z.string().uuid(),
        boardId: z.string().uuid().optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      // #EXP-1614: the one-release shim (#NEW-14) of `credentials`; old
      // desktop builds read exactly these four fields.
      const minted = await mintRepoCredentials(ctx.db, ctx.session.user.id, input)
      return {
        token: minted.token,
        fullName: minted.fullName,
        defaultBranch: minted.defaultBranch,
        expiresAt: minted.expiresAt,
      }
    }),

  // #EXP-1614: how a device reaches the repo's git remote, provider-neutral:
  // the remote URL and an HTTP basic credential for it (GitHub:
  // `https://github.com/<full>.git`, `x-access-token` + the installation
  // token), so devices stop building GitHub URLs. Same gate as
  // installationToken (team membership; the row is the authorization).
  // #EXP-1616: `remote` (an `exp://<team>/<repo>` URL) instead of the id:
  // git-remote-exp knows only the URL git gave it.
  credentials: standingProcedure
    .input(
      z
        .object({
          repositoryId: z.string().uuid().optional(),
          remote: z.string().max(400).optional(),
          boardId: z.string().uuid().optional(),
        })
        .refine((v) => Boolean(v.repositoryId) !== Boolean(v.remote), `Pass repositoryId or remote`)
    )
    .mutation(async ({ ctx, input }) => {
      // By name: one answer for a repository that isn't there and one the
      // caller is no member for.
      const unknown = (e: unknown): never => {
        const hidden = input.remote && e instanceof TRPCError && (e.code === `NOT_FOUND` || e.code === `FORBIDDEN`)
        throw hidden ? new TRPCError({ code: `NOT_FOUND`, message: `${input.remote} is not a repository you can use` }) : e
      }
      const repositoryId =
        input.repositoryId ??
        (await (await import(`@/lib/ecode/repos`)).ecodeRepositoryIdForRemote(input.remote!).catch(unknown))
      const minted = await mintRepoCredentials(ctx.db, ctx.session.user.id, { repositoryId, boardId: input.boardId }).catch(unknown)
      return {
        remoteUrl: minted.remoteUrl,
        username: minted.username,
        token: minted.token,
        expiresAt: minted.expiresAt,
        fullName: minted.fullName,
        defaultBranch: minted.defaultBranch,
      }
    }),
})
