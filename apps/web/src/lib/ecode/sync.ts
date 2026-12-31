// #EXP-2176: GitHub sync of a hosted (`ecode`) repository, `repositories.sync`.
// Two honest modes, no two-way sync (plan §10.3):
//
// - MIRROR: Exponential is the source. EVERY ref change (a push, a branch
//   created or deleted, a landing, a restore) marks `changedAt` and queues
//   one `mirror` job (`ecode_job` op `mirror` on a team device: every branch
//   and tag, forced and pruned, `exp-train/*` and `exp/leftover-*` excluded;
//   #EXP-2534: `prune` false keeps the other side's own branches).
//   A burst coalesces into the one pending job; a change landing while it
//   runs queues the next one when it answers, done or failed; the watchdog (every minute)
//   re-queues what no device took, so a mirror is at most a minute behind.
// - IMPORT: a one-time copy of another remote into an EMPTY repository (op
//   `import`: fetched by the device, pushed into the bucket in batches under
//   the 2 GB upload cap).
//
// Credentials (#EXP-2863): a github.com remote this team CONNECTED gets a
// installation token with only the rights the job needs, checked
// each time one is issued
// (`syncCredentials`); any other remote the repository's sealed deploy token
// (`sync_token_ciphertext`,
// the eMCP vault), never the device's own git credentials. Without one only an
// import of a public repository runs (`remoteReach`). A job's token is
// stripped from its `device_commands` row once it answers.
//
// Every outcome lands in `sync` (`lastSyncedAt` | `lastError` + `failedAt`);
// a change of the settings and a NEW failure are events in the team stream
// (`repository.sync_changed`, `repository.sync_failed`).
import { TRPCError } from "@trpc/server"
import { and, eq, isNull, sql } from "drizzle-orm"
import { parseRemote } from "@exp/ecode"
import { db } from "@/db/connection"
import { deviceCommands, devices, repoRefs, repositories, type RepositorySync } from "@/db/schema"
import { resolveTeamAccess } from "@/lib/auth/access"
import { emitEventInTx } from "@/lib/events"
import { HEADS, listRefs } from "@/lib/ecode/git-store"
import { repoGithubId, repoInstallationId } from "@/lib/ecode/provider-config"
import { ECODE_JOB_KIND, noDeviceText, pendingMaintenance, pickJobDevice, queueMaintenance, type EcodeMaintenanceJob } from "@/lib/ecode/jobs"
import { redactUrlQueries } from "@/lib/ecode/redact-urls"
import { openSecret, sealSecret, syncTokenSlot } from "@/lib/emcp/vault"
import { TRAIN_REF_PREFIX } from "@/lib/merge-train/commit-checks"

export const SYNC_CHANGED_EVENT = `repository.sync_changed`
export const SYNC_FAILED_EVENT = `repository.sync_failed`
export type SyncMode = RepositorySync[`mode`]
type SyncOp = `mirror` | `import`
type Tx = Parameters<Parameters<typeof db[`transaction`]>[0]>[0]

/** A failed mirror is tried again after this pause (not every minute). */
export const SYNC_RETRY_MS = 10 * 60_000
/** A job pending this long is given up (its device never answered). */
export const SYNC_STALE_MS: Record<SyncOp, number> = { mirror: 60 * 60_000, import: 4 * 60 * 60_000 }
/** A device seen this recently still runs its pending job. */
const DEVICE_ONLINE_MS = 2 * 60_000
export const SYNC_ERROR_MAX = 500
export const SYNC_TOKEN_MAX = 4096

function fail(code: TRPCError[`code`], message: string): never {
  throw new TRPCError({ code, message })
}

/** A URL the settings accept: an https remote (remote.json `parse`). */
export function validSyncUrl(url: string): boolean {
  return parseRemote(url)?.scheme === `https`
}

/** Where a device parks a session's unpushed work (`exp/leftover-<id8>`,
 *  run_cleanup.rs `LEFTOVER_BRANCH_PREFIX`). */
const LEFTOVER_PREFIX = `exp/leftover-`

