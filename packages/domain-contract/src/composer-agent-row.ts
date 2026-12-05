// S-3 (owner 2026-10-28): the New-chat composer's AGENT ROW. Pure and locked
// by `fixtures/composer-home.json` `agentRow.cases`, replayed by desktop
// `domain::composer_agent_row`, iOS ExpCore `ComposerAgentRow.swift` and
// Android `domain/ComposerAgentRow.kt`. The fixture's `$comment` holds the
// rules; this is the reference.

import fixture from "../fixtures-runtime/composer-home.json" with { type: "json" }
import { orderedAgents, type AgentRoleLike } from "./agent-settings"

export const COMPOSER_AGENT_ROW = fixture.agentRow
/** The dotted circle's id (Temporary session = a normal session). */
export const TEMPORARY_PICK: string = fixture.agentRow.temporaryId

export interface ComposerAgentRowAgent extends AgentRoleLike {
  id: string
  name: string
  sortOrder: number
}

export interface ComposerAgentRowState<T extends ComposerAgentRowAgent> {
  /** The circles in order: the agents, then the dotted circle. */
  agents: T[]
  /** Option ids in order, `TEMPORARY_PICK` last. */
  options: string[]
  /** The selected option id (never empty). */
  selected: string
  /** The picked agent, null = Temporary session. */
  agent: T | null
  /** The label line over the circles. */
  label: string
}

/** The row for a viewer: `picked` = the last tap (null/unknown = the default). */
export function composerAgentRow<T extends ComposerAgentRowAgent>(input: {
  agents: T[]
  me: string | null | undefined
  picked: string | null | undefined
}): ComposerAgentRowState<T> {
  const agents = orderedAgents(input.agents, input.me)
  const options = [...agents.map((agent) => agent.id), TEMPORARY_PICK]
  const fallback = agents.find((agent) => agent.role === `assistant`)?.id ?? TEMPORARY_PICK
  const selected = input.picked && options.includes(input.picked) ? input.picked : fallback
  const agent = agents.find((candidate) => candidate.id === selected) ?? null
  const label = agent ? fixture.agentRow.copy.to.replace(`{name}`, () => agent.name) : fixture.agentRow.copy.temporary
  return { agents, options, selected, agent, label }
}

/** The row's agents that wear their team's mark (`agentRow.teamMarkCases`,
 *  #EXP-2136): another team's agent has the same name. Ids in row order. */
export function composerAgentTeamMarks(
  agents: readonly { id: string; name: string; teamId: string; role?: string | null }[]
): string[] {
  const key = (name: string) => name.trim().toLowerCase()
  const team = agents.filter((agent) => agent.role !== `assistant`)
  return team
    .filter((agent) => team.some((other) => other.teamId !== agent.teamId && key(other.name) === key(agent.name)))
    .map((agent) => agent.id)
}

/** The pick a page mount starts on (`agentRow.seedCases`): a seed with a
 *  subject (issues, a prompt, a device) is a LAUNCH, so the row starts on
 *  Temporary session and the subject stays the headline; anything else =
 *  null (the default). */
export function seedPick(seed: {
  issueIds?: readonly string[]
  promptId?: string | null
  deviceId?: string | null
}): string | null {
  return (seed.issueIds?.length ?? 0) > 0 || seed.promptId || seed.deviceId ? TEMPORARY_PICK : null
}

/** The pick after the composer's subject changed (`agentRow.subjectCases`):
 *  an issue or prompt subject is a launch, so the row follows to Temporary
 *  session; any other subject keeps `current`. */
export function pickForSubject(
  subject: `issues` | `prompt` | string | null | undefined,
  current: string | null
): string | null {
  return subject === `issues` || subject === `prompt` ? TEMPORARY_PICK : current
}

/** The composer's subject as the pick rules read it. */
export type ComposerSubjectValue =
  | { kind: `issues`; ids: readonly string[] }
  | { kind: `prompt`; id: string }
  | null

/** The subject after a tap on the row (`agentRow.pickCases`, EXP-1450): a
 *  pick NEVER drops issue chips (a picked agent gets them forwarded); only a
 *  prompt goes when an AGENT is picked (a prompt starts a new root). */
export function subjectAfterPick<S extends ComposerSubjectValue>(subject: S, pick: string): S | null {
  if (pick !== TEMPORARY_PICK && subject?.kind === `prompt`) return null
  return subject
}
