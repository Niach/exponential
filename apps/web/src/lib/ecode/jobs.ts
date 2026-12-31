// #EXP-1616: eCode's git jobs run on a TEAM DEVICE, never here. A job is a
// `device_commands` row of kind `ecode_job` (+ the relay nudge); the daemon
// (`crates/cli` `ecode_jobs.rs`) runs it with `ecode::LocalRepo` on a cached
// clone of the repo it fetches from the bucket, and completes the row with a
// JSON answer (`{ok, result}` or `{ok: false, reason, message}`). Jobs only
// write OBJECTS (a pack: the squash commit, a rebase); every ref move stays
// the server's CAS.
//
// Which device: an online one that advertises the `ecode-jobs` cap AND whose
// owner picked the team for its runner (#EXP-2305 `runner_team_ids`, the
// same pick as our CI): one shared with the team first, then any other. #EXP-2170: every daemon advertises the cap, so
// without the opt-in a member's daemon set up for something else (another
// team's machine, a lab box) got the team's code and a job token. The
// payload carries a short-lived JOB token (`repo-token.ts`, scope `job`) for
// `/api/ecode/git/*`: the device needs no other credential. #EXP-2304: the
// daemon and the desktop app run jobs through the same runner crate
// (`ci-runner` `ecode_jobs.rs`), in a child capped like a CI step, so the
// payload also carries the runner's limits (`memoryMaxMb`, `pauseWhenBusy`:
// the heavy jobs wait while a game runs).
import { and, arrayContains, desc, eq, gt, inArray, isNull, sql } from "drizzle-orm"
import type { ForgeReason } from "@exp/ecode"
import { RUNNER_DEFAULTS } from "@exp/domain-contract/ci-run"
import { db } from "@/db/connection"
import { deviceCommands, devices } from "@/db/schema"
import { ForgeError, type ForgeRepo } from "@/lib/ecode/forge"
import type { EcodeJob, EcodeJobOutcome } from "@/lib/ecode/forge-ecode"
import { mintRepoToken } from "@/lib/ecode/repo-token"
import { redactUrlQueries } from "@/lib/ecode/redact-urls"
import { ownersDevice, ownersOnly } from "@/lib/ci/owner-devices"
import { servesTeam } from "@/lib/ci/serves-team"

export const ECODE_JOB_KIND = `ecode_job`
export const ECODE_JOBS_CAP = `ecode-jobs`
/** A device seen this recently is online enough to run a job. */
const ONLINE_MS = 2 * 60_000

/** The maintenance jobs (fire-and-forget: nobody waits for them). */
export type EcodeMaintenanceJob =
  | { op: `backup` }
  // #EXP-2534: `prune` false keeps the other side's own branches.
  | { op: `mirror`; url: string; username?: string; token?: string; prune?: boolean }
  // #EXP-2176: a one-time copy of another remote into this (empty) repo.
  | { op: `import`; url: string; username?: string; token?: string }
  | { op: `repack` }
  | { op: `restore`; bundle: string }

/** How long a caller waits for each job's answer. */
const WAIT_MS: Record<EcodeJob[`op`], number> = {
  mergeability: 60_000,
  squash: 120_000,
  merge: 120_000,
  files: 60_000,
  rebase_onto: 120_000,
  is_ancestor: 60_000,
  nearest_ancestor: 60_000,
  read_file: 60_000,
  list_dir: 60_000,
  // #EXP-1617: a whole batch, the repo's setup + resolver commands included.
  compose: 30 * 60_000,
  // #EXP-2534: one ref to the GitHub mirror (mostly objects it has).
  push_train: 10 * 60_000,
}

/** #EXP-2176: the job token of the jobs that move a whole repository
 *  (an import of a GB, a first mirror push, a repack) outlives the default
 *  20 min. */
const LONG_JOB_TTL_MS = { import: 4 * 60 * 60_000, mirror: 60 * 60_000, repack: 60 * 60_000 } as const

