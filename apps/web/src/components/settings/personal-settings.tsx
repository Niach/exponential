// #EXP-2027 (settings-nav.json `desktopNavs.personal`): the Personal pages'
// bodies, ONE copy for the team-less md+ routes (`/settings/<page>`) and the
// phones' team-scoped ones (`/t/$teamSlug/settings/<page>`). Each route keeps
// its own loader + search; the body is the same.
import { useMemo } from "react"
import { ASSISTANT_COPY } from "@exp/domain-contract/agent-settings"
import { EmptyState, GlassGroup, GlassSectionHeader, SkeletonRows, conceptIcon } from "@exp/ui"
import type { Team } from "@/db/schema"
import { AccountOverview } from "@/components/account/account-overview"
import { AppearanceRow } from "@/components/account/appearance-row"
import { DeleteAccountSection } from "@/components/account/delete-account-section"
import { PasskeysSection } from "@/components/account/passkeys-section"
import { PrivacySection } from "@/components/account/privacy-section"
import {
  SignInMethodsSection,
  type LinkReturn,
} from "@/components/account/sign-in-methods-section"
import { EmailNotificationsCard } from "@/components/account/email-notifications-card"
import { NotificationSourcesCard } from "@/components/account/notification-sources-card"
import { ApiKeysSection } from "@/components/account/api-keys-section"
import { AgentSettingsPage } from "@/components/team/agents-section"
import { AssistantDeviceRow, useSpaceRows } from "@/components/team/assistant-device-row"
import { AGENT_SETTINGS_COPY } from "@/lib/session-tree"
import { useAgentRow, useAllAgentRows } from "@/hooks/use-agent-row"
import { useSession } from "@/hooks/use-session"
import { useEnsureAssistant } from "@/hooks/use-ensure-assistant"
import { useTeamById } from "@/hooks/use-team-data"
import { useTeamPermissions } from "@/hooks/use-team-permissions"
import type {
  AccountLinkSearch,
  loadAccountSettings,
  loadNotificationSettings,
  loadSecuritySettings,
} from "@/lib/personal-settings-loaders"

// ── Account ────────────────────────────────────────────────────────────────

type AccountSettingsData = Awaited<ReturnType<typeof loadAccountSettings>>

// Personal section (EXP-238): identity, sign-in methods (EXP-1126: the
// changeable primary email, Google/Apple/OIDC linking, passkeys), timezone,
// diagnostics (#LOGS-2, this device only) and account deletion.
export function AccountSettingsBody({
  data,
  search,
  accountPath,
  onLinkReturnConsumed,
  onChanged,
}: {
  data: AccountSettingsData
  search: AccountLinkSearch
  /** The page's own path: the provider link round trip comes back to it. */
  accountPath: string
  onLinkReturnConsumed: () => void
  /** EXP-1209: both bands gate the last way in on the ONE `waysIn`; a
   *  change in either reloads it. */
  onChanged: () => void
}) {
  const { timezone, signInMethods } = data
  const linkReturn: LinkReturn = {
    linked: search.linked,
    linkError: search.link_error ? (search.error ?? `unable_to_link_account`) : undefined,
  }
  return (
    <div className="space-y-6">
      <AccountOverview initialTimezone={timezone} />
      <AppearanceRow />
      <SignInMethodsSection
        initialMethods={signInMethods}
        accountPath={accountPath}
        linkReturn={linkReturn}
        onLinkReturnConsumed={onLinkReturnConsumed}
        onChanged={onChanged}
      />
      <PasskeysSection
        passkeyEnabled={signInMethods.passkeyEnabled}
        waysIn={signInMethods.waysIn}
        onChanged={onChanged}
      />
      <PrivacySection />
      <DeleteAccountSection />
    </div>
  )
}

// ── Assistant ──────────────────────────────────────────────────────────────

const DevicesIcon = conceptIcon(`nav-devices`)

// #EXP-1987 (settings-nav.json `assistant`, agent-settings.json `assistant`): the
// viewer's OWN Assistant's page. It resolves the Assistant through
// `agents.ensureAssistant` WITHOUT a team (created on first use on the
// member's newest own desktop) and renders the agent page's Assistant variant
// over the LIVE synced row; with no device yet it reads `copy.noDevice`.
// `team` = the phones' current team; absent (the team-less page) = the team
// the Assistant lives in (#EXP-1714: the member's personal team).
export function AssistantSettingsBody({ team, isOwner }: { team?: Team | null; isOwner?: boolean }) {
  const { data: auth } = useSession()
  const me = auth?.user?.id ?? null
  const assistantId = useEnsureAssistant(null)
  const agents = useAllAgentRows()
  // #EXP-2161: a member without a machine picks a team device, which makes
  // the Assistant; its row then syncs.
  const ownId = assistantId ?? agents.find((candidate) => candidate.role === `assistant` && candidate.ownerId === me)?.id ?? null
  const { agent: row } = useAgentRow(ownId)
  const agent = row && row.role === `assistant` && row.ownerId === me ? row : null
  const home = useTeamById(team === undefined ? agent?.teamId : null)
  const homePermissions = useTeamPermissions(team === undefined ? home : null)
  // The Assistant lives in its member's personal team, which the `teams`
  // shape never carries (no row to wait for): the team-less page then stands
  // on the agent's own team id. An Assistant's page reads nothing else of
  // its team (its devices are the member's own; skills and MCP servers are
  // the per-team sections).
  const pageTeam = useMemo(
    () => (team === undefined ? (home ?? (agent ? ({ id: agent.teamId, slug: ``, name: `` } as Team) : null)) : team),
    [team, home, agent]
  )
  const pageIsOwner = team === undefined ? homePermissions.isOwner : Boolean(isOwner)

  const { picks } = useSpaceRows(null, assistantId === null && ownId === null)
  if (assistantId === null && ownId === null) {
    if (picks.length > 0) {
      return (
        <div className="space-y-2">
          <GlassSectionHeader label={AGENT_SETTINGS_COPY.runsOn} />
          <GlassGroup>
            <AssistantDeviceRow deviceId={null} devices={[]} onPickOwn={() => {}} onPickedSpace={() => {}} />
          </GlassGroup>
        </div>
      )
    }
    return <EmptyState icon={DevicesIcon} title={ASSISTANT_COPY.noDevice} size="list" />
  }
  if (pageTeam && agent) {
    return <AgentSettingsPage key={agent.id} team={pageTeam} agent={agent} isOwner={pageIsOwner} />
  }
  return <SkeletonRows className="py-1" />
}

// ── Notifications ──────────────────────────────────────────────────────────

// Personal section (EXP-238): the email digest preferences. #EXP-1815: the
// session-source switches sit above the email card. Per user, no team.
export function NotificationSettingsBody({
  data,
}: {
  data: Awaited<ReturnType<typeof loadNotificationSettings>>
}) {
  return (
    <div className="space-y-6">
      <NotificationSourcesCard initial={data.emailPrefs.sourcePrefs} />
      <EmailNotificationsCard emailPrefs={data.emailPrefs} />
    </div>
  )
}

// ── Security ───────────────────────────────────────────────────────────────

// Personal section (EXP-862): what acts AS you, the self-service expu_ API
// keys. What signs you in is Settings › Account › Sign-in methods (EXP-1126).
export function SecuritySettingsBody({
  data,
}: {
  data: Awaited<ReturnType<typeof loadSecuritySettings>>
}) {
  return (
    <div className="space-y-6">
      <ApiKeysSection initialKeys={data.keys} />
    </div>
  )
}