/** A ref the mirror carries (ecode `MIRROR_EXCLUDED`): branches and tags, never
 *  the merge train's `exp-train/*` nor (#EXP-2833) a device's `exp/leftover-*`,
 *  nor anything outside heads and tags, e.g. `refs/exp-wip/*`. */
export function isMirroredRef(ref: string): boolean {
  if (ref.startsWith(`refs/tags/`)) return true
  if (!ref.startsWith(HEADS)) return false
  const branch = ref.slice(HEADS.length)
  return !branch.startsWith(TRAIN_REF_PREFIX) && !branch.startsWith(LEFTOVER_PREFIX)
}

/** `user:token` or a bare token (username `x-access-token`, which GitHub,
 *  GitLab and Gitea accept for a personal or deploy token). */
export function splitSyncToken(plain: string): { username: string; token: string } {
  const at = plain.indexOf(`:`)
  if (at > 0 && at < plain.length - 1 && !/\s/.test(plain.slice(0, at))) return { username: plain.slice(0, at), token: plain.slice(at + 1) }
  return { username: `x-access-token`, token: plain }
}

/** The sync of a GitHub repository the team has not connected. */
export const SYNC_NOT_CONNECTED_MESSAGE = `Connect this GitHub repository to your team first (team settings → Repositories).`

/** A mirror to another host needs the remote's deploy token. */
export const SYNC_NEEDS_TOKEN_MESSAGE = `A mirror needs a deploy token for this remote.`

/** Connected, but GitHub gave the App no token for it. */
export const SYNC_NO_ACCESS_MESSAGE = `GitHub gave no access to this repository. Reconnect it in team settings → Repositories if this stays.`

/** An import without a credential of a repository not everybody can read. */
export const SYNC_NOT_PUBLIC_MESSAGE = `This repository is not public. Add a token to import it.`
export const SYNC_NOT_PUBLIC_GITHUB_MESSAGE = `This repository is not public. Connect it to your team first (team settings → Repositories).`

/** ... and of one that gave no answer to judge by. */
export const SYNC_UNREACHABLE_MESSAGE = `The server could not reach this repository to check that it is public. Add a token, or switch the sync off and on to try again.`
export const SYNC_UNREACHABLE_GITHUB_MESSAGE = `The server could not reach GitHub to check that this repository is public. To try again, switch the sync off and on.`

/** An import or a restore that the default branch's protection ended. */
export const SYNC_PROTECTED_MESSAGE = `Stopped: the default branch is protected now`

/** `owner/name` of a github.com URL, null = another host. */
function githubPath(url: string): string | null {
  const remote = parseRemote(url)
  return remote?.scheme === `https` && remote.host === `github.com` ? remote.path : null
}

/** #EXP-2863: the installations of the team's connections of a GitHub
 *  repository (live rows naming one; GitHub names are case-insensitive, so
 *  there may be several), none = not connected. */
export async function connectedInstallations(teamId: string, fullName: string): Promise<number[]> {
  return (await connections(teamId, fullName)).map((row) => row.installationId)
}

/** The team's live connections of a GitHub repository: installation and
 *  GitHub's id, where stored. */
async function connections(teamId: string, fullName: string): Promise<Array<{ installationId: number; githubId: number | null }>> {
  const rows = await db
    .select({ installationId: repoInstallationId(), githubId: repoGithubId() })
    .from(repositories)
    .where(
      and(
        eq(repositories.teamId, teamId),
        eq(repositories.provider, `github`),
        sql`lower(${repositories.fullName}) = ${fullName.toLowerCase()}`,
        isNull(repositories.archivedAt),
        isNull(repositories.inaccessibleAt),
        sql`${repoInstallationId()} is not null`
      )
    )
  return rows.map((row) => ({ installationId: Number(row.installationId), githubId: row.githubId == null ? null : Number(row.githubId) }))
}

/** #EXP-2863: what a sync's credentials are for. A device's push (mirror,
 *  the train's ref) or read (import) gets a token with only those rights;
 *  the server's own calls on the mirror (the train's workflow runs and
 *  checks) use the connection's token. */
