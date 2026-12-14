import phoneRunnerFixture from "../fixtures/phone-runner.json" with { type: "json" }
import { describe, expect, it } from "bun:test"
import { contract } from "./index"
import {
  activeLocalModel,
  holdReason,
  holdStatus,
  installedLocalModels,
  LOCAL_AGENT,
  LOCAL_AGENT_LABEL,
  localModelLabel,
  type PhoneConditions,
  type RunnerLimits,
} from "./phone-runner"

describe(`phone-runner.json (#EXP-2746)`, () => {
  for (const testCase of phoneRunnerFixture.holdCases) {
    it(`holdCases: ${testCase.name}`, () => {
      expect(holdReason(testCase.limits as RunnerLimits, testCase.conditions as PhoneConditions)).toBe(
        testCase.expected as ReturnType<typeof holdReason>
      )
    })
  }

  it(`labels the agent and every contract model`, () => {
    expect(contract.localAgent.values).toEqual([LOCAL_AGENT])
    expect(LOCAL_AGENT_LABEL).toBe(phoneRunnerFixture.agentLabel)
    for (const id of contract.localModel.values) {
      expect(localModelLabel(id)).toBe((phoneRunnerFixture.modelLabels as Record<string, string>)[id]!)
    }
    expect(localModelLabel(`qwen9`)).toBe(`qwen9`)
  })

  it(`every hold has its status line`, () => {
    expect(holdStatus(`tooHot`)).toBe(phoneRunnerFixture.statusCopy.holds.tooHot)
  })

  it(`reads the installed local models off a models report`, () => {
    const models = {
      items: [
        { id: `voice.stt`, state: `installed` },
        { id: `llm.qwen3.5-0.8b`, state: `installed` },
        { id: `llm.qwen3.5-2b`, state: `installed`, active: true },
        { id: `llm.other`, state: `downloading` },
      ],
    }
    expect(installedLocalModels(models)).toEqual([`qwen3.5-0.8b`, `qwen3.5-2b`])
    expect(activeLocalModel(models)).toBe(`qwen3.5-2b`)
    expect(activeLocalModel({ items: [{ id: `llm.qwen3.5-0.8b`, state: `installed` }] })).toBe(`qwen3.5-0.8b`)
    expect(activeLocalModel(null)).toBeNull()
  })
})
