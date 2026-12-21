import { githubFetch, registerGithubToken, type GithubFetchInit } from "@/lib/integrations/github-client"
import crypto from "node:crypto"
import type { PullFile } from "@/lib/integrations/github-pr"
import { githubErrorMessage } from "@/lib/integrations/github-error"

// GitHub App auth: mint a short-lived **installation token** for a repo, scoped
// to exactly the permissions the App was granted (contents + pull_requests).
// This replaces the per-user OAuth token. The App's private key is stored
// base64-encoded (env-safe) in GITHUB_APP_PRIVATE_KEY.
//
// SLOP-7: the App's OAuth client credentials are NOT consumed here anymore —
// they configure Better Auth's `github` social provider (lib/auth/index.ts),
// which stores the user's token on their `accounts` row. Repo discovery and
// connect run on THAT token (lib/integrations/github-user.ts); this module
// keeps the App-JWT side: installation tokens, branch/diff reads, listings.

const APP_ID = process.env.GITHUB_APP_ID
const APP_SLUG = process.env.GITHUB_APP_SLUG
const PRIVATE_KEY_B64 = process.env.GITHUB_APP_PRIVATE_KEY
const OAUTH_CLIENT_ID = process.env.GITHUB_APP_CLIENT_ID
const OAUTH_CLIENT_SECRET = process.env.GITHUB_APP_CLIENT_SECRET

export function githubAppConfigured(): boolean {
  return Boolean(APP_ID && PRIVATE_KEY_B64)
}

/** #EXP-2863: the credential of a server read. The App's token for the
 *  entry, else, only on a server without the App, a self-hoster's
 *  `GITHUB_TOKEN`; with the App, no token = an unauthenticated read
 *  (public data only). */
export function githubReadToken(token: string | null | undefined): string | undefined {
  if (token) return token
  return githubAppConfigured() ? undefined : process.env.GITHUB_TOKEN || undefined
}

/** The App's OAuth client, for Better Auth's `github` provider. Null until
 * BOTH GITHUB_APP_CLIENT_ID and GITHUB_APP_CLIENT_SECRET are set. */
export function githubOAuthClient(): {
  clientId: string
  clientSecret: string
} | null {
  if (!OAUTH_CLIENT_ID || !OAUTH_CLIENT_SECRET) return null
  return { clientId: OAUTH_CLIENT_ID, clientSecret: OAUTH_CLIENT_SECRET }
}

/** The ONE guided flow needs the App (token mints) AND its OAuth client (the
 * user's token for discovery): without either, GitHub is "not configured". */
export function githubConnectConfigured(): boolean {
  return githubAppConfigured() && githubOAuthClient() !== null && Boolean(APP_SLUG)
}

// GitHub's install page for the App (new install, or "grant more repos"
// through the account picker). The App's Setup URL is a plain redirect back
// to `/integrations/github` — nothing is read off that redirect (GitHub's
// docs: `installation_id` on the setup redirect is not proof of anything);
// the page simply re-lists the user's installations live.
export function githubAppInstallUrl(): string | null {
  if (!APP_SLUG) return null
  return `https://github.com/apps/${APP_SLUG}/installations/new`
}

function privateKeyPem(): string {
  // Stored base64 so a multi-line PEM survives env vars / compose / .env.
  return Buffer.from(PRIVATE_KEY_B64!, `base64`).toString(`utf8`)
}

function b64url(buf: Buffer): string {
  return buf.toString(`base64url`)
}

// App JWT (RS256, iss = app id), valid ~9 min. `crypto.createPrivateKey` accepts
// GitHub's PKCS#1 (`BEGIN RSA PRIVATE KEY`) key directly.
function appJwt(): string {
  const now = Math.floor(Date.now() / 1000)
  const header = b64url(Buffer.from(JSON.stringify({ alg: `RS256`, typ: `JWT` })))
  const payload = b64url(
    Buffer.from(JSON.stringify({ iat: now - 60, exp: now + 9 * 60, iss: APP_ID }))
  )
  const signingInput = `${header}.${payload}`
  const sig = crypto.sign(
    `RSA-SHA256`,
    Buffer.from(signingInput),
    crypto.createPrivateKey(privateKeyPem())
  )
  return `${signingInput}.${b64url(sig)}`
}

// The GitHub REST header triple every call shares — `accept`, `user-agent`, and
// the pinned API version. Pass a token to add the `authorization: Bearer` header
// (App JWT or installation token, per call site).
export function githubApiHeaders(token?: string): Record<string, string> {
  const headers: Record<string, string> = {
    accept: `application/vnd.github+json`,
    "user-agent": `exponential`,
    "x-github-api-version": `2022-11-28`,
  }
  if (token) headers.authorization = `Bearer ${token}`
  return headers
}

async function ghApp(path: string, init?: GithubFetchInit): Promise<Response> {
  return githubFetch(`https://api.github.com${path}`, {
    ...init,
    headers: {
      ...githubApiHeaders(appJwt()),
      ...(init?.headers ?? {}),
    },
  })
}