export interface JobDevice {
  rowId: string
  deviceId: string
  ownerId: string
  /** The runner settings (its limits ride the payload); absent = defaults. */
  runner?: { memoryMaxMb?: number; pauseWhenBusy?: boolean } | null
}

/** The device that runs the team's jobs now, null = none online. With
 *  `repositoryId`, one of `ownersOnly` takes an owner's device only
 *  (#EXP-2866). */
export async function pickJobDevice(teamId: string, now = new Date(), repositoryId?: string): Promise<JobDevice | null> {
  const owners = repositoryId !== undefined && (await ownersOnly(repositoryId))
  const [row] = await db
    .select({ rowId: devices.id, deviceId: devices.deviceId, ownerId: devices.userId, runner: devices.runner })
    .from(devices)
    .where(
      and(
        servesTeam(teamId),
        owners ? ownersDevice(teamId) : undefined,
        isNull(devices.spaceHostId),
        gt(devices.lastSeenAt, new Date(now.getTime() - ONLINE_MS)),
        sql`${devices.caps} @> ${JSON.stringify([ECODE_JOBS_CAP])}::jsonb`
      )
    )
    .orderBy(desc(sql`coalesce(${arrayContains(devices.sharedTeamIds, [teamId])}, false)`), desc(devices.lastSeenAt))
    .limit(1)
  return row ?? null
}

/** Why `pickJobDevice` found none, the start of a sentence. */
export async function noDeviceText(repo: { id: string; teamId: string }): Promise<string> {
  return (await pickJobDevice(repo.teamId)) ? `No CI runner of a team owner is online` : `No CI runner of the team is online`
}

/** #EXP-2304: the runner limits an `ecode_job` carries (as a `ci_job`'s). */
export function jobLimits(runner: JobDevice[`runner`]): { memoryMaxMb: number; pauseWhenBusy: boolean } {
  return {
    memoryMaxMb: runner?.memoryMaxMb ?? RUNNER_DEFAULTS.memoryMaxMb,
    pauseWhenBusy: runner?.pauseWhenBusy ?? RUNNER_DEFAULTS.pauseWhenBusy,
  }
}

/** Queues one job on `device` (+ the nudge); returns the command id. */
export async function queueJob(
  repo: { id: string; teamId: string },
  device: JobDevice,
  job: EcodeJob | EcodeMaintenanceJob
): Promise<string> {
  const ttlMs = LONG_JOB_TTL_MS[job.op as keyof typeof LONG_JOB_TTL_MS]
  // #EXP-2860: the token names its command and op (checked per call).
  const commandId = crypto.randomUUID()
  const { token } = mintRepoToken({ repositoryId: repo.id, userId: device.ownerId, scope: `job`, job: { commandId, op: job.op }, ...(ttlMs ? { ttlMs } : {}) })
  const [command] = await db
    .insert(deviceCommands)
    .values({
      id: commandId,
      deviceRowId: device.rowId,
      userId: device.ownerId,
      kind: ECODE_JOB_KIND,
      payload: { repositoryId: repo.id, op: job.op, args: JSON.stringify(job), token, ...jobLimits(device.runner) },
    })
    .returning({ id: deviceCommands.id })
  // #EXP-2866: the rule may have come since the device was picked
  // (`ownersOnly` waits for a switch in flight, which did not see this row).
  if (await ownersOnly(repo.id)) await withdrawOthersJobs(repo)
  const { nudgeDevice } = await import(`@/lib/trpc/devices`)
  nudgeDevice(device.ownerId, device.deviceId)
  return command!.id
}

/** Parses a device's answer (the completed row's `result`). */
export function parseJobAnswer<K extends EcodeJob[`op`]>(status: string, raw: string | null): EcodeJobOutcome<K> {
  // #EXP-2191: a device's text never brings a presigned URL's query along.
  const result = redactUrlQueries(raw)
  try {
    const parsed = JSON.parse(result ?? ``) as { ok?: boolean; result?: unknown; reason?: ForgeReason; message?: string }
    if (status === `done` && parsed.ok === true) return { ok: true, result: parsed.result as never }
    if (parsed.ok === false && parsed.reason) return { ok: false, reason: parsed.reason, message: parsed.message ?? parsed.reason }
  } catch {
    // A failure without a JSON answer (a crash, an old daemon).
  }
  throw new ForgeError(502, `The device's eCode job failed: ${result ?? status}`)
}

