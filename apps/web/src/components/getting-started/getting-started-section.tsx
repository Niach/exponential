import { useState } from "react"
import { useNavigate } from "@tanstack/react-router"
import { and, eq, useLiveQuery } from "@tanstack/react-db"
import spec from "@exp/domain-contract/fixtures-runtime/getting-started.json"
import { TRACE_COPY } from "@exp/domain-contract/trace"
import {
  CodeBlock,
  CodeBlockActions,
  CodeBlockContent,
  CodeBlockCopyButton,
  CodeBlockHeader,
  CodeBlockTitle,
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  GettingStartedList,
  toast,
  useIsMobile,
} from "@exp/ui"
import { openGithubConnect, POPUP_BLOCKED_MESSAGE } from "@/lib/github-connect"
import { useGettingStartedProgressContext } from "@/hooks/use-getting-started-progress"
import { useGettingStartedWork } from "@/hooks/use-getting-started-work"
import { useOpenComposer } from "@/hooks/use-open-composer"
import { useOpenNewDraft } from "@/hooks/use-open-new-draft"
import { useTeamBoards } from "@/hooks/use-team-data"
import {
  GETTING_STARTED_MAX_WIDTH,
  GETTING_STARTED_STEP_TITLES,
} from "@/components/getting-started/getting-started-copy"
import {
  pushCommands,
  type GettingStartedTarget,
} from "@/components/getting-started/getting-started-model"
import { repositoryCollection } from "@/lib/collections"
import { CreateBoardDialog } from "@/components/create-board-dialog"
import { AddDeviceDialog } from "@/components/add-device-dialog"
import { InviteMemberForm } from "@/components/team/invite-member-form"
import { McpSetupDialog } from "@/components/getting-started/mcp-setup-tabs"
import type { Team } from "@/db/schema"

// EXP-1270 (EXP-1259 D6, `getting-started.json`): Getting started = ONE
// block ×4. Its face is `@exp/ui` `GettingStartedList` (the group band over
// one row per step, the next one expanded; the styleguide draws the same
// one); this wires it to the team's signals (`useGettingStartedProgressContext`
// → the pure `deriveGettingStarted`) and runs a row's target. The model
// already turned a device-needing step without a device into `add-device`.
//
// Mounted on an EMPTY board (under "No issues yet"), on the Agent home while
// the team has no board, and inside the sidebar entry's centred dialog
// (`getting-started-button.tsx`). It hides while the signals load and once
// every step is done.

/** The Agent page's composer field takes the focus once it is mounted (a
 *  navigation away from a board lands a frame or two later). */
function focusComposerField(framesLeft = 30) {
  requestAnimationFrame(() => {
    const field = document.getElementById(`agent-composer-field`)
    if (field) field.focus()
    else if (framesLeft > 0) focusComposerField(framesLeft - 1)
  })
}

export interface GettingStartedSectionProps {
  team: Team
  teamSlug: string
}

/** The block where a page shows it: nothing while loading or once done. */
export function GettingStartedSection(props: GettingStartedSectionProps) {
  const { loading, complete } = useGettingStartedProgressContext()
  if (loading || complete) return null
  return (
    <div
      className="mx-auto w-full px-4 pb-12 md:px-6"
      // The block's `maxWidth` plus the page gutters.
      style={{ maxWidth: GETTING_STARTED_MAX_WIDTH + 48 }}
    >
      <GettingStartedBlock {...props} />
    </div>
  )
}

/** The band + the rows, with the dialogs their targets open. `onLeave`
 *  runs before a target that navigates away (the sidebar dialog closes);
 *  `framed={false}` where the dialog already is the block's box. */
