import type { McpSettingsRequest } from "@/components/team/mcp-servers-section"

// #VAPP-185: Settings › MCP's search. The servers' one-shot deep links ride
// the URL (`?connect=<serverId>`, #VAPP-243 `?add=<name>`, the OAuth
// callback's `?mcp=connected|failed&server=<id>[&error=]`) and are stripped
// once used. `/settings/mcp-servers` (the old page) redirects with it.
const nonEmpty = (value: unknown): string | undefined =>
  typeof value === `string` && value !== `` ? value : undefined

export const validateMcpSettingsSearch = (search: Record<string, unknown>): McpSettingsRequest => ({
  connect: nonEmpty(search.connect),
  add: nonEmpty(search.add),
  mcp: search.mcp === `connected` || search.mcp === `failed` ? search.mcp : undefined,
  server: nonEmpty(search.server),
  error: nonEmpty(search.error),
})
