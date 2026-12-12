import { describe, expect, it } from "vitest"
import { agentDefaultsWrite, agentRunner, withAgentRunner } from "./runner"

// #EXP-2715: the legacy runner columns are gone; the clients' legacy fields
// map onto `agents.defaults` and are answered back from it.
describe(`agent runner picks (#EXP-2715)`, () => {
  it(`a write naming the legacy fields lands in defaults; unnamed ones are kept`, () => {
    expect(agentDefaultsWrite(null, { deviceId: `dev-1`, cli: `claude`, account: null, model: null })).toEqual({
      deviceId: `dev-1`,
      cli: `claude`,
      account: null,
      model: null,
    })
    const current = { deviceId: `dev-1`, cli: `claude`, account: `home`, model: `opus` }
    expect(agentDefaultsWrite(current, { account: `work` })).toEqual({ ...current, account: `work` })
    expect(agentDefaultsWrite(current, { deviceId: `dev-2` })).toEqual({ ...current, deviceId: `dev-2` })
  })

  it(`an empty device = none`, () => {
    expect(agentDefaultsWrite({ deviceId: `dev-1` }, { deviceId: `` }).deviceId).toBeNull()
    expect(agentRunner({ defaults: { deviceId: null } }).deviceId).toBe(``)
    expect(agentRunner(null)).toEqual({ deviceId: ``, cli: null, account: null, model: null })
  })

  it(`answers the legacy fields from defaults`, () => {
    const row = { id: `a`, defaults: { deviceId: `dev-1`, cli: `codex`, account: null, model: `gpt` } }
    expect(withAgentRunner(row)).toEqual({ ...row, deviceId: `dev-1`, cli: `codex`, account: null, model: `gpt` })
  })
})
