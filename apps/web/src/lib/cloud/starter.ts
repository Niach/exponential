// #EXP-2372 (cloud-device.json ZERO-SETUP ONBOARDING): the create steps
// after the boot. The guest's register (`devices.register` with its install
// token) ends `signingIn`: with a starter team (the team `cloud.create`
// named, kept only for its owner) the server creates, or reuses, that team's
// hosted repository `exp://<team>/hello`, stores it on the row and queues ONE
// `repo_clone` command on the guest; the command's completion (done or
// failed: the launcher clones again on a session start) ends `repository`.
// The step moves by the spec's `nextStep`; every write is guarded on the
// step it read, so a racing register or completion never moves it twice.
import { and, eq, isNotNull } from "drizzle-orm"
import { CLOUD_STARTER, nextStep } from "@exp/domain-contract/cloud-device"
import { cliInstallTokens, cloudDeviceEvents, cloudDevices, deviceCommands, repositories, teamMembers, teams } from "@/db/schema"
import type { db as Database } from "@/db/connection"

type Db = typeof Database | Parameters<Parameters<typeof Database.transaction>[0]>[0]

export const REPO_CLONE = `repo_clone`

/** The starter team a create keeps: the named team when the caller owns it. */
export async function starterTeamFor(db: Db, userId: string, teamId: string | null | undefined): Promise<string | null> {
  if (!teamId) return null
  const [row] = await db
    .select({ role: teamMembers.role })
    .from(teamMembers)
    .where(and(eq(teamMembers.teamId, teamId), eq(teamMembers.userId, userId)))
    .limit(1)
  return row?.role === `owner` ? teamId : null
}

type StarterRepo = { id: string; remoteUrl: string; fullName: string; defaultBranch: string }

/** The starter team's `hello` hosted repository, created when missing
 *  (null = the person no longer owns the team, or the team is gone). */
export async function ensureStarterRepository(db: Db, userId: string, teamId: string): Promise<StarterRepo | null> {
  if (!(await starterTeamFor(db, userId, teamId))) return null
  const [team] = await db.select({ slug: teams.slug }).from(teams).where(eq(teams.id, teamId)).limit(1)
  if (!team) return null
  const fullName = `${team.slug}/${CLOUD_STARTER.name}`
  const find = async () => {
    const [repo] = await db
      .select({
        id: repositories.id,
        remoteUrl: repositories.remoteUrl,
        fullName: repositories.fullName,
        defaultBranch: repositories.defaultBranch,
      })
      .from(repositories)
      .where(and(eq(repositories.teamId, teamId), eq(repositories.provider, `ecode`), eq(repositories.fullName, fullName)))
      .limit(1)
    return repo ?? null
  }
  const existing = await find()
  if (existing) return { ...existing, remoteUrl: existing.remoteUrl ?? `` }
  const { createEcodeRepository } = await import(`@/lib/ecode/repos`)
  try {
    const row = await createEcodeRepository(userId, {
      teamId,
      name: CLOUD_STARTER.name,
      defaultBranch: CLOUD_STARTER.defaultBranch,
    })
    return { id: row.id, remoteUrl: row.remoteUrl ?? ``, fullName: row.fullName, defaultBranch: row.defaultBranch ?? CLOUD_STARTER.defaultBranch }
  } catch {
    // A racing create made it first: read it back.
    const raced = await find()
    return raced ? { ...raced, remoteUrl: raced.remoteUrl ?? `` } : null
  }
}

async function stepEvent(db: Db, cloudDeviceId: string, name: string, detail: Record<string, unknown>) {
  await db.insert(cloudDeviceEvents).values({ cloudDeviceId, kind: `system`, name, detail, handledAt: new Date() })
}

/** Whether the device's current install token was redeemed (each create and
 *  reset makes a new one and removes the older). */
async function signedInAnew(db: Db, cloudDeviceId: string): Promise<boolean> {
  const [row] = await db
    .select({ id: cliInstallTokens.id })
    .from(cliInstallTokens)
    .where(and(eq(cliInstallTokens.cloudDeviceId, cloudDeviceId), isNotNull(cliInstallTokens.usedAt)))
    .limit(1)
  return row !== undefined
}

/** The guest registered: `signingIn` → `repository` (+ the clone) or ready. */
export async function cloudDeviceRegistered(
  db: Db,
  cloudDeviceId: string,
  guest: { rowId: string; deviceId: string }
): Promise<void> {
  const [device] = await db
    .select({ id: cloudDevices.id, userId: cloudDevices.userId, step: cloudDevices.step, starterTeamId: cloudDevices.starterTeamId })
    .from(cloudDevices)
    .where(eq(cloudDevices.id, cloudDeviceId))
    .limit(1)
  if (!device) return
  // A guest that signed in with this start's token has booted, whether or not
  // the host's answer is here yet (it may be lost). Before that it is the old
  // guest, still running while its reset waits.
  const step = (await signedInAnew(db, device.id)) ? nextStep(device.step, `booted`, device.starterTeamId !== null) : device.step
  const next = nextStep(step, `registered`, device.starterTeamId !== null)
  if (next === device.step) return
  const guarded = and(eq(cloudDevices.id, device.id), eq(cloudDevices.step, device.step ?? ``))
  const repo = next === `repository` && device.starterTeamId ? await ensureStarterRepository(db, device.userId, device.starterTeamId) : null
  if (!repo) {
    await db.update(cloudDevices).set({ step: null }).where(guarded)
    await stepEvent(db, device.id, `registered`, { from: device.step, to: null })
    return
  }
  const moved = await db
    .update(cloudDevices)
    .set({ step: next, starterRepositoryId: repo.id })
    .where(guarded)
    .returning({ id: cloudDevices.id })
  if (moved.length === 0) return
  await stepEvent(db, device.id, `registered`, { from: device.step, to: next, repositoryId: repo.id })
  const { queueDeviceCommand } = await import(`@/lib/trpc/devices`)
  await queueDeviceCommand(db as never, {
    deviceRowId: guest.rowId,
    userId: device.userId,
    deviceId: guest.deviceId,
    kind: REPO_CLONE,
    payload: { repositoryId: repo.id, remote: repo.remoteUrl, fullName: repo.fullName, defaultBranch: repo.defaultBranch },
    onDuplicate: `reuse`,
  })
}

/** The guest's `repo_clone` completed (done or failed): `repository` → ready. */
export async function cloudDeviceCloned(db: Db, commandId: string, ok: boolean, message: string | null): Promise<void> {
  const [command] = await db
    .select({ deviceRowId: deviceCommands.deviceRowId })
    .from(deviceCommands)
    .where(eq(deviceCommands.id, commandId))
    .limit(1)
  if (!command) return
  const [device] = await db
    .select({ id: cloudDevices.id, step: cloudDevices.step, starterTeamId: cloudDevices.starterTeamId })
    .from(cloudDevices)
    .where(eq(cloudDevices.deviceRowId, command.deviceRowId))
    .limit(1)
  if (!device) return
  const next = nextStep(device.step, `cloned`, device.starterTeamId !== null)
  if (next === device.step) return
  const moved = await db
    .update(cloudDevices)
    .set({ step: next })
    .where(and(eq(cloudDevices.id, device.id), eq(cloudDevices.step, device.step ?? ``)))
    .returning({ id: cloudDevices.id })
  if (moved.length > 0) await stepEvent(db, device.id, `cloned`, { ok, ...(ok ? {} : { error: message?.slice(0, 500) ?? null }) })
}
