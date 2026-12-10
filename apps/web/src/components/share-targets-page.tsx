import type { ReactNode } from "react"
import { useNavigate } from "@tanstack/react-router"
import { useLiveQuery } from "@tanstack/react-db"
import {
  FAB_CLEARANCE_CLASS,
  AgentAvatar,
  GlassSectionHeader,
  ListRow,
  SETTINGS_LIST_CLASS,
  SkeletonRows,
  conceptIcon,
} from "@exp/ui"
import type { IconConcept } from "@exp/icons"
import { agentsInTeam, isAssistant } from "@exp/domain-contract/agent-settings"
import { TEMPORARY_PICK } from "@exp/domain-contract/composer-agent-row"
import { SHARE_TARGETS, shareTargets } from "@exp/domain-contract/share-targets"
import type { Team } from "@/db/schema"
import { useEnsureAssistant } from "@/hooks/use-ensure-assistant"
import { useTeamMemberships } from "@/hooks/use-team-data"
import { agentCollection, teamCollection } from "@/lib/collections"
import { readLastVisited } from "@/lib/last-visited"
import { SHARE_ISSUE_PICK, type PendingShare } from "@/lib/share/pending-share"
import { SharePreview } from "@/components/share-preview"

// EXP-1635 (share-targets.json): step 1 of a share into the app, the page the
// manifest's `share_target` lands on. A preview line, New issue + New chat,
// then the agents in the agent row's order. A pick only navigates: step 2 is
// today's New issue page or THE composer on the Agent page, each reading the
// pending share (`lib/share/pending-share.ts`). Nothing is sent from here.
// #EXP-2696: New issue is THE New composer's Issue tab (`?share=issue`).

const { copy, icons, ids, testIds } = SHARE_TARGETS

const NewIssueIcon = conceptIcon(icons.newIssue as IconConcept)
const NewChatIcon = conceptIcon(icons.newChat as IconConcept)
const ChevronIcon = conceptIcon(`ui-chevron-right`)

interface ShareAgent {
  id: string
  teamId: string
  name: string
  icon: string | null
  color: string | null
  sortOrder: number
  role: string | null
  ownerId: string
}

function shareRowTestId(id: string): string {
  return testIds.row.replace(`{id}`, id)
}

/** The team a share starts on: this device's last one, else the default. */
export function shareTeam(
  teams: readonly Team[],
  lastSlug: string | undefined,
  defaultSlug: string
): Team | undefined {
  return (
    teams.find((team) => team.slug === lastSlug) ??
    teams.find((team) => team.slug === defaultSlug) ??
    teams[0]
  )
}

export function ShareTargetsPage({
  share,
  defaultTeamSlug,
  me,
}: {
  share: PendingShare
  defaultTeamSlug: string
  me: string
}) {
  const { myTeams } = useTeamMemberships(me)
  // #EXP-2249: the page asks for no team. A chat opens on this one (its
  // composer has the scope pill), the New issue page resolves its own board.
  const team = shareTeam(myTeams, readLastVisited()?.teamSlug, defaultTeamSlug)

  return (
    <div className="h-full overflow-y-auto">
      <div
        data-testid={testIds.page}
        className={`mx-auto flex w-full max-w-2xl flex-col gap-4 px-4 pb-6 pt-[max(1.5rem,env(safe-area-inset-top))] ${FAB_CLEARANCE_CLASS}`}
      >
        <h1 className="text-lg font-semibold">{copy.title}</h1>
        <SharePreview share={share} />
        {team ? <ShareRows key={team.id} team={team} me={me} /> : <SkeletonRows />}
      </div>
    </div>
  )
}

function ShareRows({ team, me }: { team: Team; me: string }) {
  const navigate = useNavigate()
  // The viewer's Assistant exists before the list leads with it.
  useEnsureAssistant(team.id)
  // #EXP-1987: the team's agents plus the viewer's Assistant wherever it
  // lives (after the move: their personal team, which never syncs).
  const { data: agentRows } = useLiveQuery((query) => query.from({ agents: agentCollection }))
  const { data: teamRows } = useLiveQuery((query) => query.from({ t: teamCollection }).select(({ t }) => ({ id: t.id })))
  const { agents } = shareTargets({
    agents: agentsInTeam(
      (agentRows ?? []) as ShareAgent[],
      team.id,
      (teamRows ?? []).map((row) => row.id),
      me
    ),
    me,
  })
  const openChat = (pick: string) =>
    void navigate({
      to: `/t/$teamSlug/agent`,
      params: { teamSlug: team.slug },
      search: { share: pick },
    })

  return (
    <>
      <div className={SETTINGS_LIST_CLASS}>
        <ShareRow
          id={ids.newIssue}
          lead={<NewIssueIcon className="size-5 text-muted-foreground" />}
          title={copy.newIssue}
          // #EXP-2696: THE New composer's Issue tab, the share in it.
          onPick={() => openChat(SHARE_ISSUE_PICK)}
        />
        <ShareRow
          id={ids.newChat}
          lead={<NewChatIcon className="size-5 text-muted-foreground" />}
          title={copy.newChat}
          subtitle={copy.newChatSubtitle}
          onPick={() => openChat(TEMPORARY_PICK)}
        />
      </div>
      {agents.length > 0 && (
        <div>
          <GlassSectionHeader label={copy.agents} />
          <div className={SETTINGS_LIST_CLASS}>
            {agents.map((agent) => (
              <ShareRow
                key={agent.id}
                id={agent.id}
                lead={
                  <AgentAvatar
                    agent={{
                      icon: agent.icon ?? ``,
                      color: agent.color ?? ``,
                      assistant: isAssistant(agent),
                    }}
                    className="size-4"
                  />
                }
                title={agent.name}
                onPick={() => openChat(agent.id)}
              />
            ))}
          </div>
        </div>
      )}
    </>
  )
}

function ShareRow({
  id,
  lead,
  title,
  subtitle,
  onPick,
}: {
  id: string
  lead: ReactNode
  title: string
  subtitle?: string
  onPick: () => void
}) {
  return (
    <ListRow interactive onClick={onPick} data-testid={shareRowTestId(id)}>
      <span
        data-part="leading"
        className="flex size-8 shrink-0 items-center justify-center rounded-full bg-muted"
      >
        {lead}
      </span>
      <span data-part="body" className="flex min-w-0 flex-1 flex-col">
        <span data-part="title" className="truncate text-sm">
          {title}
        </span>
        {subtitle && (
          <span data-part="subtitle" className="truncate text-xs text-muted-foreground">
            {subtitle}
          </span>
        )}
      </span>
      <ChevronIcon data-part="chevron" className="size-4 shrink-0 text-muted-foreground" />
    </ListRow>
  )
}