export type SyncPurpose = `push` | `read` | `server`

/** The rights of a device's sync token, narrowed to what the installation
 *  granted. */
export const SYNC_PERMISSIONS = {
  push: { contents: `write`, workflows: `write`, metadata: `read` },
  read: { contents: `read`, metadata: `read` },
} as const satisfies Record<Exclude<SyncPurpose, `server`>, Record<string, `read` | `write`>>

/** #EXP-2863: the App's token for a sync's GitHub repository, through the
 *  installation the team connected it with. */
async function connectedToken(teamId: string, fullName: string, purpose: SyncPurpose): Promise<string | null> {
  const connected = await connections(teamId, fullName)
  if (connected.length === 0) return null
  const installations = connected.map((row) => row.installationId)
  // Bound by GitHub's id once the connection has one; connections that
  // disagree on it get no token.
  const githubIds = [...new Set(connected.flatMap((row) => (row.githubId == null ? [] : [row.githubId])))]
  if (githubIds.length > 1) return null
  const repositoryId = githubIds[0]
  const { installationPermissions, narrowPermissions, resolveRepoInstallationTokenInfo } = await import(`@/lib/integrations/github-app`)
  const scope =
    purpose === `server`
      ? repositoryId != null
        ? { repositoryId }
        : undefined
      : {
          permissions: async (installationId: number) =>
            narrowPermissions(SYNC_PERMISSIONS[purpose], await installationPermissions(installationId)),
          ...(repositoryId != null ? { repositoryId } : {}),
        }
  const resolved = await resolveRepoInstallationTokenInfo(fullName, scope).catch(() => null)
  return resolved && installations.includes(Number(resolved.installationId)) ? resolved.token : null
}

/** The other side's URL with the credentials a job (or the server, #EXP-2534)
 *  reaches it with, checked each time they are issued: a GitHub repository
 *  the sync's own team connected = an installation token for `purpose`,
 *  else the sealed deploy token, else none. */
export async function syncCredentials(
  repo: { id: string; teamId: string; syncTokenCiphertext: string | null },
  url: string,
  purpose: SyncPurpose
): Promise<{ url: string; username?: string; token?: string }> {
  const github = githubPath(url)
  const token = github ? await connectedToken(repo.teamId, github, purpose) : null
  if (token) return { url: `https://github.com/${github}.git`, username: `x-access-token`, token }
  const plain = repo.syncTokenCiphertext ? openSecret(repo.syncTokenCiphertext, syncTokenSlot(repo.id)) : null
  return plain ? { url, ...splitSyncToken(plain) } : { url }
}

/** Why a push to `url` cannot run (GitHub takes none without a credential):
 *  the team has to connect the repository, or leave a deploy token. */
export async function syncNotConnected(repo: { teamId: string; syncTokenCiphertext: string | null }, url: string): Promise<boolean> {
  const github = githubPath(url)
  return github !== null && !repo.syncTokenCiphertext && (await connectedInstallations(repo.teamId, github)).length === 0
}

/** What a push without a credential reports: another host needs a deploy
 *  token; GitHub: nothing connected, or connected and GitHub gave no token. */
export async function syncRefusal(repo: { teamId: string; syncTokenCiphertext: string | null }, url: string): Promise<string> {
  if (githubPath(url) === null) return SYNC_NEEDS_TOKEN_MESSAGE
  return (await syncNotConnected(repo, url)) ? SYNC_NOT_CONNECTED_MESSAGE : SYNC_NO_ACCESS_MESSAGE
}

/** A mirror to this URL pushes only with a deploy token (not github.com). */
export function mirrorNeedsDeployToken(url: string): boolean {
  return githubPath(url) === null
}

/** `host[:port]/path` of a remote (null = not a remote URL), the host in
 *  lower case and the path as written: a change of either is another
 *  repository. */
function remoteIdentity(url: string | null | undefined): string | null {
  const remote = url ? parseRemote(url.trim()) : null
  return remote ? `${remote.host}/${remote.path}` : null
}

