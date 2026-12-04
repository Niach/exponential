// #EXP-2370 (for #EXP-2288): THE weekly limit bar of the Exponential AI
// account, inside the composer's usage overlay ×4, and the inline Alert over
// the composer once the week is used up. Pure and locked by
// `fixtures/weekly-usage.json` (its `$comment` holds the rules); replayed by
// desktop `domain::weekly_usage`, iOS ExpCore `WeeklyUsage.swift` and Android
// `domain/WeeklyUsage.kt`. This is the reference.

import fixture from "../fixtures-runtime/weekly-usage.json" with { type: "json" }

export const WEEKLY_USAGE = fixture
export const WEEKLY_USAGE_COPY = fixture.copy
export const WEEKLY_USAGE_TEST_IDS = fixture.testIds

const WEEK_MS = 7 * 24 * 60 * 60 * 1000
const WEEKDAYS = [`Sun`, `Mon`, `Tue`, `Wed`, `Thu`, `Fri`, `Sat`] as const

export type WeeklyTier = `s` | `m`
export type WeeklySeverity = `normal` | `warning` | `danger`
export type WeeklyActionId = `upgrade` | `ownAccount`

export interface WeeklyModelUse {
  /** The gateway's model id (stable: keys the slice). */
  id: string
  /** Its display name, as the gateway names it. */
  label: string
  /** Units used in the window the figures belong to. */
  used: number
}

export interface WeeklyUsageFeed {
  /** The person's tier; anything else reads as `m` (no upgrade offered). */
  tier: string | null
  /** This session's turns run on the Exponential AI account (the gateway).
   *  False = an own Claude / Codex login: it is never walled by this. */
  gateway: boolean
  /** The plan's anchor: the windows are the 7-day steps from it. */
  periodStart: string
  usage: {
    /** The start of the window these figures were counted in. */
    windowStart: string
    /** The week's allowance in the same units as `used`. */
    limit: number
    models: WeeklyModelUse[]
  } | null
}

export interface WeeklyUsageInput {
  /** ISO now. */
  now: string
  /** The viewer's offset from UTC in minutes (CET = 60), for the reset line. */
  utcOffsetMinutes: number
  feed: WeeklyUsageFeed | null
}

export interface WeeklyBarSlice {
  key: string
  tone: string
  /** Percent of the WHOLE track (two decimals), clipped so the slices never
   *  pass 100. */
  percent: number
}

export interface WeeklyModelRow {
  key: string
  label: string
  tone: string
  /** Its share of what was used this week, `72%`; the rows sum to 100%. */
  share: string
}

export interface WeeklyAlert {
  title: string
  /** The reset line under the title (M only), else null. */
  detail: string | null
  actions: { id: WeeklyActionId; label: string }[]
}

export interface WeeklyUsageView {
  title: string
  percent: number
  headline: string
  severity: WeeklySeverity
  bar: WeeklyBarSlice[]
  rows: WeeklyModelRow[]
  resetsAt: string
  resets: string
  blocked: boolean
  alert: WeeklyAlert | null
  sendDisabled: boolean
}

/** The window holding `now`: the 7-day step from `periodStart` (floor, so a
 *  `now` before the anchor lands in the week before it). */
export function weeklyWindow(periodStart: string, now: string): { start: number; end: number } {
  const anchor = Date.parse(periodStart)
  const at = Date.parse(now)
  const k = Math.floor((at - anchor) / WEEK_MS)
  const start = anchor + k * WEEK_MS
  return { start, end: start + WEEK_MS }
}

/** `Resets Mon 09:00` in the viewer's local time. */
export function resetsLine(resetsAtMs: number, utcOffsetMinutes: number): string {
  const local = new Date(resetsAtMs + utcOffsetMinutes * 60_000)
  const day = WEEKDAYS[local.getUTCDay()]
  const hh = String(local.getUTCHours()).padStart(2, `0`)
  const mm = String(local.getUTCMinutes()).padStart(2, `0`)
  return WEEKLY_USAGE_COPY.resets.replace(`{day}`, day).replace(`{time}`, `${hh}:${mm}`)
}

/** Largest remainder: integer shares of `values` summing to exactly 100
 *  (ties to the earlier entry). */
function largestRemainder(values: number[]): number[] {
  const total = values.reduce((sum, value) => sum + value, 0)
  if (total <= 0) return values.map(() => 0)
  const raw = values.map((value) => (value * 100) / total)
  const floors = raw.map((value) => Math.floor(value))
  let left = 100 - floors.reduce((sum, value) => sum + value, 0)
  const order = raw
    .map((value, index) => ({ index, rest: value - Math.floor(value) }))
    .sort((a, b) => b.rest - a.rest || a.index - b.index)
  for (const { index } of order) {
    if (left <= 0) break
    floors[index] += 1
    left -= 1
  }
  return floors
}

function round2(value: number): number {
  return Math.round(value * 100) / 100
}

export function weeklySeverity(percent: number): WeeklySeverity {
  if (percent >= fixture.thresholds.danger) return `danger`
  if (percent >= fixture.thresholds.warning) return `warning`
  return `normal`
}

/** THE view: null = nothing to draw (no plan feed, no figures, no limit). */
export function weeklyUsageView(input: WeeklyUsageInput): WeeklyUsageView | null {
  const feed = input.feed
  if (!feed || !feed.usage) return null
  const { limit } = feed.usage
  if (!Number.isFinite(limit) || limit <= 0) return null
  const window = weeklyWindow(feed.periodStart, input.now)
  // Figures counted in an older window belong to a week that is over.
  const current = Date.parse(feed.usage.windowStart) >= window.start
  const models = (current ? feed.usage.models : [])
    .filter((model) => Number.isFinite(model.used) && model.used > 0)
    .slice()
    .sort((a, b) => b.used - a.used || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
  const used = models.reduce((sum, model) => sum + model.used, 0)
  const blocked = used >= limit
  let percent: number
  if (blocked) percent = 100
  else if (used <= 0) percent = 0
  else percent = Math.min(99, Math.max(1, Math.floor((used * 100) / limit)))
  const tones = fixture.tones
  const toneAt = (index: number) => tones[index] ?? `neutral`
  let room = 100
  const bar: WeeklyBarSlice[] = models.map((model, index) => {
    const width = Math.min(room, round2((model.used * 100) / limit))
    room = round2(room - width)
    return { key: model.id, tone: toneAt(index), percent: width }
  })
  const shares = largestRemainder(models.map((model) => model.used))
  const rows: WeeklyModelRow[] = models.map((model, index) => ({
    key: model.id,
    label: model.label,
    tone: toneAt(index),
    share: `${shares[index]}%`,
  }))
  const resets = resetsLine(window.end, input.utcOffsetMinutes)
  const walled = blocked && feed.gateway
  const small = feed.tier === `s`
  const alert: WeeklyAlert | null = walled
    ? {
        title: WEEKLY_USAGE_COPY.alertTitle,
        detail: small ? null : resets,
        actions: [
          ...(small ? [{ id: `upgrade` as const, label: WEEKLY_USAGE_COPY.upgrade }] : []),
          { id: `ownAccount` as const, label: WEEKLY_USAGE_COPY.ownAccount },
        ],
      }
    : null
  return {
    title: WEEKLY_USAGE_COPY.title,
    percent,
    headline: `${percent}%`,
    severity: weeklySeverity(percent),
    bar,
    rows,
    resetsAt: new Date(window.end).toISOString(),
    resets,
    blocked,
    alert,
    sendDisabled: walled,
  }
}
