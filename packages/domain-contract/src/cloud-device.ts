// Cloud devices (fixtures/cloud-device.json, #EXP-2362): the pure rules of a
// cloud device's lifecycle, limits, accounting and display, replayed by
// cloud-device.test.ts and by desktop, iOS and Android.
import fixture from "../fixtures-runtime/cloud-device.json"

export const CLOUD_DEVICE = fixture
export const CLOUD_DEVICE_COPY = fixture.copy
export const CLOUD_TIERS = fixture.tiers

export type CloudState = `creating` | `running` | `suspended` | `resetting` | `failed` | `deleted`
export type CloudTier = keyof typeof fixture.tiers
export type CloudEvent = `booted` | `failed` | `idle` | `hoursUsedUp` | `hostLost` | `crashed` | `restoreFailed`
export type CloudAction = `create` | `wake` | `restart` | `reset` | `suspend` | `delete`
export type CloudRefusal = keyof typeof fixture.refusals
export type CloudTone = `neutral` | `info` | `success` | `warning` | `danger`

const HOUR = 3600
const GB = 1_000_000_000

/** A system event's next state (null = ignored). */
export function transition(state: CloudState, event: CloudEvent): CloudState | null {
  const next = (fixture.transitions[state] as Record<string, string>)[event]
  return (next as CloudState | undefined) ?? null
}

export type CloudActionInput = {
  action: CloudAction
  caller: `owner` | `other`
  /** The member's cloud device's state (null = none). */
  state: CloudState | null
  entitled: boolean
  hoursLeft: boolean
  /** A host has room for the VM. */
  capacity: boolean
  /** The period's end (`{date}` of hoursUsedUp). */
  periodEnd: string
}

export type CloudActionResult =
  | { ok: true; state: CloudState; queued: boolean }
  | { ok: false; refusal: CloudRefusal; code: string; message: string }

function refuse(refusal: CloudRefusal, input: CloudActionInput): CloudActionResult {
  const { code, copy } = fixture.refusals[refusal]
  const message = copy.replace(`{date}`, resetsLabel(input.periodEnd)).replace(`{state}`, input.state ?? ``)
  return { ok: false, refusal, code, message }
}

/** What an action does to a member's cloud device: its next state or THE refusal. */
export function cloudAction(input: CloudActionInput): CloudActionResult {
  const { action, state } = input
  if (action === `create`) {
    if (!input.entitled) return refuse(`noEntitlement`, input)
    if (state !== null && state !== `deleted`) return refuse(`alreadyExists`, input)
    if (!input.hoursLeft) return refuse(`hoursUsedUp`, input)
    return { ok: true, state: `creating`, queued: !input.capacity }
  }
  if (state === null || state === `deleted`) return refuse(`notFound`, input)
  if (action !== `wake` && input.caller !== `owner`) return refuse(`wrongOwner`, input)
  if (!(fixture.actions[action] as string[]).includes(state)) return refuse(`invalidState`, input)
  if (action === `wake` || action === `restart` || action === `reset`) {
    if (!input.entitled) return refuse(`noEntitlement`, input)
    if (!input.hoursLeft) return refuse(`hoursUsedUp`, input)
    if (!input.capacity && (fixture.bootsFrom[action] as string[]).includes(state)) return refuse(`capacity`, input)
  }
  const next =
    action === `wake` ? (state === `suspended` ? `running` : state) : (fixture.actionTargets[action] as CloudState)
  return { ok: true, state: next, queued: false }
}

export type RestoreVerdict = { verdict: `retry`; afterMinutes: number } | { verdict: `failed`; afterMinutes: null }

/** After the `failures`-th failed restore of a host-lost device: retry
 *  after the backoff, or (its third retry failed too) the device fails. */
export function restoreRetry(failures: number): RestoreVerdict {
  const backoff = fixture.restoreRetry.backoffMinutes
  const after = failures >= 1 ? backoff[failures - 1] : backoff[0]
  return after === undefined ? { verdict: `failed`, afterMinutes: null } : { verdict: `retry`, afterMinutes: after }
}