/** The job of `op` against `url` with its credentials (module header). */
export async function syncJob(
  op: SyncOp,
  repo: { id: string; teamId: string; syncTokenCiphertext: string | null; sync?: RepositorySync },
  url: string
): Promise<EcodeMaintenanceJob> {
  const credentials = await syncCredentials(repo, url, op === `mirror` ? `push` : `read`)
  // #EXP-2534: only a mirror prunes, and only unless switched off.
  if (op === `mirror` && repo.sync?.prune === false) return { op, ...credentials, prune: false }
  return { op, ...credentials }
}

interface SyncRow {
  id: string
  teamId: string
  sync: RepositorySync
  syncTokenCiphertext: string | null
}

const syncColumns = {
  id: repositories.id,
  teamId: repositories.teamId,
  sync: repositories.sync,
  syncTokenCiphertext: repositories.syncTokenCiphertext,
}

/** Queues the repository's sync job (one pending per repo and op). */
async function queueSync(row: SyncRow, op: SyncOp): Promise<string | null> {
  const url = row.sync.url?.trim()
  if (!url || row.sync.mode !== op) return null
  const pending = await pendingMaintenance(row.id, op)
  if (pending) return pending
  const job = await syncJob(op, row, url)
  // A mirror pushes only with a credential; an import without one is of a
  // public repository.
  if (job.op === `mirror` && !job.token) {
    await failSync(row, await syncRefusal(row, url))
    return null
  }
  if (job.op === `import` && !job.token && !(await publicImport(row, url))) return null
  const queued = await queueMaintenance(row, job)
  // A stored token waits for an owner's device: say so while others are there.
  if (!queued && row.syncTokenCiphertext && (await pickJobDevice(row.teamId))) await failSync(row, await noDeviceText(row))
  return queued
}

const settingsKey = (row: Pick<SyncRow, `sync` | `syncTokenCiphertext`>) => JSON.stringify([row.sync.mode, row.sync.url ?? null, row.syncTokenCiphertext])

/** What an import runs under now: the repository's sync settings, and since
 *  when its default branch is protected (null = it is not). */
async function importTerms(repositoryId: string): Promise<{ settings: string; protectedSince: string | null } | null> {
  const [row] = await db
    .select({ ...syncColumns, ciConfig: repositories.ciConfig })
    .from(repositories)
    .where(eq(repositories.id, repositoryId))
    .limit(1)
  if (!row) return null
  return {
    settings: settingsKey(row),
    protectedSince: (row.ciConfig?.protectedDefaultBranch && row.ciConfig.protectedSince) || null,
  }
}

/** #EXP-2863: whether the import of `url` may run without a credential, its
 *  refusal into the status. The remote takes its time to answer: settings
 *  changed meanwhile win, and a default branch protected meanwhile stops
 *  the import like one already queued (`withdrawRefJobsInTx`). */
async function publicImport(row: SyncRow, url: string): Promise<boolean> {
  const before = await importTerms(row.id)
  const { remoteReach } = await import(`@/lib/ecode/public-remote`)
  const reach = await remoteReach(url)
  const after = await importTerms(row.id)
  if (!after || after.settings !== settingsKey(row)) return false
  if (after.protectedSince && after.protectedSince !== before?.protectedSince) {
    await failSync(row, SYNC_PROTECTED_MESSAGE)
    return false
  }
  if (reach === `public`) return true
  const unreachable = githubPath(url) === null ? SYNC_UNREACHABLE_MESSAGE : SYNC_UNREACHABLE_GITHUB_MESSAGE
  await failSync(row, reach === `unreachable` ? unreachable : await notPublicMessage(row, url))
  return false
}

/** Why a repository that is not public cannot be imported as it is. */
async function notPublicMessage(row: SyncRow, url: string): Promise<string> {
  if (githubPath(url) === null) return SYNC_NOT_PUBLIC_MESSAGE
  return (await syncNotConnected(row, url)) ? SYNC_NOT_PUBLIC_GITHUB_MESSAGE : SYNC_NO_ACCESS_MESSAGE
}