// repo "owner/name" → installation id, or null if the App isn't installed there.
// Exported for the connect-path authorization check (the repo's installation
// must be one the caller is attributed to).
export async function installationIdForRepo(
  repo: string
): Promise<number | null> {
  const res = await ghApp(`/repos/${repo}/installation`)
  if (res.status === 404) return null
  if (!res.ok) {
    throw new Error(`GitHub installation lookup failed (${res.status}) for ${repo}`)
  }
  const data = (await res.json()) as { id: number }
  return data.id
}

// Minted-token cache (GitHub installation tokens last 1h). Keyed by
// installation + scope: repo-scoped tokens live under `${id}#owner/name`, the
// (server-internal-only) installation-wide token under `${id}` — a scoped
// token must never be served from, or poison, the wide slot.
const tokenCache = new Map<string, { token: string; expiresAt: number }>()

// #FEED-380: drop the cached repo-scoped tokens of `repo` ("owner/name"). A
// token keeps the permissions its installation had when it was minted: after
// a person accepts a new permission (Administration: write for runner
// tokens) the cached one still lacks it for up to 50 minutes.
export function forgetRepoInstallationTokens(repo: string): void {
  for (const key of tokenCache.keys()) {
    const scoped = key.slice(key.indexOf(`#`) + 1)
    if (key.includes(`#`) && scoped.split(/[?@]/)[0] === repo) tokenCache.delete(key)
  }
}

/** #EXP-2863: an installation permission set (`contents: 'write'`, …). */
export type AppPermissions = Record<string, `read` | `write`>

/** What one mint asks for: `permissions` = only these rights (none = the
 *  installation's full grant). */
export interface TokenScope {
  permissions?: AppPermissions
  /** GitHub's id of the repository: the token names it by id, so a name
   *  that moved to another repository never gets it. */
  repositoryId?: number
}

function permissionsKey(permissions?: AppPermissions): string {
  if (!permissions) return ``
  return `?${Object.keys(permissions)
    .sort()
    .map((key) => `${key}=${permissions[key]}`)
    .join(`&`)}`
}

/** The rights of `wanted` the installation `granted`, a `write` only where
 *  both say so. */
export function narrowPermissions(wanted: AppPermissions, granted: AppPermissions | null): AppPermissions {
  if (!granted) return { ...wanted }
  const narrowed: AppPermissions = {}
  for (const [key, level] of Object.entries(wanted)) {
    const has = granted[key]
    if (!has) continue
    narrowed[key] = level === `write` && has === `write` ? `write` : `read`
  }
  return narrowed
}

/** The repository rights a member's token may carry (`memberPermissions`),
 *  at most at this level: what a device's git and pull request work needs
 *  (runs and logs are read by the server). Checks and statuses are read
 *  only: a member never reports a check. Never actions, administration,
 *  secrets, environments, hooks or any organization right. */
export const MEMBER_PERMISSIONS: Readonly<Record<string, `read` | `write`>> = {
  checks: `read`,
  contents: `write`,
  issues: `write`,
  metadata: `read`,
  pull_requests: `write`,
  statuses: `read`,
  workflows: `write`,
}

/** The installation's grant, kept to `MEMBER_PERMISSIONS`. */
export function memberPermissions(granted: AppPermissions): AppPermissions {
  return narrowPermissions(MEMBER_PERMISSIONS, granted)
}

// Serve-from-cache margin against the REAL GitHub expiry. 10 minutes, not a
// token's-almost-dead 60s: the desktop embeds these tokens as ambient git
// credentials and schedules its refresh 8 min before the expiry we report
// (EXP-73) — the server must never hand out a token with less remaining life
// than that lead, or the client's refresh math can't converge.
const TOKEN_SERVE_MARGIN_MS = 10 * 60_000

