import { describe, expect, it } from "vitest"
import fixture from "../fixtures/agent-memory.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }
import {
  AGENT_MEMORY_TYPES,
  decideArchive,
  decideUpsert,
  diffMemoryDir,
  launchMemories,
  parseMemoryFile,
  renderMemoryFile,
  renderMemoryIndex,
  type AgentMemoryFile,
  type AgentMemoryRow,
  type UpsertMode,
} from "./agent-memory"

type Spelled = string | { prefix: string; repeat: string; times: number }
const spell = (text: Spelled) => (typeof text === `string` ? text : text.prefix + text.repeat.repeat(text.times))

describe(`agent-memory.json (part of #EXP-2584)`, () => {
  it(`the types are the contract's`, () => {
    expect([...AGENT_MEMORY_TYPES]).toEqual(contract.agentMemoryType.values)
  })
  it.each(fixture.renderCases)(`render: $name`, ({ memory, expected, roundTrip }) => {
    const file = memory as AgentMemoryFile
    expect(renderMemoryFile(file)).toBe(expected)
    expect(parseMemoryFile(`${file.name}.md`, expected)).toEqual({ ok: true, memory: roundTrip })
  })
  it.each(fixture.parseCases)(`parse: $name`, ({ file, text, expected }) => {
    expect(parseMemoryFile(file, spell(text as Spelled))).toEqual(expected)
  })
  it.each(fixture.launchCases)(`launch: $name`, ({ rows, expected }) => {
    expect(launchMemories(rows as AgentMemoryRow[]).map((row) => row.id)).toEqual(expected)
  })
  it.each(fixture.indexCases)(`index: $name`, ({ memories, expected }) => {
    expect(renderMemoryIndex(memories as AgentMemoryFile[])).toBe(expected)
  })
  it.each(fixture.diffCases)(`diff: $name`, ({ written, dir, expected }) => {
    expect(diffMemoryDir(written as Record<string, string>, dir as Record<string, string>)).toEqual(expected)
  })
  it.each(fixture.upsertCases)(`upsert: $name`, ({ rows, write, run, mode, expected }) => {
    expect(
      decideUpsert(rows as AgentMemoryRow[], write as AgentMemoryFile & { writtenAt: string }, run, mode as UpsertMode)
    ).toEqual(expected)
  })
  it.each(fixture.archiveCases)(`archive: $name`, ({ rows, memory, writtenAt, expected }) => {
    expect(decideArchive(rows as AgentMemoryRow[], memory, writtenAt)).toEqual(expected)
  })
})