/** A sync that cannot start: its failure into the status (a new one is an
 *  event); the watchdog tries again. Settings changed meanwhile win. */
async function failSync(row: SyncRow, error: string): Promise<void> {
  await db.transaction(async (tx) => {
    const [current] = await tx.select(syncColumns).from(repositories).where(eq(repositories.id, row.id)).for(`update`).limit(1)
    if (!current || current.sync.mode !== row.sync.mode || current.sync.url !== row.sync.url) return
    await tx
      .update(repositories)
      .set({ sync: { ...current.sync, lastError: error, failedAt: new Date().toISOString() } })
      .where(eq(repositories.id, row.id))
    if (current.sync.lastError !== error) await emitSyncFailed(tx, current, error)
  })
}

async function emitSyncFailed(tx: Tx, row: SyncRow, error: string | null): Promise<void> {
  await emitEventInTx(tx, {
    teamId: row.teamId,
    name: SYNC_FAILED_EVENT,
    payload: { repositoryId: row.id, mode: row.sync.mode, url: row.sync.url ?? null, error },
    emittedBy: { server: true },
  })
}

/** Every ref change of a hosted repo comes here (pushes, CAS moves, a
 *  restore): a mirror marks `changedAt` and queues its push. Best effort. */
export async function noteRefChange(repositoryId: string, refs: readonly string[] | `all`): Promise<void> {
  if (refs !== `all` && !refs.some(isMirroredRef)) return
  const [row] = await db
    .update(repositories)
    // The database's clock, like the job row's `created_at` it is compared with.
    .set({ sync: sql`jsonb_set(${repositories.sync}, '{changedAt}', to_jsonb(to_char(clock_timestamp() at time zone 'utc', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')))` })
    .where(and(eq(repositories.id, repositoryId), sql`${repositories.sync}->>'mode' = 'mirror'`))
    .returning(syncColumns)
  if (row) await queueSync(row, `mirror`)
}

/** Fire and forget: `noteRefChange` off the caller's path. */
export function noteRefChangeLater(repositoryId: string, refs: readonly string[] | `all`): void {
  void noteRefChange(repositoryId, refs).catch((err: unknown) => console.error(`[ecode] queuing the mirror of ${repositoryId} failed`, err))
}

type CommandPayload = Record<string, string | number | boolean>

/** A job row's payload without its credentials (the token never outlives the job). */
function strippedPayload(payload: Record<string, unknown>): CommandPayload {
  const kept: CommandPayload = {}
  for (const [key, value] of Object.entries(payload)) {
    if (key !== `token` && (typeof value === `string` || typeof value === `number` || typeof value === `boolean`)) kept[key] = value
  }
  try {
    const args = JSON.parse(String(payload.args ?? `{}`)) as Record<string, unknown>
    delete args.token
    delete args.username
    kept.args = JSON.stringify(args)
  } catch {
    kept.args = `{}`
  }
  return kept
}

/** The message of a failed job's answer (redacted, capped). */
export function syncErrorMessage(result: string | null): string {
  const text = redactUrlQueries(result) ?? ``
  let message = text
  try {
    const parsed = JSON.parse(text) as { message?: unknown }
    if (typeof parsed.message === `string`) message = parsed.message
  } catch {
    // A plain text answer (`timed out`, an old daemon).
  }
  message = message.trim() || `The sync failed`
  return message.length > SYNC_ERROR_MAX ? `${message.slice(0, SYNC_ERROR_MAX - 1)}…` : message
}

export interface SyncCommand {
  id: string
  kind: string
  status: string
  result: string | null
  payload: Record<string, unknown>
  createdAt: Date
}

/** A sync job answered (`devices.completeCommand`) or was given up (the
 *  watchdog): its outcome into `sync`, a new failure as an event, the next
 *  mirror when refs moved meanwhile. Other commands are ignored. */