// Mint an installation access token. When `repo` ("owner/name") is given the
// mint body pins `repositories: [<bare name>]` so the token reaches EXACTLY
// that repo — the invariant behind repositories.installationToken (a team
// member must never receive a token covering the rest of the installation;
// see the 2026-07-09 installation-id-leak incident). GitHub's `repositories`
// field takes bare repo names — the owner is implied by the installation.
// Omitting `repo` mints installation-wide: allowed ONLY for server-internal
// enumeration (listInstallationRepos); never hand that token to a client.
// #EXP-2863: `scope.permissions` narrows the rights (its own cache slot, so a
// narrow token never serves a wide request nor the other way round).
async function installationToken(
  installationId: number,
  repo?: string,
  scope: TokenScope = {}
): Promise<{ token: string; expiresAt: number }> {
  const cacheKey = `${repo ? `${installationId}#${repo}` : `${installationId}`}${permissionsKey(scope.permissions)}${scope.repositoryId ? `@${scope.repositoryId}` : ``}`
  const cached = tokenCache.get(cacheKey)
  if (cached && cached.expiresAt - TOKEN_SERVE_MARGIN_MS > Date.now()) {
    return cached
  }
  // An empty set would mean "everything" to nobody reading it: refused.
  if (scope.permissions && Object.keys(scope.permissions).length === 0) {
    throw new Error(`No rights to ask for${repo ? ` on ${repo}` : ``}`)
  }
  const body = {
    ...(scope.repositoryId ? { repository_ids: [scope.repositoryId] } : repo ? { repositories: [repo.split(`/`)[1] ?? repo] } : {}),
    ...(scope.permissions ? { permissions: scope.permissions } : {}),
  }
  const res = await ghApp(`/app/installations/${installationId}/access_tokens`, {
    method: `POST`,
    ...(Object.keys(body).length > 0
      ? {
          headers: { "content-type": `application/json` },
          body: JSON.stringify(body),
        }
      : {}),
  })
  if (!res.ok) {
    // FEED-74: GitHub's reason rides along (a 404 "Not Found" is an
    // uninstalled App, a 5xx carries GitHub's request id).
    throw new Error(
      `GitHub installation token failed (${res.status})${repo ? ` for ${repo}` : ``}: ${await githubErrorMessage(res)}`
    )
  }
  const data = (await res.json()) as { token: string; expires_at: string }
  const parsedExpiry = new Date(data.expires_at).getTime()
  const minted = {
    token: data.token,
    // Defensive: an unparseable expires_at would make every consumer treat
    // the token as spent (NaN fails all comparisons) — cache-bypass here AND
    // a re-mint storm from the desktop. Fall back to the nominal ~1h TTL.
    expiresAt: Number.isFinite(parsedExpiry)
      ? parsedExpiry
      : Date.now() + 55 * 60_000,
  }
  tokenCache.set(cacheKey, minted)
  // EXP-1609: the client keys its rate-limit budget per installation.
  registerGithubToken(minted.token, installationId)
  return minted
}

// A minted token plus the installation it came from — callers that gate on the
// installation (team link checks) or heal a drifted stored id need both.
// `expiresAt` is GitHub's REAL expiry (epoch ms) for the possibly-cache-served
// token — never a synthetic now+TTL (EXP-73: the desktop schedules its ambient
// git-credential refresh from this value).
export interface RepoInstallationToken {
  token: string
  installationId: number
  expiresAt: number
}

// The main entry: a short-lived, repo-scoped token that can clone/push/open PRs
// on `repo` ("owner/name"). Null when the App isn't configured or the repo
// can't be resolved to any installation the App can mint a token for. Scoping
// is enforced at MINT time (`repositories: [name]` in the token request body),
// so even the client-facing repositories.installationToken can only ever hand
// out a token confined to the requested repo — never the installation's whole
// selection.
//
// `fallbackInstallationId` is the installation persisted on the `repositories`
// row at connect time (`repositories.installation_id`, verified authoritative
// by `connectRepositoryInTx`). GitHub's per-repo installation endpoint
// (`GET /repos/{repo}/installation`) intermittently reports 404 "not installed"
// even when the App still covers the repo through a known installation — e.g.
// the App is installed on several accounts (org + user), or the repo's owner
// login differs from the account the visible install is attributed to. Observed
// in prod: team settings shows the repo connected, yet the desktop token
// mint 412s. When the live lookup misses we mint against the stored
// installation id and VERIFY the token can actually reach the repo. A repo
// genuinely dropped from the installation's selection now usually fails at the
// scoped MINT itself (GitHub 422 → the swallowed fallback throw → null → the
// caller's actionable "reconnect/re-grant" 412); the verify probe stays as
// defense-in-depth for any GitHub inconsistency between mint validation and
// repo access, distinguishing the flaky live-404 (repo still covered → token
// works) from a real removal.
export async function resolveRepoInstallationToken(
  repo: string,
  opts?: { fallbackInstallationId?: number | null; sameInstallation?: boolean }
): Promise<string | null> {
  const resolved = await resolveRepoInstallationTokenInfo(repo, opts)
  return resolved?.token ?? null
}

// Same resolution, but returns the installation id alongside the token.
// #EXP-2863: `permissions` narrows the token, given as a set or as a
// function of the installation the repo resolved to (its own grant);
// `sameInstallation` = only through the stored installation
// (`fallbackInstallationId`, when known): a name GitHub places under another
// installation gets no token.
export async function resolveRepoInstallationTokenInfo(
  repo: string,
  opts?: {
    fallbackInstallationId?: number | null
    permissions?: AppPermissions | ((installationId: number) => Promise<AppPermissions>)
    sameInstallation?: boolean
    /** GitHub's id of the repository, when known (`TokenScope`). */
    repositoryId?: number | null
  }
): Promise<RepoInstallationToken | null> {
  if (!githubAppConfigured()) return null
  const scopeFor = async (installationId: number): Promise<TokenScope> => {
    const wanted = opts?.permissions
    const permissions = typeof wanted === `function` ? await wanted(installationId) : wanted
    return {
      ...(permissions ? { permissions } : {}),
      ...(opts?.repositoryId ? { repositoryId: opts.repositoryId } : {}),
    }
  }
  const stored = opts?.fallbackInstallationId ?? null
  const resolveId = opts?.sameInstallation && stored != null
    ? async (name: string) => {
        const live = await installationIdForRepo(name)
        if (live != null && Number(live) !== Number(stored)) throw new OtherInstallation()
        return live
      }
    : installationIdForRepo
  try {
    return await resolveInstallationTokenWith(repo, stored, {
      resolveId,
      // Bind the repo here so EVERY minted token in this funnel is repo-scoped
      // — the pure resolver's injected-ops signature stays repo-agnostic.
      mintToken: async (installationId) => installationToken(installationId, repo, await scopeFor(installationId)),
      verifyRepo: verifyRepoAccessible,
    })
  } catch (err) {
    if (err instanceof OtherInstallation) return null
    throw err
  }
}

