// A-16 / EXP-1560: the Devices page card — which group a device sits in,
// whether it says "No account", which logins wear the attention badge (and
// what their preview says), the update line its ⋯ menu leads with, and how
// many account icons show. Pure and byte-locked by
// `fixtures/devices-list.json` (`cases`), which every mirror replays: desktop
// `ui::machines` (`device_attention`), iOS `ExpCore/Sources/Domain/DevicesList.swift`,
// Android `domain/DevicesList.kt`. The fixture's `$comment` holds the rules;
// this is the reference.

import fixture from "../fixtures-runtime/devices-list.json" with { type: "json" }

export const DEVICES_LIST_COPY = fixture.copy
/** #EXP-2519: the device settings page's Danger zone (`fixture.dangerZone`), ×4. */
export const DEVICE_DANGER_ZONE = {
  band: fixture.dangerZone.band,
  text: fixture.dangerZone.text,
  button: fixture.dangerZone.button,
}
/** EXP-1560: the card grid's geometry (`fixture.card`), ×4. */
export const DEVICE_CARD = fixture.card
/** EXP-1560: grid columns for a section `width` px wide. */
export function deviceCardColumns(width: number): number {
  return Math.max(1, Math.floor((width + DEVICE_CARD.gap) / (DEVICE_CARD.minWidth + DEVICE_CARD.gap)))
}

/** EXP-1560: how many account icons a card shows, and whether the ⋯
 *  "More accounts" button follows them (`fixture.accountIcons`). */
export function deviceCardAccountIcons(
  count: number,
  expanded: boolean
): { visible: number; more: boolean } {
  if (expanded || count <= DEVICE_CARD.maxAccountIcons) return { visible: count, more: false }
  return { visible: DEVICE_CARD.maxAccountIcons - 1, more: true }
}

/** #EXP-1643: the login a card's panel shows (`accountPanelCases`).
 *  `remembered`: undefined = this device was never touched here, null = closed
 *  by hand, a key = the login opened last. */
export function openDeviceAccount(
  loginKeys: readonly string[],
  remembered: string | null | undefined
): string | null {
  if (remembered === null) return null
  if (remembered !== undefined && loginKeys.includes(remembered)) return remembered
  return loginKeys.length === 1 ? loginKeys[0]! : null
}

export type DeviceLoginHealth = `ok` | `needs_relogin` | `signed_out` | `unknown`

export interface DeviceListLogin {
  agent: string
  profileId: string
  /** `loginLabel` — the email, else the plan, else the fallback. */
  label: string
  health: DeviceLoginHealth
  /** EXP-1560: a fresh usage window at ≥ 100%. */
  limitHit?: boolean
  /** EXP-1600: when the profile's long-lived claude login ends (ISO); absent
   *  = it holds none. */
  tokenExpiresAt?: string | null
}

export interface DeviceListInput {
  online: boolean
  /** The caller's own machine (not a teammate's shared server). */
  mine: boolean
  /** A headless CLI server — the only kind that acts on an update request
   * (a desktop app updates itself). */
  server: boolean
  registered: boolean
  /** The client's own version compare said the device is behind `latest`. */
  outdated: boolean
  latest: string | null
  updateQueued: boolean
  /** The machine sent its accounts at least once (`agentAccounts` present). */
  accountsReported: boolean
  /** Every login PROFILE it reported; an agent with none adds nothing. */
  logins: readonly DeviceListLogin[]
  /** EXP-1600: the clock the renewal reminder reads (ISO). */
  now: string
}

export type DeviceAttentionItem =
  | {
      kind: `login`
      agent: string
      profileId: string
      text: string
      action: `sign_in` | null
      /** EXP-1560: the preview's status line (`copy.status`). */
      status: `needs_relogin` | `signed_out` | `limit`
    }
  | { kind: `update`; text: string; action: `update` | null }
  | { kind: `update_queued`; text: string; action: null }

export interface DeviceListRow {
  group: `online` | `offline`
  noAccount: boolean
  attention: DeviceAttentionItem[]
}

export function deviceListRow(input: DeviceListInput): DeviceListRow {
  const attention: DeviceAttentionItem[] = []
  const canSignIn = input.mine && input.online
  for (const [health, template] of [
    [`needs_relogin`, DEVICES_LIST_COPY.needsRelogin],
    [`signed_out`, DEVICES_LIST_COPY.signedOut],
  ] as const) {
    for (const login of input.logins) {
      if (login.health !== health) continue
      attention.push({
        kind: `login`,
        agent: login.agent,
        profileId: login.profileId,
        text: template.replace(`{label}`, login.label),
        action: canSignIn ? `sign_in` : null,
        status: health,
      })
    }
  }
  const dead = (login: DeviceListLogin) =>
    login.health === `needs_relogin` || login.health === `signed_out`
  for (const login of input.logins) {
    if (!login.limitHit || dead(login)) continue
    attention.push({
      kind: `login`,
      agent: login.agent,
      profileId: login.profileId,
      text: DEVICES_LIST_COPY.limitReached.replace(`{label}`, login.label),
      action: null,
      status: `limit`,
    })
  }
  // EXP-1626: a persisted login is never an item (no renewal reminder).
  if (input.mine) {
    if (input.updateQueued) {
      attention.push({ kind: `update_queued`, text: DEVICES_LIST_COPY.updateQueued, action: null })
    } else if (input.outdated && input.latest) {
      attention.push({
        kind: `update`,
        text: DEVICES_LIST_COPY.updateAvailable.replace(`{version}`, input.latest),
        action: input.server && input.online && input.registered ? `update` : null,
      })
    }
  }
  return {
    group: input.online ? `online` : `offline`,
    noAccount: input.accountsReported && input.logins.length === 0,
    attention,
  }
}

