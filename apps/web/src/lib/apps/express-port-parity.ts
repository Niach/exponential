// #VAPP-340 (docs/spec/apps-flag-day.md §3a `--submit`): PORT-ACTION PARITY.
// The submit pass's create/edit phases skip actions that call a port, so a
// format 7 host that could not serve the call (or mapped its args
// differently) went unnoticed. Here each action that calls a port other than
// `ui`/`seq` (`portActions`) is PLANNED on both paths with the same inputs
// (`portArgs`: a Text param gets a uuid, as a screen passes a device or
// issue id) and the Exponential calls each would make are compared
// (`callDiff`). Nothing is committed and nothing is called: format 6's
// `runAction` plan (a read's answer = null), format 7's `runExpressAction`
// with a recording gate/call (a read answers null) and a commit that writes
// nothing.
import { runAction } from "@exponential_app/eui/host"
import type { ExpressEngine } from "@exp/eengine/express"
import { PARITY_NOW, callDiff, type ParityCall } from "./express-parity"
import { runExpressAction, type ExpressApp } from "./express-run"

const isExp = (name: string) => name.startsWith(`exponential_`)

export interface PortPhase {
  action: string
  args: Record<string, unknown>
  six: { ok: boolean; error?: string; calls: ParityCall[] }
  seven: { ok: boolean; error?: string; calls: ParityCall[] }
  diff: string[]
}

/** Plan `action` on both paths and compare the calls (no commit, no call). */
export async function portParity(engine: ExpressEngine, pkg6: Record<string, unknown>, app7: ExpressApp, appId: string, me: string, action: string, args: Record<string, unknown>): Promise<PortPhase> {
  const out: PortPhase = { action, args, six: { ok: false, calls: [] }, seven: { ok: false, calls: [] }, diff: [] }
  // Format 6: the plan, each `call … result` answered null as it pends.
  const results: Record<string, unknown> = {}
  const reads: ParityCall[] = []
  for (let i = 0; i <= 32; i++) {
    const planned = runAction(pkg6, action, args, { data: {}, me, now: Date.parse(PARITY_NOW), results })
    if (`error` in planned) {
      out.six.error = planned.error
      break
    }
    if (`pending` in planned) {
      if (isExp(planned.pending.name)) reads.push({ name: planned.pending.name, args: planned.pending.args })
      results[planned.pending.result] = null
      continue
    }
    out.six = { ok: true, calls: [...reads, ...planned.plan.calls.filter((c) => isExp(c.name))] }
    break
  }
  // Format 7: the web host's runner, gate allowing, calls recorded, a read answering null.
  const calls: ParityCall[] = []
  const ran = await runExpressAction(app7, appId, action, args, {
    engine,
    rows: [],
    commit: async () => undefined,
    ui: () => undefined,
    failed: () => undefined,
    gate: async () => null,
    call: async (c) => {
      calls.push({ name: c.function, args: c.args })
      return null
    },
    device: `express-check`,
    now: () => new Date(PARITY_NOW),
  })
  out.seven = `error` in ran ? { ok: false, error: ran.error, calls } : { ok: true, calls }
  if (out.six.ok !== out.seven.ok) out.diff.push(`outcome: format 6 ${out.six.ok ? `planned` : `refused (${out.six.error})`} ≠ format 7 ${out.seven.ok ? `committed` : `refused (${out.seven.error})`}`)
  if (out.six.ok && out.seven.ok) out.diff.push(...callDiff(out.six.calls, out.seven.calls))
  return out
}