class OtherInstallation extends Error {}

// Pure resolution policy behind `resolveRepoInstallationToken`, with the GitHub
// round-trips injected so it stays unit-testable without a real App JWT.
// Prefers GitHub's authoritative per-repo installation lookup (handles
// transfers/renames/re-installs); falls back to a known installation id when
// that lookup 404s, then verifies the fallback token actually reaches the repo
// (the blind fallback used to mint tokens that couldn't clone after a repo was
// removed from the installation's selection). A throw on the LIVE path
// propagates (a transient GitHub error must not masquerade as "not installed");
// a throw on the FALLBACK mint is swallowed to null — that path is only reached
// after the live lookup already said "not installed", so a null (→ 412) is the
// correct outcome. A throw from the VERIFY probe returns the token anyway — a
// transient GitHub error must not fabricate "no access".
export async function resolveInstallationTokenWith(
  repo: string,
  fallbackInstallationId: number | null | undefined,
  ops: {
    resolveId: (repo: string) => Promise<number | null>
    mintToken: (
      installationId: number
    ) => Promise<{ token: string; expiresAt: number }>
    verifyRepo: (repo: string, token: string) => Promise<boolean>
  }
): Promise<RepoInstallationToken | null> {
  const liveId = await ops.resolveId(repo)
  if (liveId != null) {
    const minted = await ops.mintToken(liveId)
    return { ...minted, installationId: liveId }
  }
  if (fallbackInstallationId != null) {
    let minted: { token: string; expiresAt: number }
    try {
      minted = await ops.mintToken(fallbackInstallationId)
    } catch {
      return null
    }
    try {
      if (!(await ops.verifyRepo(repo, minted.token))) return null
    } catch {
      // Transient verify failure — hand out the token rather than invent a
      // "no access" the caller would surface as a reconnect demand.
    }
    return { ...minted, installationId: fallbackInstallationId }
  }
  return null
}

// Can this (installation) token actually reach the repo? 200 = yes; 404/403 =
// the repo is outside the token's installation selection. Used to verify the
// fallback mint above and exported for connect-time probes.
export async function verifyRepoAccessible(
  repo: string,
  token: string
): Promise<boolean> {
  const res = await githubFetch(`https://api.github.com/repos/${repo}`, {
    headers: githubApiHeaders(token),
  })
  if (res.ok) return true
  if (res.status === 404 || res.status === 403) return false
  throw new Error(`GitHub repo probe failed (${res.status}) for ${repo}`)
}

// GitHub's authoritative default branch and visibility for a repo
// ("owner/name"), or null if unknown (App not configured, not installed, repo
// gone). #FEED-322: the visibility rides along (the same GET already returns
// it) so the list heal keeps `repositories.private` in step with GitHub. Used to override a
// stale/misseeded `repositories.defaultBranch` at token-mint time so the
// launcher's `git worktree add … origin/<default>` can't fail on a wrong ref
// (e.g. a row seeded `main` for a `master` repo).
// NOTE: must authenticate with an **installation token**, not the App JWT —
// GitHub only accepts the JWT on app-management endpoints, so a JWT-authed
// `GET /repos/{repo}` always 401s and the heal silently no-ops.
export type LiveRepoMeta = {
  defaultBranch: string
  private: boolean
  /** #EXP-2863: the name GitHub answers with and its id (a renamed or
   *  transferred repository answers under its new name). */
  fullName?: string
  githubId?: number
}

/** `token`: the entry's own (already gated) token; else `installationId`:
 *  a token of that installation only (#EXP-2863). */
export async function resolveRepoDefaultBranch(
  repo: string,
  opts: { installationId?: number | null; githubId?: number | null; token?: string | null } = {}
): Promise<LiveRepoMeta | null> {
  if (!githubAppConfigured()) return null
  try {
    const token =
      opts.token ??
      (opts.installationId != null
        ? (
            await resolveRepoInstallationTokenInfo(repo, {
              fallbackInstallationId: opts.installationId,
              sameInstallation: true,
              ...(opts.githubId != null ? { repositoryId: opts.githubId } : {}),
            })
          )?.token
        : await resolveRepoInstallationToken(repo))
    if (!token) return null
    const res = await githubFetch(`https://api.github.com/repos/${repo}`, {
      headers: githubApiHeaders(token),
    })
    if (!res.ok) return null
    const data = (await res.json()) as {
      default_branch?: string
      private?: boolean
      full_name?: string
      id?: number
    }
    if (!data.default_branch) return null
    return {
      defaultBranch: data.default_branch,
      private: data.private === true,
      ...(typeof data.full_name === `string` ? { fullName: data.full_name } : {}),
      ...(typeof data.id === `number` ? { githubId: data.id } : {}),
    }
  } catch {
    return null
  }
}

