import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

import type { DeviceAgentAccounts } from "@/db/schema"
import { accountAgent, assertAgentStays, assertRunnerVocabulary, modelAgent, modelCommand, startCli } from "./send"

// #FEED-342: an MCP start naming a claude login + `opus` (no `cli`) launched
// as codex on a codex login once the device's last used agent became codex.
// A start now decides its agent once and stores it.
const accounts: DeviceAgentAccounts = {
  claude: { signedIn: true, profiles: [{ id: `4aa18f80`, signedIn: true, email: `a@example.com` }] },
  codex: { signedIn: true, profiles: [{ id: `dd741fca`, signedIn: true, email: `a@example.com` }] },
}

describe(`startCli`, () => {
  it(`a claude login and model mean claude, whatever the device last used`, () => {
    expect(startCli({ account: `4aa18f80`, model: `opus` }, null, accounts)).toBe(`claude`)
  })

  it(`the named login decides the agent`, () => {
    expect(startCli({ account: `dd741fca` }, null, accounts)).toBe(`codex`)
    expect(startCli({ account: `dd741fca`, model: `gpt-6-luna` }, null, accounts)).toBe(`codex`)
  })

  it(`a claude model means claude, a codex model codex`, () => {
    expect(startCli({ model: `opus` }, `codex`, null)).toBe(`claude`)
    expect(startCli({ model: `gpt-6-luna` }, null, null)).toBe(`codex`)
  })

  it(`nothing named: the session it comes from, else claude (never the device default)`, () => {
    expect(startCli({}, `codex`, accounts)).toBe(`codex`)
    expect(startCli({}, null, accounts)).toBe(`claude`)
  })

  it(`refuses a login of another agent than the named one, and a mismatched model`, () => {
    expect(() => startCli({ cli: `codex`, account: `4aa18f80` }, null, accounts)).toThrow(/claude login/)
    expect(() => startCli({ account: `4aa18f80`, model: `gpt-6-luna` }, null, accounts)).toThrow(
      /Unknown claude model/
    )
  })
})

describe(`accountAgent / modelAgent`, () => {
  it(`finds the login's agent on the device`, () => {
    expect(accountAgent(accounts, `4aa18f80`)).toBe(`claude`)
    expect(accountAgent(accounts, `dd741fca`)).toBe(`codex`)
    expect(accountAgent(accounts, `nope`)).toBeNull()
    expect(accountAgent(null, `4aa18f80`)).toBeNull()
  })

  it(`maps models to their agent`, () => {
    expect(modelAgent(`opus`)).toBe(`claude`)
    expect(modelAgent(`gpt-6-luna`)).toBe(`codex`)
    expect(modelAgent(`nope`)).toBeNull()
    expect(modelAgent(undefined)).toBeNull()
  })
})

describe(`assertAgentStays`, () => {
  it(`refuses another agent's model on a running session, saying what works`, () => {
    expect(() => assertAgentStays(`codex`, { model: `opus` })).toThrow(/runs codex.*never changes/)
    expect(() => assertAgentStays(`codex`, { model: `gpt-5.6-terra` })).not.toThrow()
    expect(() => assertAgentStays(`claude`, { model: `haiku` })).not.toThrow()
    expect(() => assertAgentStays(`claude`, {})).not.toThrow()
  })
})

// Owner 2026-12-21: Sonnet is retired; a typed `/model sonnet` picks Opus (5.6)
// and a bare `sonnet` pick is no claude model any more (sendSession folds it
// before this check).
describe(`retired sonnet`, () => {
  it(`/model sonnet picks opus`, () => {
    expect(modelCommand({ sessionId: `s1`, text: `/model sonnet` } as never, false)).toMatchObject({ text: undefined, model: `opus` })
    expect(modelCommand({ sessionId: `s1`, text: `/model haiku` } as never, false)).toMatchObject({ model: `haiku` })
  })

  it(`is outside the claude vocabulary`, () => {
    expect(() => assertRunnerVocabulary({ cli: `claude`, model: `sonnet` })).toThrow(/Unknown claude model/)
    expect(modelAgent(`sonnet`)).toBeNull()
  })
})