export function GettingStartedBlock({
  team,
  teamSlug,
  onLeave,
  framed = true,
}: GettingStartedSectionProps & { onLeave?: () => void; framed?: boolean }) {
  const { entries, work, done, total, progress } = useGettingStartedProgressContext()
  const isMobile = useIsMobile()
  const navigate = useNavigate()
  const openComposer = useOpenComposer()
  const openNewDraft = useOpenNewDraft(teamSlug)
  const boards = useTeamBoards(team.id)
  const workItem = useGettingStartedWork(team.id, work)
  const [dialog, setDialog] = useState<
    `create-board` | `add-device` | `invite` | `mcp` | `push` | null
  >(null)

  // #EXP-2973: the first session or issue.
  const openWork = () => {
    const item = workItem?.open
    if (!item) return
    if (`sessionId` in item) {
      onLeave?.()
      void navigate({
        to: `/t/$teamSlug/sessions/$sessionId`,
        params: { teamSlug, sessionId: item.sessionId },
      })
      return
    }
    const board = boards.find((row) => row.id === item.boardId)
    if (!board) return
    onLeave?.()
    void navigate({
      to: `/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier`,
      params: { teamSlug, boardSlug: board.slug, issueIdentifier: item.identifier },
    })
  }

  const run = (target: GettingStartedTarget) => {
    switch (target) {
      // #EXP-2973: THE New composer on its Issue tab.
      case `new-issue`:
        onLeave?.()
        openNewDraft({ boardId: boards.find((board) => !board.deletedAt)?.id })
        return
      case `create-board`:
      case `add-device`:
      case `invite`:
      // #EXP-2175: the commands that add the remote and push.
      case `push`:
      // The per-client setup instructions (Claude, ChatGPT, Codex, Cursor…);
      // the row turns done once an MCP grant or API key exists.
      case `mcp`:
        setDialog(target)
        return
      // The device-setup block has no tabs on the web: both of its cards
      // (the desktop app and the server one-liner) are always there.
      case `add-server`:
        setDialog(`add-device`)
        return
      case `github`:
        // SLOP-7: the ONE guided page, as a popup over this page (the
        // progress hook re-probes on focus).
        if (!openGithubConnect({ teamId: team.id })) {
          toast.error(POPUP_BLOCKED_MESSAGE)
        }
        return
      case `new-repository`:
        onLeave?.()
        void navigate({ to: `/t/$teamSlug/new/repository`, params: { teamSlug } })
        return
      case `ci`:
        onLeave?.()
        void navigate({ to: `/ci` })
        return
      case `agent`:
        onLeave?.()
        openComposer({}, { origin: null })
        focusComposerField()
        return
      case `widget`:
        onLeave?.()
        void navigate({
          to: `/t/$teamSlug/settings/widget`,
          params: { teamSlug },
        })
        return
    }
  }

  const origin =
    typeof window === `undefined` ? `https://app.exponential.at` : window.location.origin

  return (
    <>
      <GettingStartedList
        entries={entries}
        work={workItem && { kind: workItem.kind, title: workItem.title, onOpen: openWork }}
        done={done}
        total={total}
        progress={progress}
        phone={isMobile}
        framed={framed}
        onSelect={(key) => {
          const entry = entries.find((row) => row.key === key)
          if (entry) run(entry.target)
        }}
      />
      <CreateBoardDialog
        open={dialog === `create-board`}
        onOpenChange={(open) => setDialog(open ? `create-board` : null)}
        team={team}
      />
      <AddDeviceDialog
        open={dialog === `add-device`}
        onOpenChange={(open) => setDialog(open ? `add-device` : null)}
        origin={origin}
      />
      <McpSetupDialog
        open={dialog === `mcp`}
        onOpenChange={(open) => setDialog(open ? `mcp` : null)}
      />
      <PushDialog
        open={dialog === `push`}
        onOpenChange={(open) => setDialog(open ? `push` : null)}
        teamId={team.id}
        teamSlug={teamSlug}
      />
      <InviteDialog
        open={dialog === `invite`}
        onOpenChange={(open) => setDialog(open ? `invite` : null)}
        teamId={team.id}
      />
    </>
  )
}

/** The invite target: the members section's form in a dialog. */
function InviteDialog({
  open,
  onOpenChange,
  teamId,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  teamId: string
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md" aria-describedby={undefined}>
        <DialogHeader>
          <DialogTitle>{GETTING_STARTED_STEP_TITLES.invite}</DialogTitle>
        </DialogHeader>
        <InviteMemberForm teamId={teamId} layout="stack" autoFocus="email" />
      </DialogContent>
    </Dialog>
  )
}

/** #EXP-2175 (getting-started.json `push`): the remote and the push for the
 *  team's first hosted repository, one copyable block. */
function PushDialog({
  open,
  onOpenChange,
  teamId,
  teamSlug,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  teamId: string
  teamSlug: string
}) {
  const { data: hosted } = useLiveQuery(
    (query) =>
      query
        .from({ r: repositoryCollection })
        .where(({ r }) => and(eq(r.teamId, teamId), eq(r.provider, `ecode`)))
        .orderBy(({ r }) => r.sortOrder)
        .orderBy(({ r }) => r.fullName)
  )
  const repo = hosted?.[0]
  const commands = repo
    ? pushCommands(teamSlug, repo.fullName, repo.defaultBranchOverride ?? repo.defaultBranch)
    : ``
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg" aria-describedby={undefined}>
        <DialogHeader>
          <DialogTitle>{spec.push.title}</DialogTitle>
        </DialogHeader>
        <CodeBlock size="sm" data-testid="getting-started-push">
          <CodeBlockHeader>
            <CodeBlockTitle>{spec.push.language}</CodeBlockTitle>
            <CodeBlockActions>
              <CodeBlockCopyButton
                value={commands}
                labels={{ copy: TRACE_COPY.copy, copied: TRACE_COPY.copied }}
              />
            </CodeBlockActions>
          </CodeBlockHeader>
          <CodeBlockContent language={spec.push.language}>{commands}</CodeBlockContent>
        </CodeBlock>
      </DialogContent>
    </Dialog>
  )
}