// Prune-on-insert bound for the module-level TTL caches below. A read-side TTL
// check alone never frees anything, so keys that are only ever visited once
// (every coding run mints a fresh `exp/…` branch) would accumulate their
// payloads for the process lifetime. Call this BEFORE each insert: past-TTL
// entries go first, then — if a burst of still-fresh keys is over the cap — the
// oldest writes, since dropping an entry only costs one extra round-trip.
// Mirrors the widget rate-limiter's lazy `evictIfNeeded`.
export function evictStaleEntries<T extends { at: number }>(
  cache: Map<string, T>,
  opts: { now: number; ttlMs: number; maxEntries: number }
): void {
  if (cache.size < opts.maxEntries) return
  for (const [key, entry] of cache) {
    if (opts.now - entry.at >= opts.ttlMs) cache.delete(key)
  }
  // Map iteration is insertion order, and the writers below re-insert on
  // refresh (a plain `set` on an existing key keeps its original slot), so the
  // head is the oldest write.
  for (const key of cache.keys()) {
    if (cache.size < opts.maxEntries) break
    cache.delete(key)
  }
}

// A short in-process cache over `resolveRepoDefaultBranch`, keyed by repo. Fan-out
// callers (`repositories.list` heals every row on every read) must not hammer
// GitHub — a ~5 min TTL absorbs the churn while still healing shortly after an
// install/rename. Both hits and misses are cached so a repo the App can't reach
// doesn't cost a round-trip per list. `now` is injectable for tests. Mirrors the
// branch-diff cache's in-process-map style.
const DEFAULT_BRANCH_TTL_MS = 5 * 60_000
export const DEFAULT_BRANCH_CACHE_MAX = 500
const defaultBranchCache = new Map<string, { at: number; value: LiveRepoMeta | null }>()

// #FEED-322: a `repository` webhook (privatized, renamed…) drops the entry so
// the next list heal can't write the old visibility back from the cache.
export function forgetRepoDefaultBranch(repo: string): void {
  for (const key of [...defaultBranchCache.keys()]) {
    if (key.split(`@`)[0] === repo) defaultBranchCache.delete(key)
  }
}

/** Keyed by repo AND installation: an answer under one installation is
 *  never another's. */
export async function resolveRepoDefaultBranchCached(
  repo: string,
  opts: { installationId?: number | null; githubId?: number | null } = {},
  now: number = Date.now()
): Promise<LiveRepoMeta | null> {
  const key = `${repo}@${opts.installationId ?? ``}#${opts.githubId ?? ``}`
  const cached = defaultBranchCache.get(key)
  if (cached && now - cached.at < DEFAULT_BRANCH_TTL_MS) return cached.value
  const value = await resolveRepoDefaultBranch(repo, { installationId: opts.installationId ?? null, githubId: opts.githubId ?? null })
  evictStaleEntries(defaultBranchCache, {
    now,
    ttlMs: DEFAULT_BRANCH_TTL_MS,
    maxEntries: DEFAULT_BRANCH_CACHE_MAX,
  })
  defaultBranchCache.delete(key)
  defaultBranchCache.set(key, { at: now, value })
  return value
}

// #FEED-367: the name GitHub now gives a repo the team knows as `repo`
// ("owner/name"), when it was renamed or transferred; null = the same name,
// or unknown (no App, the installation gone, the repo deleted). A repo-scoped
// token cannot be minted for an old name, so this mints the installation's
// own token and lets GitHub's 301 from the old URL lead to the repo.
export async function resolveRenamedRepo(repo: string, installationId: number | null | undefined): Promise<string | null> {
  if (!githubAppConfigured() || installationId == null) return null
  try {
    const { token } = await installationToken(installationId)
    const res = await githubFetch(`https://api.github.com/repos/${repo}`, { headers: githubApiHeaders(token) })
    if (!res.ok) return null
    const data = (await res.json()) as { full_name?: string }
    const now = data.full_name
    return now && now.toLowerCase() !== repo.toLowerCase() ? now : null
  } catch {
    return null
  }
}

// Branch names of a repo ("owner/name"), for the default-branch picker
// (EXP-462). Paginated to a hard cap — a picker past a few hundred branches is
// noise, and the caller can always type-to-set via GitHub itself. `token` may
// be null for public repos (unauthenticated read, same degradation as
// listOpenPulls). Throws on a non-OK first page so the UI can show a real
// error instead of an empty menu.
export const REPO_BRANCHES_MAX_PAGES = 3
export async function listRepoBranches(
  repo: string,
  token: string | null
): Promise<string[]> {
  const perPage = 100
  const names: string[] = []
  for (let page = 1; page <= REPO_BRANCHES_MAX_PAGES; page++) {
    const res = await githubFetch(`https://api.github.com/repos/${repo}/branches?per_page=${perPage}&page=${page}`,
      { headers: githubApiHeaders(token ?? undefined) }
    )
    if (!res.ok) {
      throw new Error(`GitHub branch list failed (${res.status}) for ${repo}`)
    }
    const data = (await res.json()) as Array<{ name: string }>
    names.push(...data.map((b) => b.name))
    if (data.length < perPage) break
  }
  return names
}

