import { useCallback, useEffect, useRef, useState } from "react"
import { createPortal } from "react-dom"
import {
  composerDismiss,
  composerPresentation,
  NEW_COMPOSER,
  type ComposerDismiss,
} from "@exp/domain-contract/new-composer"
import {
  Dialog,
  DialogContent,
  DialogTitle,
  MobileDetailHeader,
  cn,
  toast,
  useIsMobile,
} from "@exp/ui"

import type { Team } from "@/db/schema"
import { useEnsureAssistant } from "@/hooks/use-ensure-assistant"
import { useSteerConfig } from "@/hooks/use-steer-config"
import { useSteerDevices } from "@/hooks/use-steer-devices"
import { useSession } from "@/hooks/use-session"
import { useTeamUsers } from "@/hooks/use-team-data"
import { useTeamPermissions } from "@/hooks/use-team-permissions"
import { NewComposer } from "@/components/new-composer/new-composer"
import { formFactorOf, NEW_COMPOSER_COPY } from "@/components/new-composer/new-composer-model"
import { useNewComposer, type NewComposerSeed } from "@/components/new-composer/use-new-composer"
import {
  closeLaunchDialog,
  openNewComposer,
  useLaunchDialogSeed,
  type LaunchDialogRequest,
} from "@/lib/launch-dialog-store"

// EXP-1019 → #EXP-2696 (new-composer.json): the launcher IS THE New
// composer. Every opener (the New button, New issue, a play button, an
// agent's or a device's page) hands the ONE store a request (its seed and
// tab), and this host opens the composer over wherever the click happened:
// on md+ a FLOATING card (`presentation.floatingWidth` wide,
// `presentation.topOffset` from the top over a dim scrim; `expand` grows it),
// on phones ALWAYS a full-screen page (the tabs under the top bar, Back
// closes). No "Start a session" title, no "Implement …" line.
//
// CLOSING (`composerDismiss`): Escape, close and a click outside NEVER
// discard: a draft with content stays (the `new:` row) and the toast says
// "Draft saved · Reopen"; `···` › Discard draft discards; a send / Create
// deletes it. While a send is in flight nothing shuts it.

const { floatingWidth, expandedWidth, topOffset } = NEW_COMPOSER.presentation

/**
 * Mounted ONCE in the app layout. Renders nothing until something asks for
 * the composer, so its live queries and device plumbing only spin up while
 * it is open.
 */
export function LaunchDialogHost({ team }: { team: Team | null | undefined }) {
  const seed = useLaunchDialogSeed()
  const open = seed !== null && Boolean(team)
  const isMobile = useIsMobile()
  const [pending, setPending] = useState(false)
  const [expanded, setExpanded] = useState(false)
  const contentRef = useRef<{ hasContent: boolean }>({ hasContent: false })
  const presentation = composerPresentation(formFactorOf(isMobile), expanded, `dialog`)

  const dismiss = useCallback(
    (how: ComposerDismiss) => {
      if (pending) return
      const result = composerDismiss({ how, hasContent: contentRef.current.hasContent })
      closeLaunchDialog()
      if (result.toast) {
        toast(NEW_COMPOSER_COPY.draftSaved, {
          action: { label: NEW_COMPOSER_COPY.reopen, onClick: () => openNewComposer() },
        })
      }
    },
    [pending]
  )

  if (!open || !team || !seed) return null

  const body = (
    <NewComposerBody
      key={seedKey(seed)}
      team={team}
      request={seed}
      presentation={presentation}
      onPendingChange={setPending}
      onExpandedChange={setExpanded}
      onContentChange={(hasContent) => {
        contentRef.current.hasContent = hasContent
      }}
      onDismiss={dismiss}
    />
  )

  if (presentation === `fullscreen`) {
    // Phones: a pushed full-screen page, like the New issue page was.
    return typeof document === `undefined`
      ? null
      : createPortal(
          <div
            role="dialog"
            aria-modal="true"
            aria-label={NEW_COMPOSER_COPY.issue}
            data-testid="launch-dialog"
            className="fixed inset-0 z-50 flex flex-col bg-background pt-[env(safe-area-inset-top)] pb-[max(0.75rem,env(safe-area-inset-bottom))]"
          >
            <MobileDetailHeader title={<span />} backLabel="Back" onBack={() => dismiss(`close`)} />
            <div className="flex min-h-0 flex-1 flex-col px-3">{body}</div>
          </div>,
          document.body
        )
  }

  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next) dismiss(`outside`)
      }}
    >
      <DialogContent
        showCloseButton={false}
        className={cn(
          `flex flex-col gap-0 p-3 sm:translate-y-0`,
          // Floating: the card's own Selects (team filter, bottom row) open
          // in a layer the dialog contains, so the dialog must not clip them.
          expanded ? `sm:top-[4vh] sm:h-[92vh]` : `sm:max-h-[calc(100dvh-160px)] sm:overflow-visible`
        )}
        style={{
          maxWidth: expanded ? expandedWidth : floatingWidth,
          ...(expanded ? {} : { top: topOffset }),
        }}
        data-testid="launch-dialog"
        onEscapeKeyDown={(event) => {
          event.preventDefault()
          dismiss(`escape`)
        }}
        onInteractOutside={(event) => {
          if (pending) event.preventDefault()
        }}
      >
        <DialogTitle className="sr-only">{NEW_COMPOSER_COPY.issue}</DialogTitle>
        {body}
      </DialogContent>
    </Dialog>
  )
}

