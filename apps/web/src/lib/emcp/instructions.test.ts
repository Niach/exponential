import { describe, expect, it } from "vitest"
import { mcpServerInstructions } from "./instructions"

// #EXP-2631: a launched session's variant is the opening, the delete rule
// and its close-out; the runbook (crates/coding/src/runbook.md) says the
// rest (show, results, @email, report_bug). Outside clients keep it all.

const base = {
  inSession: true,
  unattended: false,
  agent: false,
  reportBug: true,
}

describe(`mcpServerInstructions — in a session vs outside`, () => {
  it(`keeps a launched session's variant to the opening, the delete rule and the close-out`, () => {
    for (const gates of [base, { ...base, unattended: true }, { ...base, agent: true }]) {
      const text = mcpServerInstructions(gates)
      expect(text.split(`\n\n`)).toHaveLength(3)
      expect(Buffer.byteLength(text)).toBeLessThan(720)
      for (const said of [`exponential_show`, `Show your work`, `~/`, `report_bug`, `exponential_sessions_send is the one session verb`]) {
        expect(text, said).not.toContain(said)
      }
    }
  })

  it(`spells the verb, the registry and report_bug out to an outside client, and never showing`, () => {
    const text = mcpServerInstructions({ ...base, inSession: false })
    expect(text).not.toContain(`exponential_show`)
    expect(text).toContain(`exponential_sessions_send is the one session verb`)
    expect(text).toContain(`exponential_mcp_servers, never .mcp.json`)
    expect(text).toContain(`report_bug`)
    expect(text).not.toContain(`op: "end"`)
  })
})
