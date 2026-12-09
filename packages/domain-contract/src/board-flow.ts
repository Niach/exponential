// #EXP-2583 (fixtures/board-flow.json): a board's weekly issue flow
// (inflow, closure, open). The fixture is the contract.
import fixture from "../fixtures-runtime/board-flow.json" with { type: "json" }

export const BOARD_FLOW = fixture as { defaultWeeks: number; maxWeeks: number }

export interface FlowIssue {
  createdAt: string
  /** Set when it reached done or cancelled (issues.completed_at). */
  completedAt: string | null
}

export interface FlowWeek {
  /** Monday 00:00 UTC, ISO date (yyyy-mm-dd). */
  weekStart: string
  created: number
  closed: number
  /** Open at the week's end (the current week: now). */
  open: number
}

const DAY = 24 * 60 * 60 * 1000

/** Monday 00:00 UTC of the week holding `at`. */
export function weekStartOf(at: number): number {
  const day = new Date(at)
  const midnight = Date.UTC(day.getUTCFullYear(), day.getUTCMonth(), day.getUTCDate())
  return midnight - ((day.getUTCDay() + 6) % 7) * DAY
}

/** The last `weeks` weeks up to and including the one holding `now`, oldest first. */
export function boardFlow(issues: readonly FlowIssue[], now: string, weeks: number = BOARD_FLOW.defaultWeeks): FlowWeek[] {
  const count = Math.max(1, Math.min(BOARD_FLOW.maxWeeks, Math.floor(weeks)))
  const nowMs = Date.parse(now)
  const current = weekStartOf(nowMs)
  const rows = issues.map((issue) => ({
    created: Date.parse(issue.createdAt),
    completed: issue.completedAt ? Date.parse(issue.completedAt) : null,
  }))
  const out: FlowWeek[] = []
  for (let i = count - 1; i >= 0; i -= 1) {
    const start = current - i * 7 * DAY
    const end = Math.min(start + 7 * DAY, nowMs)
    const within = (at: number) => at >= start && at < start + 7 * DAY && at <= nowMs
    out.push({
      weekStart: new Date(start).toISOString().slice(0, 10),
      created: rows.filter((row) => within(row.created)).length,
      closed: rows.filter((row) => row.completed !== null && within(row.completed)).length,
      open: rows.filter((row) => row.created < end && (row.completed === null || row.completed >= end)).length,
    })
  }
  return out
}