// A changed file in a branch/PR diff reuses github-pr.ts's `PullFile` so every
// client renders one diff shape across the PR-diff and pushed-branch-no-PR tiers
// (§4.8). Re-exported for callers that reach for it via this module.
export type { PullFile }

// The `prFiles`-shaped result of a branch compare. `prNumber` is always null
// here (there is no PR yet — this is the "pushed, no PR" tier); it stays in the
// shape so clients can render it exactly like the PR-diff tier.
export interface BranchDiff {
  repo: string
  prNumber: number | null
  files: PullFile[]
}

// Injectable fetch surface — the real `fetch`, or a stub in unit tests.
export type CompareFetch = (
  url: string,
  init: { headers: Record<string, string> }
) => Promise<{ ok: boolean; status: number; json: () => Promise<unknown> }>

// GitHub's compare API is stable within a short window and the diff view polls
// (§4.8 freshness) — a ~60s per-branch cache absorbs the churn. Module-level so
// it survives across requests, keyed by `repo#base#branch` (the base ref is part
// of the compare identity — a default-branch change must not serve a stale diff).
// Only successful compares are cached; a 404 (branch not pushed) is never cached
// so a manual Refresh re-checks immediately once the branch lands. Mirrors the
// widget rate-limiter's in-process-map style, including its lazy eviction: an
// entry holds up to 100 files of full patch text and the key space grows with
// every branch ever compared, so inserts prune (see `evictStaleEntries`).
const BRANCH_DIFF_TTL_MS = 60_000
export const BRANCH_DIFF_CACHE_MAX = 200
const branchDiffCache = new Map<string, { at: number; value: BranchDiff }>()

/** `scope` = whose answer it is (the entry and its installation): one
 *  entry's diff is never another's. */
function branchDiffKey(scope: string, repo: string, base: string, branch: string): string {
  return `${scope}#${repo}#${base}#${branch}`
}

// Warm-cache peek: the fresh cached diff for `<base>...<branch>`, or null when
// there's no live entry. Callers use this to short-circuit BEFORE resolving a
// GitHub installation token (the token/installation lookups are uncached), so a
// cache hit costs zero GitHub round-trips.
export function peekBranchDiff(
  scope: string,
  repo: string,
  base: string,
  branch: string,
  now: number = Date.now()
): BranchDiff | null {
  const cached = branchDiffCache.get(branchDiffKey(scope, repo, base, branch))
  if (cached && now - cached.at < BRANCH_DIFF_TTL_MS) return cached.value
  return null
}

// Compare `<base>...<branch>` on GitHub and return the changed files in the
// shared diff shape. Returns null when the branch was never pushed (GitHub 404).
// The installation `token` covers private repos; a self-hoster `GITHUB_TOKEN`
// is the fallback only on a server without the App (`githubReadToken`). `now`/`fetchImpl` are injectable for tests.
export async function fetchBranchDiff(opts: {
  scope: string // the entry (see branchDiffKey)
  repo: string // "owner/name"
  base: string // default branch
  branch: string // e.g. "exp/EXP-42"
  token: string | null
  now?: number
  fetchImpl?: CompareFetch
}): Promise<BranchDiff | null> {
  const { scope, repo, base, branch, token } = opts
  const now = opts.now ?? Date.now()
  const doFetch = opts.fetchImpl ?? (githubFetch as unknown as CompareFetch)

  const cached = peekBranchDiff(scope, repo, base, branch, now)
  if (cached) return cached

  const headers = githubApiHeaders(githubReadToken(token))

  const url = `https://api.github.com/repos/${repo}/compare/${encodeURIComponent(base)}...${encodeURIComponent(branch)}?per_page=100`
  const res = await doFetch(url, { headers })
  if (res.status === 404) {
    // Branch not pushed (or gone) — never cache the miss so a manual Refresh
    // re-checks immediately once the branch is pushed.
    return null
  }
  if (!res.ok) {
    throw new Error(
      `GitHub compare failed (${res.status}) for ${repo} ${base}...${branch}`
    )
  }
  const data = (await res.json()) as {
    files?: Array<{
      filename: string
      previous_filename?: string
      status: string
      additions: number
      deletions: number
      patch?: string
    }>
  }
  const value: BranchDiff = {
    repo,
    prNumber: null,
    files: (data.files ?? []).map((f) => ({
      filename: f.filename,
      previous_filename: f.previous_filename,
      status: f.status,
      additions: f.additions,
      deletions: f.deletions,
      patch: f.patch,
    })),
  }
  const key = branchDiffKey(scope, repo, base, branch)
  evictStaleEntries(branchDiffCache, {
    now,
    ttlMs: BRANCH_DIFF_TTL_MS,
    maxEntries: BRANCH_DIFF_CACHE_MAX,
  })
  branchDiffCache.delete(key)
  branchDiffCache.set(key, { at: now, value })
  return value
}

