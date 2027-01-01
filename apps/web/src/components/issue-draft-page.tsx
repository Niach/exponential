import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { useBlocker, useNavigate } from "@tanstack/react-router"
import {
  FAB_CLEARANCE_CLASS,
  Button,
  CollapsedTitle,
  GlassGroup,
  GlassSectionHeader,

  Pill,
  PickerTrigger,
  Prompt,
  toast,
  useIsMobile,
  WORK_BAR_HEIGHT,
  WORK_COLUMN_CLASS,
  WorkHeader,
  WorkStickyTray,
  BOARD_FALLBACK_COLOR,
  BoardGlyph,
} from "@exp/ui"
import {
  scopeOptions,
  SCOPE_PICKER_COPY,
  scopePillLabel,
  scopeChipLabel,
  SCOPE_CHIP_TEST_ID,
  SCOPE_SELECT_COPY,
  scopeTextCues,
  type ScopeDefault,
  type ScopeEntry,
  type ScopeRepository,
  type ScopeTextCues,
} from "@exp/domain-contract/scope-picker"
import { SHARE_TARGETS } from "@exp/domain-contract/share-targets"
import type { Board, Issue, IssueDraft, User } from "@/db/schema"
import { ScopePicker } from "@/components/scope-picker"
import { SharePreview } from "@/components/share-preview"
import { useDraftUploads } from "@/hooks/use-draft-uploads"
import { useLiveScope } from "@/hooks/use-live-scope"
import { useScopeRepositories } from "@/hooks/use-scope-repositories"
import { useNextIssueIdentifier } from "@/hooks/use-next-issue-identifier"
import { writeScopeUse } from "@/lib/scope-recents"
import { scopeWorld, type ScopeTeamRow } from "@/lib/scope-world"
import { useMeasuredSize, useTitleCollapsed } from "@/hooks/use-detail-chrome"
import {
  useIssueDraftEditor,
  type DraftConsumedElsewhere,
} from "@/hooks/use-issue-draft-editor"
import { originListNavigation, parseOrigin } from "@/lib/detail-origin"
import {
  clearPendingShare,
  shareIssuePrefill,
  type PendingShare,
} from "@/lib/share/pending-share"
import {
  draftExitPrompt,
  draftLandingNavigation,
  createIssueLabel,
  ISSUE_DRAFT_COPY,
} from "@/lib/issue-draft-page"
import { uploadDraftAttachment } from "@/lib/storage/issue-image-upload"
import {
  mediaPlayabilityHint,
  prepareMediaUpload,
  uploadDraftMediaFile,
} from "@/lib/storage/media-upload"
import { cn } from "@/lib/utils"
import {
  MarkdownEditor,
  partitionUploadFiles,
  type MarkdownEditorRef,
} from "@/components/issue-editor/markdown-editor"
import { FilesSectionView } from "@/components/issue-files-section"
import { IssuePropertiesPanel } from "@/components/issue-properties-panel"
import { PropertiesTrayCard } from "@/components/issue-properties-tray"
import { IssueTitleInput } from "@/components/issue-title-field"
import { DraftChatRow } from "@/components/chat/issue-chats-row"
import {
  MOBILE_DETAIL_SCREEN_CLASS,
  MobileDetailHeader,
} from "@/components/team/mobile-detail-header"

// EXP-1170: the New issue PAGE — the issue detail (`issue-detail-view.tsx`)
// in DRAFT mode, ×4. Same chrome, same title row, same properties tray, same
// editor and Files section; what differs is only what a not-yet-filed issue
// cannot have: no identifier (the header says "New issue"), no pin, PR,
// faces, coding, timeline, relations or bottom bar, and the trailing cluster
// is Create alone (EXP-1247: Back + Create ×4, the `×` is gone; discarding
// is the leave dialog's answer). Everything typed autosaves to the draft row
// (`use-issue-draft-editor.ts`).
//
// EXP-1212: a draft WITH content never goes silently (`draftExitPrompt`).
// Every in-app navigation (Back, a sidebar or tab bar entry, another screen)
// is HELD by the router blocker and asks Discard · Create issue · Save
// draft, then continues to where the person was going. EXP-1272: only a
// FRESH New issue asks; a reopened draft saves and goes on unasked. The page's own exits
// (a filed Create) bypass it; closing the browser tab does not ask (the
// autosave keeps the draft).
//
// EXP-1231: the draft may be consumed ELSEWHERE (another tab or device
// created the issue from it, or discarded it). The controller notices
// through the shape; created = this page becomes the issue's detail exactly
// as its own Create would (replace, no prompt), discarded = a toast and
// Back. Both are the page's own exits: the blocker never asks.