export async function recordSyncOutcome(command: SyncCommand, now = new Date()): Promise<void> {
  const op = command.payload.op
  if (command.kind !== ECODE_JOB_KIND || (op !== `mirror` && op !== `import`)) return
  const repositoryId = String(command.payload.repositoryId ?? ``)
  await db.update(deviceCommands).set({ payload: strippedPayload(command.payload) }).where(eq(deviceCommands.id, command.id))
  const ok = command.status === `done`
  const error = ok ? null : syncErrorMessage(command.result)
  const at = now.toISOString()
  const head = ok && op === `import` ? importedHead(command.result) : null
  const row = await db.transaction(async (tx) => {
    const [current] = await tx.select(syncColumns).from(repositories).where(eq(repositories.id, repositoryId)).for(`update`).limit(1)
    // The settings changed since the job was queued: its outcome is stale.
    if (!current || current.sync.mode !== op) return null
    const { next, requeue } = syncAfterOutcome(current.sync, { op, ok, error, queuedAt: command.createdAt.toISOString(), at })
    // The branch it names is one the import brought.
    const [arrived] = head
      ? await tx
          .select({ ref: repoRefs.ref })
          .from(repoRefs)
          .where(and(eq(repoRefs.repositoryId, repositoryId), eq(repoRefs.ref, `refs/heads/${head}`)))
          .limit(1)
      : []
    await tx
      .update(repositories)
      .set({ sync: next, ...(head && arrived ? { defaultBranch: head, defaultBranchOverride: null } : {}) })
      .where(eq(repositories.id, repositoryId))
    if (!ok && current.sync.lastError !== error) await emitSyncFailed(tx, current, error)
    return requeue ? { ...current, sync: next } : null
  })
  if (row) await queueSync(row, `mirror`)
}

/** A sync job's outcome on `sync`, and whether the next mirror is queued
 *  now. A mirror carried every change made before it was queued; one made
 *  while it ran goes in the next job at once, also after a FAILED run
 *  (#FEED-402: a push landing during a run that one rejected tag failed waited
 *  out the retry pause; that run never tried it). A failure that missed no
 *  change waits for the watchdog's `SYNC_RETRY_MS`. */
export function syncAfterOutcome(
  sync: RepositorySync,
  outcome: { op: SyncOp; ok: boolean; error: string | null; queuedAt: string; at: string }
): { next: RepositorySync; requeue: boolean } {
  const { op, ok, error, queuedAt, at } = outcome
  const next: RepositorySync = ok
    ? { ...sync, lastSyncedAt: at, lastError: null, failedAt: null }
    : { ...sync, lastError: error, failedAt: at }
  if (op !== `mirror`) return { next, requeue: false }
  const missed = (next.changedAt ?? ``) > queuedAt
  if (ok && !missed) next.changedAt = null
  return { next, requeue: missed }
}

/** The imported remote's default branch (the job's `head`), when the
 *  import brought it. */
function importedHead(result: string | null): string | null {
  try {
    const head = (JSON.parse(result ?? ``) as { result?: { head?: unknown } }).result?.head
    return typeof head === `string` && /^[A-Za-z0-9._/-]{1,255}$/.test(head) ? head : null
  } catch {
    return null
  }
}

/** Withdraws the pending sync jobs of a repo (its settings changed). */
async function withdrawPending(repositoryId: string): Promise<void> {
  const rows = await db
    .update(deviceCommands)
    .set({ status: `failed`, result: `superseded`, completedAt: new Date() })
    .where(
      and(
        eq(deviceCommands.kind, ECODE_JOB_KIND),
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload}->>'repositoryId' = ${repositoryId}`,
        sql`${deviceCommands.payload}->>'op' in ('mirror', 'import')`
      )
    )
    .returning({ id: deviceCommands.id, payload: deviceCommands.payload })
  for (const row of rows) {
    await db
      .update(deviceCommands)
      .set({ payload: strippedPayload(row.payload as Record<string, unknown>) })
      .where(eq(deviceCommands.id, row.id))
  }
}

/** #EXP-2860: an import or a restore that has not finished ends, its job's
 *  token with it. Call what it returns once `tx` committed: an import's
 *  failure is the sync's outcome. */
export async function withdrawRefJobsInTx(tx: Tx, repositoryId: string): Promise<() => Promise<void>> {
  const rows = await tx
    .update(deviceCommands)
    .set({ status: `failed`, result: SYNC_PROTECTED_MESSAGE, completedAt: new Date() })
    .where(
      and(
        eq(deviceCommands.kind, ECODE_JOB_KIND),
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload}->>'repositoryId' = ${repositoryId}`,
        sql`${deviceCommands.payload}->>'op' in ('import', 'restore')`
      )
    )
    .returning({
      id: deviceCommands.id,
      kind: deviceCommands.kind,
      status: deviceCommands.status,
      result: deviceCommands.result,
      payload: deviceCommands.payload,
      createdAt: deviceCommands.createdAt,
    })
  return async () => {
    for (const row of rows) {
      const payload = row.payload as Record<string, unknown>
      if (payload.op === `import`) await recordSyncOutcome({ ...row, payload })
    }
  }
}

