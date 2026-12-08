import { useEffect } from "react"
import { useNavigate } from "@tanstack/react-router"
import { useAgentRow } from "@/hooks/use-agent-row"
import { AgentSettingsPage } from "@/components/team/agents-section"
import { SettingsSectionGuard, useSettingsPage, type SettingsPageProps } from "@/components/settings-dialog/page-kit"


// EXP-1293 / NEW-2: one team agent's settings PAGE (the board page's layout),
// fed the LIVE synced `agents` row (the route id IS the agent id), so every write reflects via sync and an agent deleted
// out from under the page simply stops rendering. Members read it; the
// owner-only controls are hidden inside.
export function SettingsAgent({ teamSlug, sub }: SettingsPageProps) {
  const agentId = sub ?? ``
  const { session, team, permissions, resolved } = useSettingsPage(teamSlug)
  const { agent: row, isReady } = useAgentRow(agentId)
  // S-3: an Assistant has its own page (`/settings/assistant`); another
  // member's is never shown (agent-settings.json `visibleCases`).
  const assistant = row?.role === `assistant`
  const mine = assistant && row?.ownerId === session?.user?.id
  const agent = row && row.teamId === team?.id && !assistant ? row : null
  const navigate = useNavigate()

  // An id that resolves to no agent once the snapshot is in (a stale link,
  // an agent deleted meanwhile) lands on the index: the first agent or the
  // empty state, never a blank page.
  useEffect(() => {
    if (!isReady || !team || agent) return
    if (mine && row?.teamId === team.id) {
      void navigate({ to: `/t/$teamSlug/settings/assistant`, params: { teamSlug }, replace: true })
      return
    }
    void navigate({
      to: `/t/$teamSlug/settings/agents`,
      params: { teamSlug },
      replace: true,
    })
  }, [agent, isReady, mine, navigate, row?.teamId, team, teamSlug])

  return (
    <SettingsSectionGuard resolved={resolved} allowed={permissions.isMember}>
      {team && agent && (
        <AgentSettingsPage
          key={agent.id}
          team={team}
          agent={agent}
          isOwner={permissions.isOwner}
        />
      )}
    </SettingsSectionGuard>
  )
}
