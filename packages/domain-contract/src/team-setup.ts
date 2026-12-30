// #EXP-2277 team setup (fixtures/team-setup.json): the pure rules of the ONE
// first-run / new-team / join flow, replayed by team-setup.test.ts and by
// desktop, iOS and Android.
import fixture from "../fixtures-runtime/team-setup.json"
import { afterShare, sandboxAvailable, sandboxBadge, type SandboxBadge } from "./device-sandbox"

export const TEAM_SETUP = fixture
export const TEAM_SETUP_COPY = fixture.copy

export type SetupEntry = `first` | `newTeam` | `join`
export type SetupStep = `welcome` | `team` | `board` | `people` | `devices` | `done` | `join`

/** Which flow the onboarding route runs (`none` = open the team). */
export function setupEntry(signals: {
  pendingInvite: boolean
  hasTeam: boolean
  ownsTeam: boolean
  onboarded: boolean
}): SetupEntry | `none` {
  if (signals.pendingInvite) return `join`
  if (!signals.hasTeam) return `first`
  if (signals.onboarded) return `none`
  return signals.ownsTeam ? `first` : `join`
}

export const setupSteps = (entry: SetupEntry): SetupStep[] => fixture.steps[entry] as SetupStep[]
export const stepperSteps = (entry: SetupEntry): SetupStep[] => fixture.stepper[entry] as SetupStep[]
export const isSkippable = (step: SetupStep): boolean => (fixture.skippable as string[]).includes(step)

/** The step a wizard opened on an existing team starts at. */
export function resumeStep(
  entry: SetupEntry,
  signals: { hasBoard: boolean; hasPeople: boolean; hasDevices: boolean }
): SetupStep {
  const done: Partial<Record<SetupStep, boolean>> = {
    board: signals.hasBoard,
    people: signals.hasPeople,
    devices: signals.hasDevices,
  }
  const steps = setupSteps(entry)
  const after = steps.slice(steps.indexOf(entry === `join` ? `join` : `team`) + 1)
  return after.find((step) => step !== `done` && !done[step]) ?? `done`
}

/** The muted URL tail under the name field. */
export function slugPreview(name: string): string {
  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, `-`)
    .replace(/^-+|-+$/g, ``)
  return slug || `team`
}

/** Whether a new team offers the copy-from switch. */
export const offersCopyFrom = (input: { linkedRepositories: number; sharedDevices: number }): boolean =>
  input.linkedRepositories > 0 || input.sharedDevices > 0

const EMAIL = /^[^\s@,;]+@[^\s@,;]+\.[^\s@,;]+$/

/** Typed or pasted text → new chips (lowercased, valid, unique). */
export function parseInviteEmails(input: string, existing: string[] = []): string[] {
  const seen = new Set(existing.map((e) => e.toLowerCase()))
  const out: string[] = []
  for (const raw of input.split(/[\s,;]+/)) {
    const email = raw.trim().toLowerCase()
    if (!email || !EMAIL.test(email) || seen.has(email)) continue
    seen.add(email)
    out.push(email)
  }
  return out
}

/** The primary button of a step. */
export function primaryLabel(step: SetupStep, count: number): string {
  const c = fixture.copy
  if (step === `team`) return c.team.create
  if (step === `board`) return c.board.create
  if (step === `people`) return count === 0 ? c.continue : count === 1 ? c.people.sendOne : c.people.sendMany.replace(`{n}`, String(count))
  if (step === `devices`) return count === 0 ? c.continue : count === 1 ? c.devices.shareOne : c.devices.shareMany.replace(`{n}`, String(count))
  return c.continue
}

/** The people step's buttons (`peopleNavCases`, #EXP-2973): the empty form
 * only skips; a copied link counts as inviting, so it just continues. */
export function peopleNav(count: number, linkCopied: boolean): { primary: string | null; skip: boolean } {
  if (count === 0 && !linkCopied) return { primary: null, skip: true }
  return { primary: primaryLabel(`people`, count), skip: count > 0 }
}

export type SetupDevice = {
  deviceId: string
  label: string
  kind: string
  platform: string | null
  online: boolean
  sharedTeamIds: string[]
  sandbox: boolean
  sandboxDecided: boolean
  /** The daemon's sandbox probe reads ok (device-sandbox `sandboxDoctorState`). */
  sandboxReady: boolean
}

export type SetupDeviceRow = { deviceId: string; checked: boolean; badge: SandboxBadge | null }

/** The devices step's rows (servers only: devices.setShared shares nothing else). `ticked` = the person's current choice (null =
 * the defaults: shared with this team, or with the copy-from source). */
export function deviceRows(input: {
  teamId: string
  sourceTeamId: string | null
  devices: SetupDevice[]
  ticked?: string[] | null
}): SetupDeviceRow[] {
  return input.devices
    .filter((d) => d.kind === `server`)
    .sort((a, b) => Number(b.online) - Number(a.online) || a.label.toLowerCase().localeCompare(b.label.toLowerCase()))
    .map((d) => {
      const checked = input.ticked
        ? input.ticked.includes(d.deviceId)
        : d.sharedTeamIds.includes(input.teamId) || (input.sourceTeamId !== null && d.sharedTeamIds.includes(input.sourceTeamId))
      const after = afterShare({ decided: d.sandboxDecided, sandbox: d.sandbox, adds: checked })
      const badge = sandboxBadge({
        shared: checked,
        sandbox: after.sandbox,
        available: sandboxAvailable(d.platform, d.sandboxReady ? `ok` : null),
      })
      return { deviceId: d.deviceId, checked, badge: badge?.badge ?? null }
    })
}

export type SetupResult = {
  team: string
  board: { prefix: string; repository: string | null } | null
  invites: number
  devices: Array<{ label: string; badge: SandboxBadge | null }>
}

/** The done step's `Set up` rows. */
export function doneRows(entry: SetupEntry, result: SetupResult): Array<{ title: string; subtitle: string | null }> {
  const c = fixture.copy.done
  const rows: Array<{ title: string; subtitle: string | null }> = []
  if (entry === `join`) rows.push({ title: c.joined.replace(`{team}`, result.team), subtitle: null })
  if (result.board) rows.push({ title: c.board.replace(`{prefix}`, result.board.prefix), subtitle: result.board.repository })
  if (result.invites > 0)
    rows.push({ title: result.invites === 1 ? c.invitesOne : c.invitesMany.replace(`{n}`, String(result.invites)), subtitle: null })
  if (result.devices.length === 1) {
    const [d] = result.devices
    rows.push({ title: c.devicesOne.replace(`{device}`, d.label), subtitle: d.badge === `sandboxed` ? c.sandboxed : null })
  } else if (result.devices.length > 1) {
    rows.push({ title: c.devicesMany.replace(`{n}`, String(result.devices.length)), subtitle: null })
  }
  return rows
}
