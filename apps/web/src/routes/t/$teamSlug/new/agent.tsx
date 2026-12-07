import { useEffect } from "react"
import { createFileRoute, useNavigate } from "@tanstack/react-router"
import { AgentSettingsPage } from "@/components/team/agents-section"
import { NewPageHeading } from "@/components/team/new-page-heading"
import { PAGE_END_CLEARANCE } from "@/components/team/mobile-tab-bar"
import { useSettingsPage } from "@/components/settings-dialog/page-kit"
import { AGENT_SETTINGS_COPY } from "@/lib/session-tree"
import { pageTitle } from "@/lib/page-title"

// #EXP-2027 (sidebar-tree.json TEAM MENU): New › Agent opens this PAGE, the
// agent page in CREATE mode (EXP-1293, what Settings › Agents › New agent
// renders) outside settings. Owner-only: anyone else lands on Home.
export const Route = createFileRoute(`/t/$teamSlug/new/agent`)({
  head: () => ({ meta: [{ title: pageTitle(AGENT_SETTINGS_COPY.newAgent) }] }),
  component: NewAgentRoute,
})

function NewAgentRoute() {
  const { teamSlug } = Route.useParams()
  const navigate = useNavigate()
  const { team, permissions, resolved } = useSettingsPage(teamSlug)
  const refused = resolved && !permissions.isOwner
  useEffect(() => {
    if (refused) void navigate({ to: `/home`, replace: true })
  }, [refused, navigate])
  if (!team || !resolved || refused) return null
  return (
    <div className={`mx-auto w-full max-w-4xl space-y-6 p-4 sm:p-6 ${PAGE_END_CLEARANCE}`}>
      <NewPageHeading teamSlug={teamSlug}>{AGENT_SETTINGS_COPY.newAgent}</NewPageHeading>
      <AgentSettingsPage team={team} agent={null} isOwner />
    </div>
  )
}
