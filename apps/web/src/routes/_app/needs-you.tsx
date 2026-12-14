import { useCallback } from "react"
import { createFileRoute, useNavigate, useRouter } from "@tanstack/react-router"
import { NEEDS_YOU_DEEP_LINK } from "@exp/domain-contract/needs-you"
import { NEEDS_YOU_TITLE } from "@/lib/route-copy"
import { FAB_CLEARANCE_CLASS, MobileDetailHeader, NeedsYouList, SkeletonRows, useIsMobile } from "@exp/ui"
import { renderChatText } from "@/components/chat/chat-markdown"
import { ChatTeamsScope } from "@/components/chat/chat-teams-scope"
import { useAnswerMessage } from "@/hooks/use-answer-message"
import { PushedTitle } from "@/components/team/mobile-page-header"
import { useMemberTeams } from "@/components/home/use-member-teams"
import { useCrossTeamNeedsYou, useNeedsYouEntries, useOpenNeedsYouIn, type CrossTeamNeedsYouRow } from "@/hooks/use-needs-you"
import { pageTitle } from "@/lib/page-title"
import { InstallWaiting, PendingInstalls } from "@/components/devices/install-approval"
import { useInstallTrust } from "@/lib/enet/use-install-trust"

// #EXP-2027 (sidebar-tree.json ROOT `needs-you`): the TEAM-LESS Needs you page
// (#FEED-191 needs-you.json; wide: the content card, no header; phones: pushed
// from Chats under the detail header, #EXP-2109): every
// member team's plans and questions as THE decision card (#EXP-2779),
// answered right here; a card's corner button opens in its own team (the
// viewer's Assistant's in the default team). `?card=` scrolls to one.

export const Route = createFileRoute(`/_app/needs-you`)({
  head: () => ({ meta: [{ title: pageTitle(NEEDS_YOU_TITLE) }] }),
  validateSearch: (search: Record<string, unknown>): { card?: string } => {
    const card = search[NEEDS_YOU_DEEP_LINK]
    return typeof card === `string` && card !== `` ? { card } : {}
  },
  component: NeedsYouRoute,
})

const attachmentUrl = (attachmentId: string) => `/api/attachments/${attachmentId}`

function NeedsYouRoute() {
  const { card: target } = Route.useSearch()
  const { user, defaultTeamSlug } = Route.useRouteContext()
  const me = user.id
  const isMobile = useIsMobile()
  const navigate = useNavigate()
  const router = useRouter()
  const memberTeams = useMemberTeams(me)
  const { rows, isReady } = useCrossTeamNeedsYou(memberTeams.teamIds, me)
  const entries = useNeedsYouEntries(rows)
  const { answer, pending } = useAnswerMessage()
  const openIn = useOpenNeedsYouIn(me)
  const open = useCallback(
    (row: CrossTeamNeedsYouRow) => {
      const { teamId } = row
      openIn(row, (teamId ? memberTeams.byId.get(teamId)?.slug : undefined) ?? defaultTeamSlug)
    },
    [openIn, memberTeams.byId, defaultTeamSlug]
  )
  // #EXP-1950: the installs waiting for this install's approval sit on top;
  // this install waiting itself shows its code.
  const installTrust = useInstallTrust()
  return (
    <div className="h-full overflow-y-auto max-md:h-dvh">
      {isMobile && (
        <div className="sticky top-0 z-20 pt-[env(safe-area-inset-top)]">
          <MobileDetailHeader
            title={<PushedTitle>{NEEDS_YOU_TITLE}</PushedTitle>}
            onBack={() => (router.history.canGoBack() ? router.history.back() : void navigate({ to: `/chats` }))}
          />
        </div>
      )}
      <div className={`mx-auto flex w-full max-w-3xl flex-col gap-3 px-4 py-4 ${FAB_CLEARANCE_CLASS}`}>
        {installTrust.status === `waiting` && installTrust.code ? <InstallWaiting code={installTrust.code} /> : <PendingInstalls trust={installTrust} />}
        {memberTeams.teamIds.length === 0 || (!isReady && rows.length === 0) ? (
          <SkeletonRows />
        ) : entries.length === 0 && (installTrust.rows.length > 0 || installTrust.status === `waiting`) ? null : (
          <ChatTeamsScope chatTeams={memberTeams}>
            <NeedsYouList
              entries={entries}
              target={target}
              renderText={renderChatText}
              attachmentSrc={attachmentUrl}
              pending={pending}
              onDecide={(row, input) => void answer(row.messageId, input)}
              onAnswer={(row, input) => void answer(row.messageId, input)}
              onDismiss={(row) => void answer(row.messageId, { dismissed: true })}
              onOpen={open}
              teamOf={(row) => {
                const team = memberTeams.byId.get(row.teamId ?? ``)
                return team ? { iconUrl: team.iconUrl, name: team.name } : null
              }}
            />
          </ChatTeamsScope>
        )}
      </div>
    </div>
  )
}