export interface AppInstallation {
  id: number
  account: string
  accountType: string
}

// #EXP-2172 / #EXP-2863: the installation's granted permissions, cached
// 10 min (null = unknown; a failed read is not cached). The GitHub run rows
// say from it whether Re-run and Cancel can work (they need `actions:
// write`); member and device tokens are narrowed to it.
const permissionsCache = new Map<number, { at: number; value: AppPermissions }>()
export async function installationPermissions(installationId: number): Promise<AppPermissions | null> {
  const hit = permissionsCache.get(installationId)
  if (hit && Date.now() - hit.at < 10 * 60_000) return hit.value
  if (!githubAppConfigured()) return null
  try {
    const res = await ghApp(`/app/installations/${installationId}`)
    if (!res.ok) return null
    const data = (await res.json()) as { permissions?: Record<string, unknown> }
    const value: AppPermissions = {}
    for (const [key, level] of Object.entries(data.permissions ?? {})) {
      if (level === `read` || level === `write`) value[key] = level
    }
    permissionsCache.set(installationId, { at: Date.now(), value })
    return value
  } catch {
    return null
  }
}

/** #EXP-2172: the installation's Actions permission (null = none or unknown). */
export async function installationActionsAccess(installationId: number): Promise<`read` | `write` | null> {
  return (await installationPermissions(installationId))?.actions ?? null
}

/** #EXP-2172: an `installation` `new_permissions_accepted` delivery. */
export function forgetInstallationActionsAccess(installationId: number): void {
  permissionsCache.delete(installationId)
}

export interface InstallationRepo {
  fullName: string // "owner/name"
  private: boolean
  defaultBranch: string
  installationId: number
  /** GitHub's id of the repository. */
  githubId?: number
}

// One page of the repos an installation can access. Uses the **installation
// token** (not the App JWT) — a distinct auth from `ghApp`. Paginated so the
// caller (the repo picker) can lazy-load rather than fan out across huge orgs.
export async function listInstallationRepos(
  installationId: number,
  page = 1,
  perPage = 100
): Promise<{ repos: InstallationRepo[]; hasMore: boolean }> {
  if (!githubAppConfigured()) return { repos: [], hasMore: false }
  // Installation-WIDE token (no repo scope) — deliberate: this enumerates the
  // installation's whole selection, and the token never leaves the server
  // process.
  const { token } = await installationToken(installationId)
  const res = await githubFetch(`https://api.github.com/installation/repositories?per_page=${perPage}&page=${page}`,
    { headers: githubApiHeaders(token) }
  )
  if (!res.ok) {
    throw new Error(`GitHub repo list failed (${res.status})`)
  }
  const data = (await res.json()) as {
    total_count: number
    repositories: Array<{
      id?: number
      full_name: string
      private: boolean
      default_branch: string
    }>
  }
  return {
    repos: data.repositories.map((r) => ({
      fullName: r.full_name,
      private: r.private,
      defaultBranch: r.default_branch,
      installationId,
      ...(typeof r.id === `number` ? { githubId: r.id } : {}),
    })),
    hasMore: page * perPage < data.total_count,
  }
}

// Every page of an installation's accessible repos, up to `maxPages` (the repo
// picker wants the full set — the old single-page call silently hid repos past
// 100). `hasMore` is true only when the cap truncated a genuinely larger set.
export async function listAllInstallationRepos(
  installationId: number,
  opts?: { maxPages?: number }
): Promise<{ repos: InstallationRepo[]; hasMore: boolean }> {
  const maxPages = opts?.maxPages ?? 5
  const all: InstallationRepo[] = []
  for (let page = 1; page <= maxPages; page++) {
    const { repos, hasMore } = await listInstallationRepos(installationId, page)
    all.push(...repos)
    if (!hasMore) return { repos: all, hasMore: false }
  }
  return { repos: all, hasMore: true }
}

export interface UserInstallation extends AppInstallation {
  /** GitHub has the App suspended for this account: it lists no repos and
   * mints no tokens until unsuspended on GitHub (REV2-29). */
  suspended: boolean
}

// The installations the GitHub user can ACCESS — `GET /user/installations`
// with the user's stored token (SLOP-7: Better Auth's `github` account row).
// GitHub lists an installation here for anyone who can reach at least one of
// its repos, which is exactly the discovery surface the picker wants: the
// per-installation listing below then intersects with the user's own repo
// access, and `permissions.push` gates what may be connected.
export async function listUserInstallations(
  userToken: string,
  opts?: { maxPages?: number }
): Promise<UserInstallation[]> {
  const maxPages = opts?.maxPages ?? 10
  const all: UserInstallation[] = []
  for (let page = 1; page <= maxPages; page++) {
    const res = await githubFetch(`https://api.github.com/user/installations?per_page=100&page=${page}`,
      { headers: githubApiHeaders(userToken) }
    )
    if (!res.ok) {
      throw new GithubUserApiError(
        `GitHub user installations failed (${res.status})`,
        res.status
      )
    }
    const data = (await res.json()) as {
      total_count: number
      installations: Array<{
        id: number
        suspended_at?: string | null
        account: { login?: string; type?: string } | null
      }>
    }
    all.push(
      ...data.installations.map((i) => ({
        id: i.id,
        account: i.account?.login ?? ``,
        accountType: i.account?.type ?? ``,
        suspended: Boolean(i.suspended_at),
      }))
    )
    if (page * 100 >= data.total_count) break
  }
  return all
}