/** What the repository's Settings tab shows (never the token). */
export function syncView(row: { sync: RepositorySync; syncTokenCiphertext: string | null }) {
  return {
    mode: row.sync.mode,
    url: row.sync.url ?? null,
    lastSyncedAt: row.sync.lastSyncedAt ?? null,
    lastError: row.sync.lastError ?? null,
    hasToken: Boolean(row.syncTokenCiphertext),
    prune: row.sync.prune !== false,
  }
}

export interface SetSyncInput {
  repositoryId: string
  mode: SyncMode
  url?: string | null
  /** The deploy token: undefined keeps it, null or `` clears it. */
  token?: string | null
  /** #EXP-2534: a mirror deletes the other side's own branches (default
   *  true); undefined keeps the setting. */
  prune?: boolean
}

/** Owner: the repository's sync (#EXP-2176 `setSync`). `mirror` pushes
 *  everything at once; `import` copies `url` into the EMPTY repository;
 *  `none` stops (the URL stays). */
export async function setRepositorySync(userId: string, input: SetSyncInput) {
  const [repo] = await db
    .select({ ...syncColumns, provider: repositories.provider, fullName: repositories.fullName })
    .from(repositories)
    .where(eq(repositories.id, input.repositoryId))
    .limit(1)
  if (!repo) fail(`NOT_FOUND`, `Repository not found`)
  if (repo.provider !== `ecode`) fail(`PRECONDITION_FAILED`, `This is not an Exponential repository`)
  await resolveTeamAccess(userId, repo.teamId, `mutate_resources`, { roles: [`owner`] })
  const url = (input.url === undefined ? repo.sync.url : input.url)?.trim() || null
  if (input.mode !== `none` && !url) fail(`BAD_REQUEST`, `A sync needs the other repository's URL`)
  if (url && !validSyncUrl(url)) fail(`BAD_REQUEST`, `The URL must be an https git URL`)
  if (input.token && input.token.length > SYNC_TOKEN_MAX) fail(`BAD_REQUEST`, `The token is too long`)
  if (input.mode === `import` && Object.keys(await listRefs(repo.id)).length > 0) {
    fail(`PRECONDITION_FAILED`, `Only an empty repository can import`)
  }
  // The stored deploy token belongs to the remote it was given for: another
  // host or path drops it unless a new one comes along.
  const otherRemote = remoteIdentity(url) !== remoteIdentity(repo.sync.url)
  const keptToken = otherRemote ? null : repo.syncTokenCiphertext
  const sealedToken = input.token === undefined ? keptToken : input.token || null
  if (input.mode === `mirror`) {
    if (githubPath(url!) === null && !sealedToken) fail(`PRECONDITION_FAILED`, SYNC_NEEDS_TOKEN_MESSAGE)
    if (await syncNotConnected({ teamId: repo.teamId, syncTokenCiphertext: sealedToken }, url!)) fail(`PRECONDITION_FAILED`, SYNC_NOT_CONNECTED_MESSAGE)
  }
  const now = new Date().toISOString()
  const same = repo.sync.mode === input.mode && (repo.sync.url ?? null) === url
  const prune = input.prune ?? repo.sync.prune !== false
  const sync: RepositorySync = {
    mode: input.mode,
    url,
    lastSyncedAt: same ? (repo.sync.lastSyncedAt ?? null) : null,
    lastError: null,
    failedAt: null,
    changedAt: input.mode === `mirror` ? now : null,
    ...(prune ? {} : { prune: false }),
  }
  const token = input.token === undefined ? keptToken : input.token ? sealSecret(input.token.trim(), syncTokenSlot(repo.id)) : null
  await withdrawPending(repo.id)
  const [row] = await db.transaction(async (tx) => {
    const updated = await tx
      .update(repositories)
      .set({ sync, syncTokenCiphertext: token })
      .where(eq(repositories.id, repo.id))
      .returning(syncColumns)
    await emitEventInTx(tx, {
      teamId: repo.teamId,
      name: SYNC_CHANGED_EVENT,
      payload: { repositoryId: repo.id, mode: input.mode, url, prune },
      emittedBy: { userId },
    })
    return updated
  })
  if (input.mode === `none`) return syncView(row!)
  await queueSync(row!, input.mode)
  // A sync that could not start says so in the answer.
  const [current] = await db.select(syncColumns).from(repositories).where(eq(repositories.id, repo.id)).limit(1)
  return syncView(current ?? row!)
}