/** Whether a trigger wakes a suspended device (only a session send). */
export const wakes = (trigger: string): boolean => fixture.wakeTriggers.includes(trigger)

export type SuspendInput = {
  state: CloudState
  tier: CloudTier
  busySessions: number
  lastActiveAt: string
  now: string
  activeSeconds: number
}

/** Why a running device suspends now (null = it keeps running). */
export function suspendDue(input: SuspendInput): `idle` | `hoursUsedUp` | null {
  if (input.state !== `running` || input.busySessions > 0) return null
  if (hoursUsedUp(input.tier, input.activeSeconds)) return `hoursUsedUp`
  const idleMs = Date.parse(input.now) - Date.parse(input.lastActiveAt)
  return idleMs >= fixture.idleSuspendMinutes * 60_000 ? `idle` : null
}

/** A session start on the device: runs now or waits in the device queue. */
export const sessionStart = (tier: CloudTier, busySessions: number): `start` | `queue` =>
  busySessions < fixture.tiers[tier].sessions ? `start` : `queue`

export const hoursUsedUp = (tier: CloudTier, activeSeconds: number): boolean =>
  activeSeconds >= fixture.tiers[tier].activeHours * HOUR

export type CloudSpan = { state: string; from: string; to: string | null }

/** Whole seconds in `running` within [periodStart, now]. */
export function activeSeconds(spans: CloudSpan[], periodStart: string, now: string): number {
  const start = Date.parse(periodStart)
  const end = Date.parse(now)
  let ms = 0
  for (const span of spans) {
    if (span.state !== `running`) continue
    const from = Math.max(Date.parse(span.from), start)
    const to = Math.min(span.to === null ? end : Date.parse(span.to), end)
    if (to > from) ms += to - from
  }
  return Math.floor(ms / 1000)
}

/** The period's end: one calendar month later in UTC, the day clamped. */
export function periodEnd(periodStart: string): string {
  const d = new Date(periodStart)
  const year = d.getUTCFullYear() + (d.getUTCMonth() === 11 ? 1 : 0)
  const month = (d.getUTCMonth() + 1) % 12
  const last = new Date(Date.UTC(year, month + 1, 0)).getUTCDate()
  const end = new Date(
    Date.UTC(year, month, Math.min(d.getUTCDate(), last), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()),
  )
  return end.toISOString().replace(/\.\d{3}Z$/, `Z`)
}

const MONTHS = [`Jan`, `Feb`, `Mar`, `Apr`, `May`, `Jun`, `Jul`, `Aug`, `Sep`, `Oct`, `Nov`, `Dec`]

/** `{date}` of the reset: `MMM d`, English, UTC. */
export function resetsLabel(date: string): string {
  const d = new Date(date)
  return `${MONTHS[d.getUTCMonth()]} ${d.getUTCDate()}`
}

/** The VM's egress limit now (Mbit/s). */
export const egressMbit = (tier: CloudTier, bytes: number): number =>
  bytes >= fixture.tiers[tier].egressMonthGb * GB ? fixture.throttleMbit : fixture.tiers[tier].egressMbit

/** Tenths, floored: one decimal below 10, whole from 10. */
function amount(tenths: number): string {
  return tenths < 100 && tenths % 10 !== 0 ? `${Math.floor(tenths / 10)}.${tenths % 10}` : `${Math.floor(tenths / 10)}`
}

export type UsageRow = { key: string; label: string; value: string; fraction: number; tone: CloudTone }

function row(key: string, label: string, value: string, used: number, limit: number): UsageRow {
  const fraction = Math.round(Math.min(1, used / limit) * 100) / 100
  const tone: CloudTone = fraction >= 1 ? `danger` : fraction >= 0.8 ? `warning` : `neutral`
  return { key, label, value, fraction, tone }
}