/** One job, awaited: the device's answer, or ForgeError 503 (no device / no
 *  answer in time; the row is withdrawn so a late device skips it). */
export async function runJob<K extends EcodeJob[`op`]>(
  repo: ForgeRepo & { teamId: string },
  job: Extract<EcodeJob, { op: K }>
): Promise<EcodeJobOutcome<K>> {
  const device = await pickJobDevice(repo.teamId, new Date(), repo.id)
  if (!device) throw new ForgeError(503, `${await noDeviceText(repo)} to run ${job.op} (a device runs repository jobs once its runner is on)`, `runner`)
  const id = await queueJob(repo, device, job)
  const { awaitDeviceCommand } = await import(`@/lib/trpc/devices`)
  const outcome = await awaitDeviceCommand(db, id, WAIT_MS[job.op])
  if (`token` in job) await stripJobToken(id).catch((err: unknown) => console.error(`[ecode] stripping job ${id}'s token failed`, err))
  if (!outcome) {
    await db
      .update(deviceCommands)
      .set({ status: `failed`, result: `timed out`, completedAt: new Date() })
      .where(and(eq(deviceCommands.id, id), eq(deviceCommands.status, `pending`)))
    throw new ForgeError(503, `The team device did not answer the ${job.op} job in time`, `runner`)
  }
  return { ...parseJobAnswer<K>(outcome.status, outcome.result), device: device.deviceId }
}

/** #EXP-2795: the `compose` job queued for train `trainId`: its command
 *  outlives the server process that waited for it. Null = none, or one that
 *  was withdrawn. */
export async function queuedCompose(
  repositoryId: string,
  trainId: string
): Promise<{ job: Extract<EcodeJob, { op: `compose` }>; answer: () => Promise<EcodeJobOutcome<`compose`>> } | null> {
  const rows = await db
    .select({ id: deviceCommands.id, status: deviceCommands.status, payload: deviceCommands.payload, createdAt: deviceCommands.createdAt, device: devices.deviceId })
    .from(deviceCommands)
    .leftJoin(devices, eq(devices.id, deviceCommands.deviceRowId))
    .where(
      and(
        eq(deviceCommands.kind, ECODE_JOB_KIND),
        inArray(deviceCommands.status, [`pending`, `done`]),
        sql`${deviceCommands.payload}->>'repositoryId' = ${repositoryId}`,
        sql`${deviceCommands.payload}->>'op' = 'compose'`,
        sql`position(${trainId} in ${deviceCommands.payload}->>'args') > 0`
      )
    )
    .orderBy(desc(deviceCommands.createdAt))
  for (const row of rows) {
    const job = JSON.parse(String((row.payload as Record<string, unknown>).args ?? `{}`)) as Extract<EcodeJob, { op: `compose` }>
    if (job.train_id !== trainId) continue
    return {
      job,
      answer: async () => {
        const { awaitDeviceCommand } = await import(`@/lib/trpc/devices`)
        const left = row.createdAt.getTime() + WAIT_MS.compose - Date.now()
        const outcome = await awaitDeviceCommand(db, row.id, Math.max(0, left))
        if (!outcome) throw new ForgeError(503, `The team device did not answer the compose job in time`, `runner`)
        return { ...parseJobAnswer<`compose`>(outcome.status, outcome.result), ...(row.device ? { device: row.device } : {}) }
      },
    }
  }
  return null
}

/** #EXP-2534: a job carrying another remote's token (`push_train`) keeps
 *  it no longer than its answer. */
