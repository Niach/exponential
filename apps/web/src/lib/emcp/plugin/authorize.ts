// #EXP-1153: the plugin's authorize hop (routes/api/mcp_/plugin_/authorize.ts).
// The gate holds a token minted for the plugin's resource ALONE to
// /api/mcp/plugin (gate.ts `pluginOnlyToken`); a client that names no
// resource would get the default one (/api/mcp, every tool). So the plugin's
// own authorization URL replaces whatever `resource` the request carries with
// the plugin's, and the provider binds the code, the token and its refreshes
// to it (a later token request may only narrow it).
import { mcpIssuer, mcpPluginResource } from "@/lib/auth/mcp-oauth-config"

export function pluginAuthorizeUrl(request: Request, env: NodeJS.ProcessEnv = process.env): string {
  const params = new URL(request.url).searchParams
  params.delete(`resource`)
  params.set(`resource`, mcpPluginResource(env))
  return `${mcpIssuer(env)}/oauth2/authorize?${params}`
}

export function pluginAuthorizeRedirect(request: Request): Response {
  return new Response(null, { status: 302, headers: { location: pluginAuthorizeUrl(request), "cache-control": `no-store` } })
}
