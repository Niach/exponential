// #EXP-2583 (fixtures/issue-origin.json): who created an issue, derived on
// read for the MCP issue rows. The fixture is the contract.
import fixture from "../fixtures/issue-origin.json" with { type: "json" }

export const ISSUE_CREATED_VIA = fixture.values as readonly IssueCreatedVia[]
export type IssueCreatedVia = `user` | `session` | `assistant` | `agent` | `widget`

export interface IssueOriginInput {
  /** The stored `issues.source`. */
  source: string
  /** The session of the issue's `created` event (null = none). */
  sessionId: string | null
  /** The role of `issues.creator_agent_id` (null = no acting agent). */
  creatorAgentRole: `agent` | `assistant` | null
  /** That session is the creating agent's own conversation root. */
  sessionIsAgentRoot: boolean
}

export function issueCreatedVia(input: IssueOriginInput): IssueCreatedVia {
  if (input.source === `widget`) return `widget`
  if (!input.sessionId) return `user`
  if (input.creatorAgentRole === `assistant` && input.sessionIsAgentRoot) return `assistant`
  if (input.creatorAgentRole === `agent`) return `agent`
  return `session`
}