/** The device page's Usage rows: Active hours, Disk, Sessions. */
export function usageRows(input: { tier: CloudTier; activeSeconds: number; diskBytes: number; busySessions: number }): UsageRow[] {
  const tier = fixture.tiers[input.tier]
  const c = fixture.copy
  const fill = (template: string, used: string, limit: number) =>
    template.replace(`{used}`, used).replace(`{limit}`, `${limit}`)
  return [
    row(
      `activeHours`,
      c.activeHours,
      fill(c.hoursValue, amount(Math.floor(input.activeSeconds / 360)), tier.activeHours),
      input.activeSeconds,
      tier.activeHours * HOUR,
    ),
    row(
      `disk`,
      c.disk,
      fill(c.diskValue, amount(Math.floor(input.diskBytes / 100_000_000)), tier.diskGb),
      input.diskBytes,
      tier.diskGb * GB,
    ),
    row(`sessions`, c.sessions, fill(c.sessionsValue, `${input.busySessions}`, tier.sessions), input.busySessions, tier.sessions),
  ]
}

export type LimitAlert = { title: string; actions: Array<{ key: string; label: string }> }

/** The inline Alert once the period's hours are used up (null = none). */
export function limitAlert(input: { tier: CloudTier; activeSeconds: number; periodEnd: string }): LimitAlert | null {
  if (!hoursUsedUp(input.tier, input.activeSeconds)) return null
  const c = fixture.copy
  const own = { key: `ownAccount`, label: c.ownAccount }
  return {
    title: c.hoursUsedUp.replace(`{date}`, resetsLabel(input.periodEnd)),
    actions: input.tier === `s` ? [{ key: `upgrade`, label: c.upgrade }, own] : [own],
  }
}

/** The header's state badge (null = none). */
export function stateBadge(state: CloudState, queued: boolean): { label: string; tone: CloudTone } | null {
  if (state === `deleted`) return null
  const key = state === `creating` && queued ? `queued` : state
  return fixture.badges[key] as { label: string; tone: CloudTone }
}

/** At a session (`sessionAlertCases`): which inline Alert the Dock band over
 *  the composer draws (the cloud one wins) and whether Send is disabled. */
export function sessionAlert(input: {
  cloud: { tier: CloudTier; activeSeconds: number; periodEnd: string } | null
  weeklyAlert: boolean
}): { alert: `cloud` | `weekly` | null; sendDisabled: boolean } {
  const alert = input.cloud && limitAlert(input.cloud) ? `cloud` : input.weeklyAlert ? `weekly` : null
  return { alert, sendDisabled: alert !== null }
}

/** A device row in a list or sidebar (`presenceCases`): a cloud device that
 *  is not running shows its state badge, never online or offline. */
export function devicePresence(input: { online: boolean; cloud: { state: CloudState; queued: boolean } | null }): {
  online: boolean
  muted: boolean
  badge: { label: string; tone: CloudTone } | null
  /** A device picker offers it (a send wakes a suspended one). */
  pickable: boolean
} {
  if (!input.cloud || input.cloud.state === `running`)
    return { online: input.online, muted: !input.online, badge: null, pickable: input.online }
  return {
    online: false,
    muted: false,
    badge: stateBadge(input.cloud.state, input.cloud.queued),
    pickable: fixture.actions.wake.includes(input.cloud.state),
  }
}

export type ProgressStep = { key: string; label: string; status: `done` | `running` | `error` | `pending`; detail: string | null }

/** The create (and reset) card's steps. */
export function createProgress(input: { state: CloudState; step: string | null; queued: boolean }): {
  value: number
  steps: ProgressStep[]
} {
  const all = fixture.createSteps
  // A running device on a step (signing in, cloning the starter repository)
  // shows that step; without one it is all done.
  const at =
    input.state === `running` && input.step === null
      ? all.length
      : Math.max(0, all.findIndex((s) => s.key === input.step))
  const steps = all.map((s, i): ProgressStep => {
    const status = i < at ? `done` : i > at ? `pending` : input.state === `failed` ? `error` : `running`
    const detail = i === at && s.key === `reserving` && input.queued ? fixture.copy.queued : null
    return { key: s.key, label: s.label, status, detail }
  })
  return { value: at / all.length, steps }
}