// --- #EXP-2873: A DEVICE WHOSE SIGN-IN WAS ENDED (`fixture.signedOut`) ---

export const DEVICE_SIGNED_OUT = fixture.signedOut.copy

/** The status line of a signed-out device (null = the usual line). */
export function deviceSignedOutLine(signedOut: boolean, mine: boolean): string | null {
  if (!signedOut) return null
  return mine ? DEVICE_SIGNED_OUT.own : DEVICE_SIGNED_OUT.team
}

export interface DeviceSignedOutAlertView {
  title: string
  body: string
  /** To run on the device, with a copy button. */
  command: string | null
}

/** The own device page's alert, by the device's kind (`cloud` = a cloud device). */
export function deviceSignedOutAlert(kind: string, origin: string): DeviceSignedOutAlertView {
  const { title, server, cloud, app, command } = DEVICE_SIGNED_OUT.alert
  if (kind === `server`) return { title, body: server, command: command.replace(`{origin}`, origin) }
  return { title, body: kind === `cloud` ? cloud : app, command: null }
}

// --- #EXP-2582: THE SATURATED BADGE and THE LANES SECTION (`fixture.saturated`, `fixture.lanes`) ---

export const DEVICE_SATURATED = fixture.saturated
export const DEVICE_LANES = fixture.lanes

export interface DeviceBadge {
  text: string
  variant: string
  icon: string
}

/** The card's Saturated badge: an online device whose doctor carries the `saturated` row. */
export function deviceSaturatedBadge(online: boolean, doctorKeys: readonly string[]): DeviceBadge | null {
  if (!online || !doctorKeys.includes(DEVICE_SATURATED.doctorKey)) return null
  return { text: DEVICE_SATURATED.copy.label, ...DEVICE_SATURATED.badge }
}

export type LaneEntryState = `running` | `waiting` | `free`

/** One entry of a device's `doctor.lanes` (device-doctor.json). */
export interface DeviceLaneEntry {
  class: string
  state: LaneEntryState
  owner?: string | null
  sessionId?: string | null
  since?: string | null
  place?: number | null
}

export interface DeviceLaneRow {
  title: string
  subtitle: string
  icon: string
  meta: string | null
  badge: { text: string; variant: string } | null
}

/** `{s}s` under a minute, `{m}m` under an hour, else `{h}h` (+ ` {m}m`). */
export function laneDuration(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000))
  if (seconds < 60) return `${seconds}s`
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return `${minutes}m`
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  return rest > 0 ? `${hours}h ${rest}m` : `${hours}h`
}

/** 1st, 2nd, 3rd, 4th … 11th, 12th, 13th, 21st. */
export function laneOrdinal(n: number): string {
  const tens = n % 100
  if (tens >= 11 && tens <= 13) return `${n}th`
  switch (n % 10) {
    case 1:
      return `${n}st`
    case 2:
      return `${n}nd`
    case 3:
      return `${n}rd`
    default:
      return `${n}th`
  }
}

/** The Lanes section's rows (jobs in the device's order, then the free classes) and its count. */
export function deviceLaneRows(
  lanes: readonly DeviceLaneEntry[] | null | undefined,
  now: number
): { count: number; rows: DeviceLaneRow[] } {
  if (!lanes) return { count: 0, rows: [] }
  const copy = DEVICE_LANES.copy
  const icons = DEVICE_LANES.icons
  const elapsed = (entry: DeviceLaneEntry) => laneDuration(now - (entry.since ? Date.parse(entry.since) : now))
  const jobs = lanes.filter((entry) => entry.state !== `free`)
  const free = lanes.filter((entry) => entry.state === `free`)
  const rows = [...jobs, ...free].map((entry): DeviceLaneRow => {
    if (entry.state === `running`) {
      return { title: entry.class, subtitle: entry.owner ?? ``, icon: icons.running, meta: elapsed(entry), badge: { text: copy.running, variant: `secondary` } }
    }
    if (entry.state === `waiting`) {
      return {
        title: entry.class,
        subtitle: entry.owner ?? ``,
        icon: icons.waiting,
        meta: copy.waiting.replace(`{duration}`, elapsed(entry)),
        badge: { text: laneOrdinal(entry.place ?? 1), variant: `outline` },
      }
    }
    const freeIcon = (icons.free as Record<string, string>)[entry.class] ?? icons.running
    return { title: entry.class, subtitle: copy.free, icon: freeIcon, meta: null, badge: null }
  })
  return { count: jobs.length, rows }
}