/** A GitHub call made with the USER's token that GitHub refused. A 401 means
 * the stored token is dead (revoked on GitHub, or the App's user tokens
 * expired without a refresh): the UI offers a reconnect, nothing else. */
export class GithubUserApiError extends Error {
  constructor(
    message: string,
    public readonly status: number
  ) {
    super(message)
  }
}

// The GitHub account behind the user's token (`GET /user` — always readable
// with a user-to-server token, no permission needed). Null on any failure
// rather than throwing: the status surfaces only need the login for a label.
export async function getAuthenticatedGithubUser(
  userToken: string
): Promise<{ id: number | null; login: string } | null> {
  try {
    const res = await githubFetch(`https://api.github.com/user`, {
      headers: githubApiHeaders(userToken),
    })
    if (!res.ok) return null
    const data = (await res.json()) as { id?: number; login?: string }
    if (!data.login) return null
    return {
      id: typeof data.id === `number` ? data.id : null,
      login: data.login,
    }
  } catch {
    return null
  }
}

// The repos of ONE installation as the GitHub USER can access them —
// `GET /user/installations/{id}/repositories` with the user's token. Unlike
// `listInstallationRepos` (installation token → the WHOLE installation
// selection), GitHub intersects this with the user's own repo access, and
// SLOP-7 keeps only rows the user can PUSH to (`permissions.push`): a
// read-only collaborator may see a repo on GitHub, but connecting it here
// would hand the team a clone/push token for it. Paginated and deduped like
// `listAllInstallationRepos`; `hasMore` is true only when the page cap
// truncated a genuinely larger set.
export async function listUserInstallationRepos(
  userToken: string,
  installationId: number,
  opts?: { maxPages?: number }
): Promise<{ repos: InstallationRepo[]; hasMore: boolean }> {
  const maxPages = opts?.maxPages ?? 5
  const seen = new Set<string>()
  const all: InstallationRepo[] = []
  for (let page = 1; page <= maxPages; page++) {
    const res = await githubFetch(`https://api.github.com/user/installations/${installationId}/repositories?per_page=100&page=${page}`,
      { headers: githubApiHeaders(userToken) }
    )
    if (!res.ok) {
      throw new GithubUserApiError(
        `GitHub user installation repos failed (${res.status})`,
        res.status
      )
    }
    const data = (await res.json()) as {
      total_count: number
      repositories: Array<{
        full_name: string
        private: boolean
        default_branch: string
        permissions?: { push?: boolean }
      }>
    }
    for (const r of data.repositories) {
      if (seen.has(r.full_name)) continue
      seen.add(r.full_name)
      if (r.permissions?.push !== true) continue
      all.push({
        fullName: r.full_name,
        private: r.private,
        defaultBranch: r.default_branch,
        installationId,
      })
    }
    if (page * 100 >= data.total_count) return { repos: all, hasMore: false }
  }
  return { repos: all, hasMore: true }
}

/** What the user's token says about ONE repo (`GET /repos/{owner}/{name}`):
 * null when GitHub answers 404 (no such repo, or the user cannot see it);
 * `push` is the connect gate. Throws on other failures so a transient error
 * never reads as "no access". */
export async function fetchUserRepoAccess(
  userToken: string,
  fullName: string
): Promise<{ push: boolean; private: boolean; defaultBranch: string; githubId: number | null; fullName: string | null } | null> {
  const res = await githubFetch(`https://api.github.com/repos/${fullName}`, {
    headers: githubApiHeaders(userToken),
  })
  if (res.status === 404) return null
  if (!res.ok) {
    throw new GithubUserApiError(
      `GitHub repo lookup failed (${res.status}) for ${fullName}`,
      res.status
    )
  }
  const data = (await res.json()) as {
    id?: number
    full_name?: string
    private?: boolean
    default_branch?: string
    permissions?: { push?: boolean }
  }
  return {
    push: data.permissions?.push === true,
    private: data.private === true,
    defaultBranch: data.default_branch ?? `main`,
    githubId: typeof data.id === `number` ? data.id : null,
    // GitHub answers a renamed or moved repository under its current name.
    fullName: typeof data.full_name === `string` ? data.full_name : null,
  }
}

// Where a user grants/revokes the repos of an installation — GitHub's
// installation settings page (per account type). This is the ONLY place repo
// selection can change; the claim flow never needs it.
export function installationManageUrl(inst: {
  installationId: number
  accountLogin: string | null
  accountType: string | null
}): string {
  if (inst.accountType === `Organization` && inst.accountLogin) {
    return `https://github.com/organizations/${inst.accountLogin}/settings/installations/${inst.installationId}`
  }
  return `https://github.com/settings/installations/${inst.installationId}`
}
