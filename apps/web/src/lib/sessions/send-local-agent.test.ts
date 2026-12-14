import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

import { contract } from "@exp/domain-contract"
import { assertRunnerVocabulary, isRunnerModel, RUNNER_AGENTS } from "./send"

// #EXP-2746 (phone-runner.json): a phone's `local` agent runs its
// on-device models and has no effort.
describe(`sessions.send local agent`, () => {
  it(`is a runner agent beside the coding agents`, () => {
    expect(RUNNER_AGENTS).toEqual([...contract.codingAgent.values, `local`])
  })

  it(`takes every local model, and none`, () => {
    for (const model of contract.localModel.values) {
      expect(() => assertRunnerVocabulary({ cli: `local`, model })).not.toThrow()
      expect(isRunnerModel(`local`, model)).toBe(true)
    }
    expect(() => assertRunnerVocabulary({ cli: `local` })).not.toThrow()
  })

  it(`refuses a coding model and any effort`, () => {
    expect(() => assertRunnerVocabulary({ cli: `local`, model: `opus` })).toThrow()
    expect(isRunnerModel(`local`, `opus`)).toBe(false)
    expect(() => assertRunnerVocabulary({ cli: `local`, model: `qwen3.5-2b`, effort: `high` })).toThrow()
  })

  it(`never lets a coding agent run a local model`, () => {
    expect(() => assertRunnerVocabulary({ cli: `claude`, model: `qwen3.5-2b` })).toThrow()
  })
})