async function stripJobToken(id: string): Promise<void> {
  const [row] = await db.select({ payload: deviceCommands.payload }).from(deviceCommands).where(eq(deviceCommands.id, id)).limit(1)
  if (!row) return
  const payload = { ...(row.payload as Record<string, string | number | boolean>) }
  try {
    const args = JSON.parse(String(payload.args ?? `{}`)) as Record<string, unknown>
    delete args.token
    delete args.username
    payload.args = JSON.stringify(args)
  } catch {
    payload.args = `{}`
  }
  await db.update(deviceCommands).set({ payload }).where(eq(deviceCommands.id, id))
}

export interface TokenJob {
  commandId: string
  op: string
  repositoryId: string
  userId: string
}

/** #EXP-2860: the job a token was minted for still runs: its command is
 *  pending, on this repository, for this device owner and op. */
export async function jobRuns(job: TokenJob, from: Pick<typeof db, `select`> = db): Promise<boolean> {
  const [row] = await from
    .select({ id: deviceCommands.id })
    .from(deviceCommands)
    .where(
      and(
        eq(deviceCommands.id, job.commandId),
        eq(deviceCommands.userId, job.userId),
        eq(deviceCommands.kind, ECODE_JOB_KIND),
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload}->>'repositoryId' = ${job.repositoryId}`,
        sql`${deviceCommands.payload}->>'op' = ${job.op}`
      )
    )
    .limit(1)
  return Boolean(row)
}

/** #EXP-2866: ends the repository's pending jobs on devices that are no
 *  owner's (their tokens end with them): who waits asks again. */
export async function withdrawOthersJobs(repo: { id: string; teamId: string }): Promise<void> {
  await (await withdrawOthersJobsIn(db, repo))()
}

/** The same inside a transaction: call what it returns once that committed. */
export async function withdrawOthersJobsIn(tx: Pick<typeof db, `update`>, repo: { id: string; teamId: string }): Promise<() => Promise<void>> {
  const withdrawn = await tx
    .update(deviceCommands)
    .set({
      status: `failed`,
      result: JSON.stringify({ ok: false, reason: `runner`, message: `Withdrawn: this repository's jobs run on a team owner's device now` }),
      completedAt: new Date(),
    })
    .where(
      and(
        eq(deviceCommands.kind, ECODE_JOB_KIND),
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload}->>'repositoryId' = ${repo.id}`,
        sql`${deviceCommands.deviceRowId} NOT IN (SELECT ${devices.id} FROM ${devices} WHERE ${ownersDevice(repo.teamId)})`
      )
    )
    .returning()
  return async () => {
    const { recordSyncOutcome } = await import(`@/lib/ecode/sync`)
    for (const done of withdrawn) {
      await recordSyncOutcome({ ...done, payload: (done.payload ?? {}) as Record<string, unknown> }).catch((err: unknown) =>
        console.error(`[ecode] recording the sync outcome failed`, err)
      )
    }
  }
}

/** The pending maintenance job of (repo, op), if any. */
export async function pendingMaintenance(repositoryId: string, op: EcodeMaintenanceJob[`op`]): Promise<string | null> {
  const [pending] = await db
    .select({ id: deviceCommands.id })
    .from(deviceCommands)
    .where(
      and(
        eq(deviceCommands.kind, ECODE_JOB_KIND),
        eq(deviceCommands.status, `pending`),
        sql`${deviceCommands.payload}->>'repositoryId' = ${repositoryId}`,
        sql`${deviceCommands.payload}->>'op' = ${op}`
      )
    )
    .limit(1)
  return pending?.id ?? null
}

/** A maintenance job, not awaited. One pending per (repo, op): a second
 *  landing while a backup is queued reuses it. Null = no device online. */
export async function queueMaintenance(repo: { id: string; teamId: string }, job: EcodeMaintenanceJob): Promise<string | null> {
  const pending = await pendingMaintenance(repo.id, job.op)
  if (pending) return pending
  const device = await pickJobDevice(repo.teamId, new Date(), repo.id)
  if (!device) return null
  return queueJob(repo, device, job)
}
