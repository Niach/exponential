import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { issueEvents, issues, sessions } from "@/db/schema"
import type { IssueEventType } from "@/lib/domain"
import { emitIssueEventInTx, emitIssueUpdatedInTx, type EmitEventArgs } from "@/lib/events"
import { onIssueAssignedInTx } from "@/lib/agents/assignment"
import type { IssueEventOrigin } from "@/lib/integrations/event-origin"

type Tx = Parameters<Parameters<typeof db.transaction>[0]>[0]

// SERVER-ONLY (NEW-2: it emits the team events): a client module must never
// import it; the pure relation helpers live in `lib/issue-relations-pure.ts`.
//
// Record an issue activity-log event (D9). Called INSIDE the mutation's
// transaction so the event is atomic with the change it describes — and so
// agent/MCP-driven mutations emit events too. team_id is also
// trigger-denormalized from issue→board; we pass the known value to satisfy
// the NOT NULL insert. board_id is resolved via a subselect from the issue
// (also trigger-denormalized) so callers don't need to chat it through.
export async function recordIssueEvent(
  tx: Tx,
  args: {
    issueId: string
    teamId: string
    actorUserId: string | null
    type: IssueEventType
    payload?: Record<string, unknown> | null
    origin?: IssueEventOrigin
    /** #EXP-2677: the caller emits ONE `issue.updated` for its whole write
     *  (`finalizeIssueUpdateInTx`); this field change emits none itself. */
    deferUpdated?: boolean
  }
): Promise<void> {
  await tx.insert(issueEvents).values({
    issueId: args.issueId,
    teamId: args.teamId,
    boardId: sql`(select ${issues.boardId} from ${issues} where ${issues.id} = ${args.issueId})`,
    actorUserId: args.actorUserId,
    type: args.type,
    payload: args.payload ?? null,
    viaMcp: args.origin?.viaMcp ?? false,
    sessionId: args.origin?.sessionId ?? null,
    // #EXP-1383: the acting agent. Resolved by the caller (tRPC: the
    // caller's own session, verified); an internal writer that passes only a
    // (verified) session id gets that session's root agent.
    actorAgentId:
      args.origin?.agentId !== undefined
        ? args.origin.agentId
        : args.origin?.sessionId
          ? sql`(select coalesce(r.agent_id, r.started_by_agent_id) from ${sessions} s join ${sessions} r on r.id = s.root_id where s.id = ${args.origin.sessionId})`
          : null,
  })
  const emittedBy: EmitEventArgs[`emittedBy`] = args.origin?.sessionId
    ? { sessionId: args.origin.sessionId }
    : args.actorUserId
      ? { userId: args.actorUserId }
      : { server: true }
  // #EXP-2677: label moves and field changes are team events too.
  if (args.type === `label_added` || args.type === `label_removed`) {
    const labelId = (args.payload ?? {}).labelId
    if (typeof labelId === `string`) {
      await emitIssueEventInTx(tx, {
        issueId: args.issueId,
        teamId: args.teamId,
        name: args.type === `label_added` ? `label.added` : `label.removed`,
        payload: { labelId },
        emittedBy,
      })
    }
    return
  }
  const change = args.deferUpdated ? null : fieldChange(args.type, args.payload ?? {})
  if (change) {
    await emitIssueUpdatedInTx(tx, { issueId: args.issueId, teamId: args.teamId, ...change, emittedBy })
  }
  // #EXP-1383: a new assignee (person or agent) emits `issue.assigned`; an
  // agent assignee is nudged in the assigner's conversation.
  if (args.type === `assignee_changed`) {
    const payload = args.payload ?? {}
    const to = (payload.to as string | null | undefined) ?? null
    const toAgentId = (payload.toAgentId as string | null | undefined) ?? null
    const from = (payload.from as string | null | undefined) ?? null
    const fromAgentId = (payload.fromAgentId as string | null | undefined) ?? null
    if ((to && to !== from) || (toAgentId && toAgentId !== fromAgentId)) {
      await onIssueAssignedInTx(tx, {
        issueId: args.issueId,
        teamId: args.teamId,
        actorUserId: args.actorUserId,
        origin: args.origin,
        assigneeId: to,
        assigneeAgentId: toAgentId,
      })
    }
    return
  }
  // NEW-2: the builtin team events `issue.created` / `issue.status_changed`
  // ride the same write (every path that records the activity emits them).
  if (args.type !== `created` && args.type !== `status_changed`) return
  await emitIssueEventInTx(tx, {
    issueId: args.issueId,
    teamId: args.teamId,
    name: args.type === `created` ? `issue.created` : `issue.status_changed`,
    payload: args.type === `status_changed` ? (args.payload ?? {}) : {},
    emittedBy,
  })
}

/** #EXP-2677: the before/after of a single recorded field change, for the
 *  writers that record one outside `finalizeIssueUpdateInTx` (PR sync,
 *  status deletes, board moves). */
function fieldChange(
  type: IssueEventType,
  p: Record<string, unknown>
): { before: Record<string, unknown>; after: Record<string, unknown> } | null {
  switch (type) {
    case `status_changed`:
      return { before: { statusId: p.fromStatusId ?? null }, after: { statusId: p.toStatusId ?? null } }
    case `assignee_changed`:
      return {
        before: { assigneeId: p.from ?? null, assigneeAgentId: p.fromAgentId ?? null },
        after: { assigneeId: p.to ?? null, assigneeAgentId: p.toAgentId ?? null },
      }
    case `priority_changed`:
      return { before: { priority: p.from ?? null }, after: { priority: p.to ?? null } }
    case `estimate_changed`:
      return { before: { estimate: p.from ?? null }, after: { estimate: p.to ?? null } }
    case `title_changed`:
      return { before: { title: p.from ?? null }, after: { title: p.to ?? null } }
    case `board_moved`:
      return { before: { boardId: p.fromBoardId ?? null }, after: { boardId: p.toBoardId ?? null } }
    default:
      return null
  }
}
