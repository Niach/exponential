import { McpSettingsPage } from "@/components/mcp/mcp-settings-page"
import { useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"
import { validateMcpSettingsSearch } from "@/lib/mcp-settings-search"
import { clearSettingsSearch } from "@/lib/settings-dialog-state"

// #VAPP-185 (fixtures/settings-mcp.json): Settings › MCP, the merged page
// (Endpoint, Servers, Clients, Access, Built-in tools). Every member reads
// it; owner-only controls live inside each section. The servers' one-shot
// deep links ride the URL (`lib/mcp-settings-search.ts`).

export function SettingsMcp({ teamSlug, search }: SettingsPageProps) {
  const request = validateMcpSettingsSearch(search ?? {})
  const { session, team, permissions } = useSettingsPage(teamSlug)
  if (!team || !session?.user?.id) return null
  return (
    <McpSettingsPage
      teamId={team.id}
      teamSlug={teamSlug}
      isOwner={permissions.isOwner}
      request={request}
      onRequestConsumed={clearSettingsSearch}
    />
  )
}
