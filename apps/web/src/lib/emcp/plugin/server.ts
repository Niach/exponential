// #EXP-1153: the MCP server of `/api/mcp/plugin`, the endpoint Exponential's
// ChatGPT/Codex plugin connects to (packages/chatgpt-plugin/mcp.json). It
// registers ONLY the plugin's tools (plugin/tools.ts), so a call to anything
// else is an unknown tool, whatever the token. No views, no skills, no tasks
// or events: the plugin is the tracker's plain tools.
import { McpServer } from "@modelcontextprotocol/server"
import { idResolver, resolveIdArgs } from "@/lib/emcp/id-resolve"
import type { ToolProvider } from "@/lib/emcp/gate"
import { collectLegacyTools } from "@/lib/emcp/nouns"
import { NO_CLIENT, withEmcpContext, type EmcpContext } from "@/lib/emcp/request-context"
import type { McpToolGates } from "@/lib/emcp/gates"
import type { McpAccess } from "@/lib/emcp/scope"
import type { McpUser } from "@/lib/emcp/server"
import { PLUGIN_INSTRUCTIONS, PLUGIN_TOOLS } from "./tools"
import { pluginError, shapeResult } from "./shape"

/** Never inside a session: the plugin is a person's chat. */
const OUTSIDE_SESSION: McpToolGates = { inSession: false, unattended: false, agent: false }

type Result = { content: { type: string; text?: string }[]; isError?: boolean }

const failure = (message: string) => ({ isError: true, content: [{ type: `text` as const, text: pluginError(message) }] })

/** The issues a duplicate refusal names (packages/emcp duplicates.json
 *  `refusal` + `refusalLine`), or null for any other error. */
export function similarOf(text: string): { key: string; title: string }[] | null {
  if (!text.startsWith(`Likely a duplicate, nothing filed:`)) return null
  const rows = [...text.matchAll(/^- ([A-Za-z][A-Za-z0-9]*-\d+) (.*) \(distance [\d.]+\)$/gm)].map((m) => ({ key: m[1]!, title: m[2]! }))
  return rows.length > 0 ? rows : null
}

function textOf(result: Result): string {
  return result.content.find((block) => block.type === `text`)?.text ?? ``
}

export function createPluginMcpServer(
  user: McpUser,
  request: Request,
  access: McpAccess,
  context: EmcpContext = { client: NO_CLIENT, principal: { userId: user.id, grant: `member` } }
): McpServer {
  const server = new McpServer({ name: `exponential`, version: `1.0.0` }, { instructions: PLUGIN_INSTRUCTIONS })
  registerPluginTools(server, user, request, access, context)
  return server
}

/** Registers the plugin's tools on `server` (a recorder in the tests). */
export function registerPluginTools(
  server: Pick<McpServer, `registerTool`>,
  user: McpUser,
  request: Request,
  access: McpAccess,
  context: EmcpContext = { client: NO_CLIENT, principal: { userId: user.id, grant: `member` } }
): void {
  const legacy = collectLegacyTools(user, request, access, null, OUTSIDE_SESSION)
  const ids = idResolver(user.id, access)
  for (const tool of PLUGIN_TOOLS) {
    const target = legacy.get(`exponential_${tool.legacy}`)
    if (!target) throw new Error(`plugin tool ${tool.name}: no recorded tool ${tool.legacy}`)
    server.registerTool(
      tool.name,
      { title: tool.title, description: tool.description, inputSchema: tool.input, annotations: { title: tool.title, ...tool.annotations } } as never,
      (async (args: Record<string, unknown>, sdkExtra: unknown) => {
        const extra = withEmcpContext(sdkExtra, { ...context, call: context.call ?? { tool: tool.name, args } })
        try {
          const resolved = await resolveIdArgs(ids, tool.noun, tool.op, tool.toLegacy(args, { userId: user.id }))
          const parsed = target.def.inputSchema ? target.def.inputSchema.safeParse(resolved) : { success: true as const, data: resolved }
          if (!parsed.success) return failure(parsed.error.issues.map((issue) => `${issue.path.join(`.`) || `input`}: ${issue.message}`).join(`; `))
          const result = (await target.handler(parsed.data as Record<string, unknown>, extra)) as Result
          if (result.isError) {
            // A refused likely duplicate is an answer, not a failure: the
            // similar issues come back as data (their titles are people's
            // text, never part of an instruction).
            const similar = tool.name === `create_issue` ? similarOf(textOf(result)) : null
            if (similar) {
              const answer = { created: false, reason: `similar open issues exist`, similarOpenIssues: similar }
              return { content: [{ type: `text`, text: JSON.stringify(answer) }], structuredContent: answer }
            }
            return failure(textOf(result) || `That did not work.`)
          }
          const shaped = await shapeResult(tool.shape, JSON.parse(textOf(result) || `null`))
          return { content: [{ type: `text`, text: JSON.stringify(shaped) }], structuredContent: shaped }
        } catch (e) {
          return failure(e instanceof Error ? e.message : String(e))
        }
      }) as never
    )
  }
}

export const pluginToolProvider: ToolProvider = (caller, request) =>
  createPluginMcpServer(caller.user, request, caller.access, {
    client: caller.client ?? NO_CLIENT,
    principal: { userId: caller.user.id, grant: caller.grant },
    ...(caller.call ? { call: caller.call } : {}),
  })
