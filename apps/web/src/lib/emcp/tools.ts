// The Exponential MCP tool registry (EXP-988's per-operation tools, the ops
// the nouns route to, lib/emcp/nouns.ts). #EXP-2407: one module per tool
// group under tool-groups/, composed here in registration order;
// tool-surface.test.ts pins the surface they register.
import type { McpServer } from "@modelcontextprotocol/server"
import { ALL_MCP_TOOL_GATES, type McpToolGates } from "./gates"
import type { McpUser } from "./server"
import type { McpAccess } from "./scope"
import { createToolScope } from "./tool-groups/scope"
import { registerTeamBoardTools } from "./tool-groups/teams-boards"
import { registerIssueTools } from "./tool-groups/issues"
import { registerTrackerTools } from "./tool-groups/tracker"
import { registerSessionTools } from "./tool-groups/sessions"
import { registerPullRequestTools } from "./tool-groups/pull-requests"
import { registerDeviceTools } from "./tool-groups/devices"
import { registerFollowTools } from "./tool-groups/follow"
import { registerTeamTools } from "./tool-groups/team"
import { registerLibraryTools } from "./tool-groups/library"
import { registerAppTools } from "./tool-groups/apps"
import { registerAgentTools } from "./tool-groups/agents"
import { registerAdminTools } from "./tool-groups/admin"
import { registerUploadTools } from "./tool-groups/uploads"

export {
  caller,
  REPOSITORY_CI_CONFIGURED_EVENT,
  QUIET_RESULT,
  SHOW_CARD_ROOT_ERROR,
  SHOW_TEXT_ONLY_ERROR,
  showSurfaceProblem,
  showSurfaceLinkProblem,
  SHOW_INLINE_ONLY_ERROR,
} from "./tool-groups/shared"

export function registerExponentialTools(
  server: McpServer,
  user: McpUser,
  request: Request,
  access: McpAccess,
  // EXP-637: the `sessions` row this MCP request runs inside, parsed
  // from the launcher-injected X-Exp-Session-Id header. Null for every caller
  // that is not a launched agent.
  sessionId: string | null = null,
  // EXP-660: which conditional tool families register for this caller
  // (resolved per request by the route). Defaults to everything so tests and
  // the context budget see the whole surface.
  gates: McpToolGates = ALL_MCP_TOOL_GATES
) {
  const scope = createToolScope(server, user, request, access, sessionId, gates)
  registerTeamBoardTools(scope)
  registerIssueTools(scope)
  registerTrackerTools(scope)
  registerSessionTools(scope)
  registerPullRequestTools(scope)
  registerDeviceTools(scope)
  registerFollowTools(scope)
  registerTeamTools(scope)
  registerLibraryTools(scope)
  registerAppTools(scope)
  registerAgentTools(scope)
  registerAdminTools(scope)
  registerUploadTools(scope)
}