/** The watchdog's minute: jobs whose device went away are withdrawn, jobs
 *  pending past their limit fail, and every mirror with changes no job
 *  carries is queued (a failed one after `SYNC_RETRY_MS`). The queued count. */
export async function sweepSync(now = new Date()): Promise<number> {
  const pending = await db
    .select({
      id: deviceCommands.id,
      kind: deviceCommands.kind,
      status: deviceCommands.status,
      result: deviceCommands.result,
      payload: deviceCommands.payload,
      createdAt: deviceCommands.createdAt,
      lastSeenAt: devices.lastSeenAt,
    })
    .from(deviceCommands)
    .innerJoin(devices, eq(devices.id, deviceCommands.deviceRowId))
    .where(
      and(
        eq(deviceCommands.kind, ECODE_JOB_KIND),
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload}->>'op' in ('mirror', 'import')`
      )
    )
    .limit(500)
  for (const job of pending) {
    const op = (job.payload as { op?: SyncOp }).op ?? `mirror`
    const stale = now.getTime() - job.createdAt.getTime() > SYNC_STALE_MS[op]
    const offline = !job.lastSeenAt || now.getTime() - job.lastSeenAt.getTime() > DEVICE_ONLINE_MS
    if (!stale && !offline) continue
    const result = stale ? `No device finished the ${op} in time` : `withdrawn: the device went offline`
    const [given] = await db
      .update(deviceCommands)
      .set({ status: `failed`, result, completedAt: now })
      .where(and(eq(deviceCommands.id, job.id), eq(deviceCommands.status, `pending`)))
      .returning({ id: deviceCommands.id })
    if (!given) continue
    const command = { ...job, status: `failed`, result, payload: job.payload as Record<string, unknown> }
    // Offline: withdrawn quietly (re-queued below on another device).
    if (stale) await recordSyncOutcome(command, now)
    else await db.update(deviceCommands).set({ payload: strippedPayload(command.payload) }).where(eq(deviceCommands.id, job.id))
  }
  const retryBefore = new Date(now.getTime() - SYNC_RETRY_MS).toISOString()
  const behind = await db
    .select(syncColumns)
    .from(repositories)
    .where(
      and(
        eq(repositories.provider, `ecode`),
        sql`${repositories.archivedAt} is null`,
        sql`${repositories.sync}->>'mode' = 'mirror'`,
        sql`coalesce(${repositories.sync}->>'changedAt', '') <> ''`,
        sql`coalesce(${repositories.sync}->>'failedAt', '') < ${retryBefore}`
      )
    )
    .limit(200)
  let queued = 0
  for (const row of behind) {
    if (await queueSync(row, `mirror`).catch(() => null)) queued += 1
  }
  return queued
}