// EXP-1212/EXP-1215: the two prompts are the shared `Prompt` (one question,
// no ✕, no body, one row of the 32px `Pill` capsules) on phone AND desktop.

export interface IssueDraftPageProps {
  draftId: string
  teamId: string
  teamSlug: string
  /** #EXP-2125: every board the picker offers, in order; the draft's own
   *  team's and the others'. */
  boards: Board[]
  /** #EXP-2249: the teams of those boards, in sidebar order, what the
   *  resolver said when the page opened and the surface's last uses. */
  scope?: {
    teams: readonly ScopeTeamRow[]
    resolved: ScopeDefault
    recents: readonly ScopeEntry[]
    /** #EXP-2273: the resolve over the cues of what is written. */
    resolve?: (cues: ScopeTextCues, repositories: ScopeRepository[]) => ScopeDefault
  }
  /** The viewer (last used is stored per account). */
  me?: string | null
  /** A pick (or a cue) moved the draft to another team's board: the URL
   *  follows. */
  onTeamChange?: (board: Board, cue: boolean) => void
  users: User[]
  labels: readonly { id: string }[]
  /** The synced row present on open (a reopened draft), else undefined. */
  draft?: IssueDraft
  initialBoardId: string
  initialStatusId?: string
  /** The `?from=` origin — Back returns there, Create keeps it. */
  from?: string
  /** EXP-1284: `New issue in this chat` — Create links the issue into it. */
  chatId?: string
  /** EXP-1635: opened from the Share to page: Back returns there, a filed
   *  issue ends the share. */
  fromShare?: boolean
  /** EXP-1635: the pending share, the prefill of a FRESH draft. */
  share?: PendingShare | null
}

