// #VAPP-347 (event core P4, @exp/eengine fixtures/express-events.json EMIT):
// every committed record write of an app is one `app.<slug>.record.<op>`
// event on the team log, ids only (`RECORD_EVENT_SCHEMA`: the row is read
// under its own policy, a payload syncs to the whole team). Emitted in the
// write's transaction AFTER the records role is reset (`asEapps`), so the
// row, its seq and its NOTIFY land with the write or not at all. The event
// is what fires the app's record automations and handlers (`app-events.ts`).
import { recordEventName, type RecordOp } from "@exp/eengine/express-events"
import type { Tx } from "@/lib/sessions/tx"
import { causingSessionId } from "@/lib/apps/automation-scope"
// #VAPP-349: static, so the event graph (sessions, triggers, watches) loads
// with this module, never inside a record write's transaction (a cold load
// there held the write's locks and txid open for seconds). The graph does
// not import this file back (no cycle).
import { emitEventInTx } from "@/lib/events"

export interface RecordLogEvent {
  /** The stored kind. */
  kind: string
  op: RecordOp
  recordId: string
}

export async function emitRecordEventsInTx(tx: Tx, app: { id: string; slug: string; teamId: string }, writes: readonly RecordLogEvent[], userId: string): Promise<void> {
  if (writes.length === 0) return
  // The session the write runs for (the MCP gate's caller): the agent loop
  // guard reads it off the row (`events.session_id`).
  const sessionId = causingSessionId()
  for (const w of writes) {
    await emitEventInTx(tx, {
      teamId: app.teamId,
      name: recordEventName(app.slug, w.op),
      payload: { appId: app.id, kind: w.kind, recordId: w.recordId },
      emittedBy: sessionId ? { sessionId } : { userId },
    })
  }
}