/** One mount per opening — the seed IS the identity of a launch. */
function seedKey(seed: LaunchDialogRequest): string {
  return [seed.issueIds.join(`,`), seed.deviceId ?? ``, seed.tab ?? ``, seed.boardId ?? ``, seed.chatId ?? ``].join(`|`)
}

/** Only a request that carries something seeds (a bare open restores the
 *  draft as it was). */
function seedOf(request: LaunchDialogRequest): NewComposerSeed | null {
  const carries =
    request.issueIds.length > 0 ||
    Boolean(
      request.deviceId ||
        request.text ||
        request.files?.length ||
        request.pick ||
        request.tab ||
        request.boardId ||
        request.statusId ||
        request.title ||
        request.chatId ||
        request.share
    )
  return carries ? request : null
}

function NewComposerBody({
  team,
  request,
  presentation,
  onPendingChange,
  onExpandedChange,
  onContentChange,
  onDismiss,
}: {
  team: Team
  request: LaunchDialogRequest
  presentation: ReturnType<typeof composerPresentation>
  /** `true` while a send / Create is in flight. */
  onPendingChange: (pending: boolean) => void
  onExpandedChange: (expanded: boolean) => void
  onContentChange: (hasContent: boolean) => void
  onDismiss: (how: ComposerDismiss) => void
}) {
  const { data: authSession } = useSession()
  const me = authSession?.user?.id ?? null
  const isMobile = useIsMobile()
  const { isMember } = useTeamPermissions(team)
  const steerConfig = useSteerConfig()
  const { devices } = useSteerDevices({
    enabled: Boolean(isMember && steerConfig?.enabled),
    currentUserId: me ?? undefined,
    teamId: team.id,
  })
  // S-3: the viewer's Assistant exists before the tabs list it.
  useEnsureAssistant(team.id)
  // The seed is one-shot: the hook reports back once it has applied it.
  const seededRef = useRef<NewComposerSeed | null>(seedOf(request))
  const onSeedConsumed = useCallback(() => {
    seededRef.current = null
  }, [])
  const [initialSeed] = useState(() => seededRef.current)
  const model = useNewComposer({
    team,
    me,
    devices,
    seed: initialSeed,
    onSeedConsumed,
    // Sent or created: the composer gets out of the way (its chat / issue
    // opens).
    onDone: closeLaunchDialog,
    formFactor: formFactorOf(isMobile),
  })
  const { users } = useTeamUsers(model.launch.teamId)
  const busy = model.busy
  useEffect(() => onPendingChange(busy), [busy, onPendingChange])
  useEffect(() => () => onPendingChange(false), [onPendingChange])
  useEffect(() => onExpandedChange(model.expanded), [model.expanded, onExpandedChange])
  useEffect(() => onContentChange(model.hasContent), [model.hasContent, onContentChange])
  return (
    <NewComposer
      model={model}
      users={users}
      me={me}
      presentation={presentation}
      onClose={() => onDismiss(`close`)}
      onDiscard={() => onDismiss(`discard`)}
      // null = still loading: no notice yet.
      steeringUnavailable={steerConfig?.enabled === false}
    />
  )
}