export function IssueDraftPage({
  draftId,
  teamId,
  teamSlug,
  boards,
  onTeamChange,
  users,
  labels,
  draft,
  scope,
  me = null,
  initialBoardId,
  initialStatusId,
  from,
  chatId,
  fromShare = false,
  share = null,
}: IssueDraftPageProps) {
  const isMobile = useIsMobile()
  const navigate = useNavigate()
  const editorRef = useRef<MarkdownEditorRef>(null)
  // Land on an issue — the page's own Create and a create elsewhere
  // (EXP-1231) both REPLACE the draft entry, keep `?from=`, and pass the
  // leave blocker (the draft is consumed; there is nothing to ask about).
  // EXP-1284 (review T11): a chat draft lands back on its chat, the new
  // issue's tab selected (`draftLandingNavigation`). The editor holds the
  // chat (a reopened draft keeps its own), read through a ref because the
  // editor is created below.
  const chatIdRef = useRef<string | null>(chatId ?? null)
  const land = (landing: ReturnType<typeof draftLandingNavigation>) => {
    if (fromShare) void clearPendingShare()
    void navigate({ ...landing, replace: true, ignoreBlocker: true })
  }
  const openIssue = (issue: Pick<Issue, `id` | `identifier` | `boardId`>) => {
    land(
      draftLandingNavigation({
        teamSlug,
        chatId: chatIdRef.current,
        boardSlug:
          boards.find((row) => row.id === issue.boardId)?.slug ??
          boards[0]?.slug ??
          ``,
        issueId: issue.id,
        identifier: issue.identifier,
        from,
      })
    )
  }
  const onConsumedElsewhere = (consumed: DraftConsumedElsewhere) => {
    if (consumed.kind === `created`) {
      openIssue(consumed.issue)
      return
    }
    toast.message(ISSUE_DRAFT_COPY.discardedElsewhere)
    goBackRef.current(true)
  }
  const [prefill] = useState(() => (share && !draft ? shareIssuePrefill(share) : null))
  // #EXP-2249: a fresh draft the resolver found no board for files nowhere
  // until one is picked; `handPicked` drops the default's reason.
  const [handPicked, setHandPicked] = useState(false)
  const [cuePlaced, setCuePlaced] = useState(false)
  const unplaced = Boolean(scope && !scope.resolved.boardId && !draft && !handPicked && !cuePlaced)
  const editor = useIssueDraftEditor({
    draftId,
    teamId,
    initialBoardId,
    initialStatusId,
    initialTitle: prefill?.title,
    initialDescription: prefill?.description,
    chatId,
    draft,
    boards,
    labels,
    users,
    onConsumedElsewhere,
    unplaced,
  })
  chatIdRef.current = editor.chatId
  const board =
    boards.find((row) => row.id === editor.boardId) ??
    boards.find((row) => row.id === initialBoardId) ??
    boards[0]

  const pickBoard = (boardId: string) => {
    const picked = boards.find((row) => row.id === boardId)
    if (!picked) return
    setHandPicked(true)
    editor.setBoard(picked)
    if (picked.teamId !== teamId) onTeamChange?.(picked, false)
  }

  // #EXP-2273 (LIVE CUES): what is written moves the board of a fresh issue
  // until the viewer picks one.
  const cueText = `${editor.title}\n${editor.description}${share?.url ? `\n${share.url}` : ``}`
  const cues = useMemo(() => scopeTextCues(cueText), [cueText])
  const scopeTeamIds = useMemo(() => (scope?.teams ?? []).map((team) => team.id), [scope?.teams])
  const cueRepositories = useScopeRepositories(scopeTeamIds, cues.url !== null)
  const opened = scope?.resolved ?? null
  const cueKey = JSON.stringify(cues)
  const fresh = useMemo(() => {
    const cued = cues.issueRefs.length > 0 || cues.url !== null
    return cued && scope?.resolve ? scope.resolve(cues, cueRepositories ?? []) : opened
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cueKey, opened, boards, cueRepositories])
  const live = useLiveScope({
    opened,
    fresh,
    picked: handPicked || editor.reopened || editor.creating,
  })
  const liveBoardId = live.scope?.boardId ?? null
  useEffect(() => {
    if (!scope || handPicked || editor.reopened || editor.creating || !liveBoardId) return
    const target = boards.find((row) => row.id === liveBoardId)
    if (!target) return
    if (!scope.resolved.boardId) setCuePlaced(true)
    if (editor.boardId === target.id) return
    editor.setBoard(target)
    if (target.teamId !== teamId) onTeamChange?.(target, true)
    // Only a cue's move runs it (never a board the page was opened on).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [liveBoardId])

  const nextIdentifier = useNextIssueIdentifier(unplaced ? undefined : board)
  const createLabel = createIssueLabel(unplaced ? null : board?.prefix)

  const [uploadStatusText, setUploadStatusText] = useState<string | null>(null)

  const syncDescription = () => {
    const markdown = editorRef.current?.getMarkdown()
    if (markdown != null) editor.setDescription(markdown)
  }

  // ── Eager uploads (EXP-878): the row exists before anything uploads
  // against it, so the description only ever carries final URLs. ─────────
  const uploadMedia = async (id: string, file: File) => {
    try {
      setUploadStatusText(`Preparing ${file.name}…`)
      const prepared = await prepareMediaUpload(file, (stage) =>
        setUploadStatusText(
          stage === `remuxing`
            ? `Converting ${file.name} to MP4…`
            : `Preparing ${file.name}…`
        )
      )
      setUploadStatusText(`Uploading ${prepared.file.name}…`)
      const uploaded = await uploadDraftMediaFile(id, prepared, {
        onProgress: (percent) =>
          setUploadStatusText(`Uploading ${prepared.file.name}… ${percent}%`),
      })
      editorRef.current?.insertMedia({
        label: uploaded.filename,
        src: uploaded.url,
      })
      syncDescription()
      const hint = mediaPlayabilityHint(uploaded)
      if (hint) toast.message(hint)
    } finally {
      setUploadStatusText(null)
    }
  }
  const uploads = useDraftUploads({
    beginUpload: editor.beginUpload,
    endUpload: editor.endUpload,
    upload: async ({ file, kind, asFile }) => {
      const id = await editor.ensureDraft()
      if (kind === `media`) return uploadMedia(id, file)
      if (kind === `image`) {
        const uploaded = await uploadDraftAttachment(id, file)
        editorRef.current?.insertImage({ alt: file.name, src: uploaded.url })
        syncDescription()
        return
      }
      const uploaded = await uploadDraftAttachment(id, file, { asFile })
      editor.addFile({
        id: uploaded.id,
        filename: uploaded.filename,
        contentType: uploaded.contentType,
        sizeBytes: uploaded.sizeBytes,
        url: uploaded.url,
        asFile: uploaded.asFile ?? asFile,
      })
    },
  })
  const hasContent = editor.hasContent || uploads.failed.length > 0 || uploads.uploading
  // #EXP-3045: leaving waits for the files still uploading. One that did not
  // upload keeps the page: leaving would drop it. Its toast says why.
  const saveAndLeave = async () =>
    ((uploads.failed.length === 0 && !uploads.uploading) || (await uploads.finish())) && (await editor.leave())

  // LAST USED (scope-picker.json): a filed issue's board leads its surface.
  // #EXP-3045: no issue before every file is up; one press at a time.
  const creatingRef = useRef(false)
  const createIssue = async () => {
    if (creatingRef.current) return null
    creatingRef.current = true
    try {
      if (!(await uploads.settle(() => void createRef.current()))) return null
      return await fileIssue()
    } finally {
      creatingRef.current = false
    }
  }
  const fileIssue = async () => {
    const target = board
    const created = await editor.create()
    if (created && target) {
      writeScopeUse(me, fromShare ? `share` : `issue`, { teamId: target.teamId, boardId: target.id })
    }
    return created
  }

  // EXP-1162: the detail chrome — the title row scrolls away under the
  // header, which then breaks into the collapsed title.
  const [mobileHeaderRef, mobileHeaderSize] = useMeasuredSize()
  const [clusterRef, clusterSize] = useMeasuredSize()
  const [trayRef, traySize] = useMeasuredSize()
  const {
    scrollRef,
    titleRef,
    collapsed: titleCollapsed,
  } = useTitleCollapsed(isMobile ? mobileHeaderSize.height : WORK_BAR_HEIGHT)

  // Back = the list this draft was opened from, else its board.
  // `ignoreBlocker`: only the page's OWN exits (a discarded-elsewhere toast)
  // pass the leave blocker unasked; Back goes through it.
  const goBack = useCallback(
    (ignoreBlocker = false) => {
      if (fromShare) {
        void navigate({ to: `/share`, ignoreBlocker })
        return
      }
      void navigate({
        ...((originListNavigation(teamSlug, parseOrigin(from)) ?? {
          to: `/t/$teamSlug/boards/$boardSlug`,
          params: { teamSlug, boardSlug: board?.slug ?? `` },
          search: {},
        }) as object),
        ignoreBlocker,
      } as never)
    },
    [navigate, teamSlug, from, board?.slug, fromShare]
  )

  const goBackRef = useRef(goBack)
  goBackRef.current = goBack

  // EXP-1272: a reopened draft WITH content saves through the blocker's
  // `keep` (which stays on a failed save); writing here too would toast
  // twice. An emptied one still writes here (the delete).
  const handleBack = () => {
    if (draftExitPrompt(hasContent, editor.reopened) !== `keep`) {
      void editor.leave()
    }
    goBack()
  }

  const handleCreate = async () => {
    if (!editor.canCreate) return
    const created = await createIssue()
    if (!created) return
    land(
      draftLandingNavigation({
        teamSlug,
        chatId: editor.chatId,
        boardSlug: created.boardSlug ?? board?.slug ?? ``,
        issueId: created.id,
        identifier: created.identifier,
        from,
      })
    )
  }

  // ── Leaving (EXP-1212): any in-app navigation to another path is HELD
  // while the draft has content and no Create is in flight (R2). Read
  // through refs so the blocker registers once; the browser's own unload is
  // never held.
  // Known limit (not fixed): a held browser Forward or multi-step history
  // pop answered with "stay" can leave the URL one step off — that is
  // @tanstack/history's own blocker behaviour.
  const hasContentRef = useRef(hasContent)
  hasContentRef.current = hasContent
  const reopenedRef = useRef(editor.reopened)
  reopenedRef.current = editor.reopened
  const isCreatingRef = useRef(editor.isCreating)
  isCreatingRef.current = editor.isCreating
  const leaveWriteRef = useRef(saveAndLeave)
  leaveWriteRef.current = saveAndLeave
  const exitPromptFor = useCallback(
    ({
      current,
      next,
    }: {
      current: { pathname: string }
      next: { pathname: string }
    }) =>
      next.pathname === current.pathname || isCreatingRef.current()
        ? (`none` as const)
        : draftExitPrompt(hasContentRef.current, reopenedRef.current),
    []
  )
  const shouldBlockLeave = useCallback(
    (args: { current: { pathname: string }; next: { pathname: string } }) =>
      exitPromptFor(args) === `leave`,
    [exitPromptFor]
  )
  // EXP-1272: a REOPENED draft never asks — leaving runs the dialog's Keep
  // (the same leave write) and goes on. A save that fails holds the
  // navigation with no dialog: the page stays, its toast says why.
  const shouldHoldForKeep = useCallback(
    async (args: {
      current: { pathname: string }
      next: { pathname: string }
    }) => exitPromptFor(args) === `keep` && !(await leaveWriteRef.current()),
    [exitPromptFor]
  )
  useBlocker({
    shouldBlockFn: shouldHoldForKeep,
    enableBeforeUnload: false,
  })
  const blocker = useBlocker({
    shouldBlockFn: shouldBlockLeave,
    enableBeforeUnload: false,
    withResolver: true,
  })
  const [leaveBusy, setLeaveBusy] = useState(false)
  // One answer per held navigation (R6): a second click before the
  // disabled state renders never replays it.
  const leaveBusyRef = useRef(false)
  // Run the choice, then continue to the HELD destination; a choice that
  // failed (a Create the server refused, a "Keep" whose save failed) stays
  // on the page — its toast already said why — and drops the held
  // navigation (R3). A choice that CONSUMED the draft (Create, Discard)
  // never replays the held push (`proceed`): that keeps this draft's entry
  // in history and lands Back on an empty New issue page at the consumed
  // id. It resets the blocker and REPLACES the entry with the destination
  // instead. Save draft keeps the entry (Back reopens the draft); a held
  // Back/Forward has no push to replace and goes on as held.
  const resolveLeave = async (
    choice: () => Promise<boolean>,
    consumed = false
  ) => {
    if (blocker.status !== `blocked` || leaveBusyRef.current) return
    const { proceed, reset, next, action } = blocker
    leaveBusyRef.current = true
    setLeaveBusy(true)
    const ok = await choice()
    leaveBusyRef.current = false
    setLeaveBusy(false)
    if (!ok) {
      reset()
      return
    }
    if (consumed && action === `PUSH`) {
      reset()
      void navigate({
        to: next.pathname,
        search: next.search,
        replace: true,
        ignoreBlocker: true,
      } as never)
      return
    }
    proceed()
  }
  const leaveCreate = () =>
    resolveLeave(async () => (await createIssue()) !== null, true)
  const leaveKeep = () => resolveLeave(saveAndLeave)
  const leaveDiscard = () => resolveLeave(() => editor.discard(), true)
  // R5: the dialog opens on its default "Create issue" (or "Save draft"
  // while Create is disabled, no title), never on the destructive Discard
  // (`Prompt` never focuses a destructive answer).

  // Cmd/Ctrl+Enter anywhere on the page files it. Capture phase, so the
  // description editor never sees it as its own hard break. Only for keys
  // aimed INSIDE the page — never a dialog's or a picker's (portalled) own.
  const rootRef = useRef<HTMLDivElement>(null)
  const createRef = useRef(handleCreate)
  createRef.current = handleCreate
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== `Enter` || !(event.metaKey || event.ctrlKey)) return
      const target = event.target
      if (!(target instanceof Node) || !rootRef.current?.contains(target)) {
        return
      }
      if (
        target instanceof Element &&
        target.closest(
          `[role="dialog"],[role="menu"],[role="listbox"],[data-radix-popper-content-wrapper]`
        )
      ) {
        return
      }
      event.preventDefault()
      event.stopPropagation()
      void createRef.current()
    }
    document.addEventListener(`keydown`, onKeyDown, true)
    return () => document.removeEventListener(`keydown`, onKeyDown, true)
  }, [])

  const handleImageFiles = (files: File[]) => uploads.add(files, `image`)
  const handleMediaFiles = (files: File[]) => uploads.add(files, `media`)
  // Non-inline pastes/drops, and EVERY pick of a FILE path (the rail's
  // "Attach file", the Files paperclip: EXP-1247 `asFile`, images too)
  // become Files rows; nothing here enters the description.
  const handlePlainFiles = (files: File[], options?: { asFile?: boolean }) =>
    uploads.add(files, `file`, options?.asFile)
  const handleAttachFiles = (files: File[]) => handlePlainFiles(files, { asFile: true })

  // EXP-1635: the share lands through the page's own upload path (images
  // inline, video as media, the rest as files), once; the prefill autosaves
  // like anything typed.
  const sharePrefilled = useRef(false)
  useEffect(() => {
    // Uploads need the draft row, the row a board (#EXP-2249).
    if (!prefill || !share || unplaced || sharePrefilled.current) return
    sharePrefilled.current = true
    if (prefill.title && !editor.title) editor.setTitle(prefill.title)
    const { images, media, others } = partitionUploadFiles(share.files)
    if (images.length > 0) void handleImageFiles(images)
    if (media.length > 0) void handleMediaFiles(media)
    if (others.length > 0) void handlePlainFiles(others)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [unplaced])

  const disabled = editor.creating

  const createButton = (
    <Button
      size="sm"
      onClick={() => void handleCreate()}
      disabled={!editor.canCreate}
      data-testid="issue-draft-create"
    >
      {createLabel}
    </Button>
  )

  const collapsedTitle = (align: `start` | `center`) => (
    <CollapsedTitle
      align={align}
      identifier={ISSUE_DRAFT_COPY.header}
      title={editor.title.trim() || ISSUE_DRAFT_COPY.untitled}
    />
  )

  const titleInput = (
    <IssueTitleInput
      value={editor.title}
      onChange={editor.setTitle}
      onBlur={editor.onTitleBlur}
      onEnter={() => editorRef.current?.focus()}
      placeholder={ISSUE_DRAFT_COPY.titlePlaceholder}
      readOnly={disabled}
      autoFocus
    />
  )

  // EXP-1284: where a "New issue in this chat" draft files.
  const chatRow = (
    <DraftChatRow
      chatId={editor.chatId}
      teamId={teamId}
      teamSlug={teamSlug}
      className="px-5 pt-1 pb-2"
    />
  )

  // #EXP-2249: where the issue goes: the draft's first line; a share leads
  // with share-targets.json `issuePage`'s Create in group instead.
  const scopeValue = {
    teamId: unplaced ? null : (board?.teamId ?? null),
    boardId: unplaced ? null : (board?.id ?? null),
    teamIds: null,
  }
  const reason =
    !handPicked && !editor.reopened && live.scope && live.scope.boardId === board?.id ? live.scope.reason : null
  const scopeTeams = scope?.teams ?? []
  const picker = {
    mode: `teamBoard` as const,
    teams: scopeTeams,
    boards,
    value: scopeValue,
    resolved: live.scope,
    recents: scope?.recents,
    reason,
    flash: live.flash,
    disabled,
    title: SCOPE_SELECT_COPY.createTitle,
    onPick: (option: { board: string | null }) => {
      if (option.board) pickBoard(option.board)
    },
  }
  // #EXP-2668 (scope-picker.json `chip`): where the issue goes is its FIRST
  // property chip (glyph in the board's colour, Team › Board), the next
  // identifier muted after it.
  const boardChip = (
    <>
      <ScopePicker
        {...picker}
        asPill
        trigger={
          <Pill mode="action" disabled={disabled} data-testid={SCOPE_CHIP_TEST_ID}>
            <BoardGlyph board={!unplaced && board ? board : { color: BOARD_FALLBACK_COLOR }} className="size-3.5" />
            <span className="max-w-[14rem] truncate">{scopeChipLabel({ ...scopeWorld(scopeTeams, boards), value: scopeValue })}</span>
          </Pill>
        }
      />
      {nextIdentifier && (
        <span className="shrink-0 font-mono text-xs text-muted-foreground" data-testid="issue-draft-next-identifier">
          {nextIdentifier}
        </span>
      )}
    </>
  )
  const { copy: issuePageCopy, recentChips } = SHARE_TARGETS.issuePage
  const world = scopeWorld(scopeTeams, boards)
  const chips = fromShare
    ? (
        scopeOptions({
          ...world,
          mode: `teamBoard`,
          recents: [...(scope?.recents ?? [])],
          resolved: live.scope,
        }).find((section) => section.id === `suggested`)?.options ?? []
      ).slice(0, recentChips)
    : []
  const shareScope = (
    <div className="flex flex-col gap-3 px-4 pt-3" data-testid="share-issue-scope">
      <div>
        <GlassSectionHeader label={issuePageCopy.createIn} />
        <GlassGroup>
          <ScopePicker
            {...picker}
            trigger={
              <PickerTrigger
                variant="row"
                label={issuePageCopy.team}
                value={scopeTeams.find((team) => team.id === scopeValue.teamId)?.name}
                placeholder={SCOPE_PICKER_COPY.chooseTeam}
                disabled={disabled}
                data-testid="share-issue-team"
              />
            }
          />
          <ScopePicker
            {...picker}
            trigger={
              <PickerTrigger
                variant="row"
                label={issuePageCopy.board}
                value={unplaced || !board ? undefined : `${board.name} · ${board.prefix}`}
                placeholder={SCOPE_PICKER_COPY.chooseBoard}
                disabled={disabled}
                data-testid="share-issue-board"
              />
            }
          />
        </GlassGroup>
      </div>
      {chips.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {chips.map((option) => (
            <Pill
              key={option.id}
              mode="select"
              selected={option.board === scopeValue.boardId}
              disabled={disabled}
              data-testid={`share-issue-recent-${option.id}`}
              onClick={() => picker.onPick(option)}
            >
              {scopePillLabel({
                ...world,
                mode: `teamBoard`,
                value: { teamId: option.team, boardId: option.board, teamIds: null },
              })}
            </Pill>
          ))}
        </div>
      )}
      {share && <SharePreview share={share} />}
    </div>
  )
  const shareSubmit = (
    <div className="px-4 pt-4">
      <Button
        className="w-full"
        onClick={() => void handleCreate()}
        disabled={!editor.canCreate}
        data-testid="issue-draft-create"
      >
        {createLabel}
      </Button>
    </div>
  )

  const tray = (
    <PropertiesTrayCard>
      <div className="min-w-0 flex-1">
        <IssuePropertiesPanel
          className="md:px-0"
          status={editor.status}
          onStatusChange={editor.setStatus}
          priority={editor.priority}
          onPriorityChange={editor.setPriority}
          assigneeId={editor.assigneeId}
          assigneeAgentId={editor.assigneeAgentId}
          onAssigneeChange={editor.setAssignee}
          users={users}
          teamId={teamId}
          selectedLabelIds={editor.labelIds}
          onToggleLabel={editor.toggleLabel}
          dueDate={editor.dueDate}
          onDueDateSelect={editor.setDueDate}
          boardColor={board?.color ?? BOARD_FALLBACK_COLOR}
          boardPrefix={board?.prefix ?? ``}
          hideBoard
          leading={boardChip}
          creatableOnly
          disabled={disabled}
        />
      </div>
    </PropertiesTrayCard>
  )

  const descriptionEditor = (
    <div className="max-md:px-1">
      <MarkdownEditor
        ref={editorRef}
        markdown={editor.description}
        editable={!disabled}
        // EXP-1191: the caret scrolls clear of the sticky bar + tray.
        topScrollInset={
          isMobile ? undefined : WORK_BAR_HEIGHT + traySize.height
        }
        onChange={editor.setDescription}
        onBlur={editor.onDescriptionBlur}
        placeholder={ISSUE_DRAFT_COPY.descriptionPlaceholder}
        imageUpload={{
          enabled: !disabled,
          uploading: editor.uploading,
          statusText: uploadStatusText,
          onFiles: handleImageFiles,
          onMediaFiles: handleMediaFiles,
          onOtherFiles: handlePlainFiles,
        }}
      />
    </div>
  )

  // What did not upload stays listed: no address yet, so only removable.
  const files = [
    ...editor.files,
    ...uploads.failed.map(({ key, file }) => ({
      id: key,
      filename: file.name,
      contentType: file.type,
      sizeBytes: file.size,
      url: null,
    })),
  ]
  const filesSection = (
    <FilesSectionView
      files={files}
      readOnly={disabled}
      onAttach={handleAttachFiles}
      onDelete={async (file) =>
        uploads.failed.some((item) => item.key === file.id) ? uploads.remove(file.id) : editor.removeFile(file)
      }
      uploading={editor.uploading}
    />
  )

  // EXP-1212: the held navigation's three answers, Thunderbird's save
  // prompt: a quiet destructive Discard set apart on the leading edge, then
  // Save draft (the plain pill) and the DEFAULT Create issue (the primary
  // pill, trailing, initial focus, so Enter creates; disabled without a
  // title, then Save draft takes the focus). No ✕: dismissing (Esc, scrim)
  // stays on the page.
  const leaveDialog = (
    <Prompt
      open={blocker.status === `blocked`}
      onOpenChange={() => {}}
      onDismiss={() => blocker.reset?.()}
      busy={leaveBusy}
      data-testid="issue-draft-leave-dialog"
      title={ISSUE_DRAFT_COPY.leave.title}
      actions={[
        {
          label: ISSUE_DRAFT_COPY.leave.discard,
          role: `quietDestructive`,
          onSelect: () => void leaveDiscard(),
        },
        {
          label: ISSUE_DRAFT_COPY.leave.keep,
          // No board yet: there is nowhere to keep it.
          disabled: unplaced,
          autoFocus: !editor.canCreate,
          onSelect: () => void leaveKeep(),
        },
        {
          label: ISSUE_DRAFT_COPY.leave.create,
          role: `primary`,
          disabled: !editor.canCreate,
          onSelect: () => void leaveCreate(),
        },
      ]}
    />
  )

  if (isMobile) {
    return (
      <div
        ref={rootRef}
        className={MOBILE_DETAIL_SCREEN_CLASS}
        data-testid="issue-draft-page"
      >
        <MobileDetailHeader
          overlay
          ref={mobileHeaderRef}
          title={
            titleCollapsed ? (
              collapsedTitle(`start`)
            ) : (
              <span>{ISSUE_DRAFT_COPY.header}</span>
            )
          }
          backLabel="Back"
          onBack={handleBack}
          menu={
            fromShare ? undefined : (
            <Pill
              size="md"
              mode="action"
              primary
              onClick={() => void handleCreate()}
              disabled={!editor.canCreate}
              data-testid="issue-draft-create"
            >
              {createLabel}
            </Pill>
            )
          }
        />
        <div
          ref={scrollRef}
          className={`flex-1 overflow-y-auto pb-[max(2rem,env(safe-area-inset-bottom))] ${FAB_CLEARANCE_CLASS}`}
          style={{ paddingTop: mobileHeaderSize.height }}
        >
          {fromShare && shareScope}
          <div ref={titleRef}>{titleInput}</div>
          {chatRow}
          {!fromShare && tray}
          <div className="pt-2">{descriptionEditor}</div>
          {filesSection}
          {fromShare && shareSubmit}
        </div>
        {leaveDialog}
      </div>
    )
  }

  return (
    <div
      ref={rootRef}
      className="flex h-full min-h-0 flex-col"
      data-testid="issue-draft-page"
    >
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
          <div
            ref={scrollRef}
            // #EXP-1872: the files section scrolls clear of the Assistant FAB.
            className={`min-h-0 flex-1 overflow-y-auto ${FAB_CLEARANCE_CLASS}`}
            data-detail-scroll=""
          >
            <WorkHeader
              floating
              edge={false}
              collapsed={titleCollapsed}
              title={collapsedTitle(`start`)}
              trailingRef={clusterRef}
              trailing={fromShare ? undefined : createButton}
            />
            <div className={WORK_COLUMN_CLASS}>
              {fromShare && shareScope}
              <div ref={titleRef} className="pt-2" style={{ paddingRight: clusterSize.width }}>
                {titleInput}
              </div>
              {chatRow}
            </div>
            {/* EXP-1191: the tray stays in view, like the issue's. */}
            {!fromShare && (
              <WorkStickyTray ref={trayRef} collapsed={titleCollapsed}>
                {tray}
              </WorkStickyTray>
            )}
            <div className={cn(WORK_COLUMN_CLASS, `pb-8`)}>
              {descriptionEditor}
              {filesSection}
              {fromShare && shareSubmit}
            </div>
          </div>
        </div>
      </div>
      {leaveDialog}
    </div>
  )
}