/** The gear menu, each item enabled where its action is allowed. */
export function menuItems(state: CloudState): Array<{ key: string; label: string; destructive: boolean; enabled: boolean }> {
  if (state === `deleted`) return []
  return fixture.menu.map((m) => ({
    ...m,
    enabled: (fixture.actions[m.key as keyof typeof fixture.actions] as string[]).includes(state),
  }))
}

/** A device's default icon by kind (no icon picked). */
export const kindIcon = (kind: string): string =>
  (fixture.kindIcons as Record<string, string>)[kind] ?? fixture.kindIcons.desktop

export type TierRow = { key: CloudTier; label: string; spec: string; selected: boolean }

/** The create card's tier rows: S then M, the picked (else default) one ticked. */
export function tierRows(selected: CloudTier | null): TierRow[] {
  const pick = selected ?? (fixture.defaultTier as CloudTier)
  return (Object.keys(fixture.tiers) as CloudTier[]).map((key) => {
    const tier = fixture.tiers[key]
    const spec = fixture.copy.tierSpec
      .replace(`{vcpu}`, `${tier.vcpu}`)
      .replace(`{ramGb}`, `${tier.ramGb}`)
      .replace(`{diskGb}`, `${tier.diskGb}`)
    return { key, label: tier.label, spec, selected: key === pick }
  })
}

export type CloudCard = `create` | `progress` | `firstPrompt` | `none`

/** Which card the device-setup block shows for the person's cloud device.
 *  `firstPrompt` = `firstPrompt({...})` (#EXP-2372). */
export function createCard(state: CloudState | null, step: string | null, firstPrompt = false): CloudCard {
  if (state === null || state === `deleted`) return `create`
  if (state === `creating` || state === `resetting`) return `progress`
  if ((state === `failed` || state === `running`) && step !== null) return `progress`
  if ((state === `running` || state === `suspended`) && firstPrompt) return `firstPrompt`
  return `none`
}

// ── #EXP-2372: zero-setup onboarding ─────────────────────────────────────

export const CLOUD_STARTER = fixture.starter

/** The card offers the first prompt: a starter repository and no session
 *  on the device yet (ended ones count). */
export const firstPrompt = (input: { starterRepositoryId: string | null; sessions: number }): boolean =>
  input.starterRepositoryId !== null && input.sessions === 0

export type CloudStepEvent = `booted` | `registered` | `cloned`

/** The create step after a boot, the guest's register, its clone (server). */
export function nextStep(step: string | null, event: CloudStepEvent, starterTeam: boolean): string | null {
  if (event === `booted`) return step === `reserving` || step === `booting` ? `signingIn` : step
  if (event === `registered`) return step === `signingIn` ? (starterTeam ? `repository` : null) : step
  return step === `repository` ? null : step
}

/** The starter repository's remote in a team. */
export const starterRemote = (teamSlug: string): string => fixture.starter.remote.replace(`{team}`, teamSlug)

/** The onboarding's plan step (#EXP-2286's Creem trial): shown only when a
 *  trial is offered to a person without a plan; nothing offers one yet. */
export const planStep = (input: { entitled: boolean; trialOffered: boolean }): boolean =>
  input.trialOffered && !input.entitled

/** A sign-in can be queued: online, or a suspended cloud device (the
 *  `agent_login` queue wakes it). */
export const loginReachable = (input: { online: boolean; cloudState: CloudState | null }): boolean =>
  input.online || input.cloudState === `suspended`

/** THE seam's record (#EXP-2369): what every cloud-device surface reads.
 *  Until the cloud_devices shape (#EXP-2363) it is fed by `specimen` only. */
export type CloudDeviceView = {
  tier: CloudTier
  state: CloudState
  queued: boolean
  step: string | null
  activeSeconds: number
  diskBytes: number
  busySessions: number
  periodEnd: string
}

export const CLOUD_SPECIMEN = fixture.specimen as unknown as Record<
  `create` | `progress` | `queued` | `page` | `limit` | `cloning` | `firstPrompt`,
  CloudDeviceView | null
> & { starterRemote: string }
