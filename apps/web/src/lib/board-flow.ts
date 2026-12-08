import { and, gte, inArray, isNull, or } from "drizzle-orm"
import { BOARD_FLOW, boardFlow, weekStartOf, type FlowWeek } from "@exp/domain-contract/board-flow"
import { db } from "@/db/connection"
import { issues } from "@/db/schema"

// #EXP-2583 (domain-contract fixtures/board-flow.json): the weekly flow of
// boards, read by MCP `boards {op: "flow"}` and tRPC `boards.flow` (the Flow
// page ×4). Only rows that can count are read: not trashed, and open at the
// window's start or later.

export function clampFlowWeeks(weeks: number | null | undefined): number {
  return Math.max(1, Math.min(BOARD_FLOW.maxWeeks, Math.floor(weeks ?? BOARD_FLOW.defaultWeeks)))
}

export async function loadBoardFlows(
  boardIds: readonly string[],
  weeks: number | null | undefined,
  now: Date = new Date()
): Promise<Map<string, FlowWeek[]>> {
  const span = clampFlowWeeks(weeks)
  const since = new Date(weekStartOf(now.getTime()) - (span - 1) * 7 * 24 * 60 * 60 * 1000)
  const rows = boardIds.length
    ? await db
        .select({ boardId: issues.boardId, createdAt: issues.createdAt, completedAt: issues.completedAt })
        .from(issues)
        .where(
          and(
            inArray(issues.boardId, [...boardIds]),
            isNull(issues.deletedAt),
            or(isNull(issues.completedAt), gte(issues.completedAt, since))
          )
        )
    : []
  const iso = now.toISOString()
  const out = new Map<string, FlowWeek[]>()
  for (const id of boardIds) {
    out.set(
      id,
      boardFlow(
        rows
          .filter((row) => row.boardId === id)
          .map((row) => ({ createdAt: row.createdAt.toISOString(), completedAt: row.completedAt?.toISOString() ?? null })),
        iso,
        span
      )
    )
  }
  return out
}
