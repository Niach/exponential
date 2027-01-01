import { useEffect, useRef, useState } from "react"
import { issueDraftPick } from "@exp/domain-contract/issue-draft"
import { assigneeWrite, type IssueAssignee } from "@/lib/issue-assignee"
import type { Board, Issue, IssueDraft, User } from "@/db/schema"
import { issueCollection } from "@/lib/collections"
import { toIssueDescription, type IssuePriority } from "@/lib/domain"
import {
  ISSUE_DRAFT_AUTOSAVE_MS,
  ISSUE_DRAFT_DISCARDED_GRACE_MS,
  canCreateDraft,
} from "@/lib/issue-draft-page"
import {
  draftFate,
  hasDraftContent,
  toDialogSeed,
  toUpsertInput,
  type DraftSnapshot,
} from "@/lib/issue-drafts"
import { trpcErrorCode } from "@/lib/trpc-error"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { useIssueFromDraft } from "@/hooks/use-issue-drafts"
import {
  isFallbackStatusOption,
  statusUpdatePayload,
  type StatusRowOption,
} from "@/lib/team-statuses"
import { useTeamStatusesContext } from "@/hooks/use-team-statuses"
import { trpc } from "@/lib/trpc-client"
import type { FilesSectionFile, UploadedFilesSectionFile } from "@/components/issue-files-section"

// EXP-1170: the New issue page's controller — the issue detail in DRAFT mode.
// Everything the page holds lands in ONE `issue_drafts` row through ONE
// coalesced, serialised write:
//
//   * 800 ms (`ISSUE_DRAFT_AUTOSAVE_MS`) after the last title/description
//     edit; at once on a property pick; at once on a title/description blur,
//     on leaving (Back, any navigation, unmount, `pagehide`) and before
//     Create. Every write is the FULL row (`toUpsertInput`), read from the
//     latest render when it RUNS, so a snapshot that changed mid-request is
//     written after it and an identical one is skipped.
//   * A row is only ever created by content (`hasDraftContent`): chips alone
//     never write. An existing row emptied out is deleted on leave.
//   * The first eager upload needs the row first (`ensureDraft`, cached per
//     page: five pasted images insert one row).
//   * Create flushes, files the issue with `draftId` (the server consumes the
//     row in the same transaction) and finalises the page so the leave write
//     never resurrects it. Discard deletes and finalises.
//   * EXP-1231: the same draft may be open elsewhere (another tab, another
//     device). The page watches its row through the shape (`draftFate`): an
//     issue carrying this draft id = created elsewhere, the page finalises
//     and the caller lands on it; the row seen synced and gone with no such
//     issue = discarded elsewhere once `ISSUE_DRAFT_DISCARDED_GRACE_MS` has
//     passed (writes are held meanwhile; a row that returns resumes them).
//     The page's own Create and Discard never trip it (a FAILED Create
//     re-judges what the shape said meanwhile). The server refuses an
//     upsert of a consumed id (CONFLICT): that failure is not a save
//     error, the page only stops WRITING (`consumedRef`) and keeps
//     watching, the shape is about to land the issue.

export interface IssueDraftEditorOptions {
  draftId: string
  teamId: string
  /** The board a fresh draft files onto (`?board=`, else the default). */
  initialBoardId: string
  /** The group status a "+" seeded (`?status=`). */
  initialStatusId?: string | null
  /** EXP-1635: a share's prefill of a FRESH draft. */
  initialTitle?: string
  initialDescription?: string
  /** EXP-1284: `New issue in this chat` (`?chat=`, a root session id) —
   *  the created issue is linked into that chat
   *  (`issues.create({sessionId})`, EXP-1291). */
  chatId?: string | null
  /** The synced row — LIVE. Seeds the page ONCE when present on open;
   *  afterwards only its presence is read (EXP-1231). */
  draft?: IssueDraft
  boards: readonly Board[]
  labels: readonly { id: string }[]
  users: readonly User[]
  /** EXP-1231: another client consumed the draft. `created` = land on the
   *  issue (as the page's own Create does); `discarded` = leave. The page
   *  has already stopped writing when this fires. */
  onConsumedElsewhere?: (consumed: DraftConsumedElsewhere) => void
  /** #EXP-2249: no board is picked yet (the resolver had no default): nothing
   *  is written and Create waits for a pick. */
  unplaced?: boolean
}

export type DraftConsumedElsewhere =
  | { kind: `created`; issue: Issue }
  | { kind: `discarded` }

export interface CreatedIssue {
  id: string
  identifier: string
  boardSlug: string | null
}

type WriteMode = `edit` | `leave`

export function useIssueDraftEditor({
  draftId,
  teamId: routeTeamId,
  initialBoardId,
  initialStatusId = null,
  initialTitle = ``,
  initialDescription = ``,
  chatId: requestedChatId = null,
  draft,
  boards,
  labels,
  users,
  onConsumedElsewhere,
  unplaced = false,
}: IssueDraftEditorOptions) {
  const { resolve: resolveStatus } = useTeamStatusesContext()
  // EXP-1231: the issue created from this draft, wherever that happened.
  const createdElsewhere = useIssueFromDraft(draftId)

  // Seeded ONCE from the row present on open; later shape echoes of our own
  // writes must never overwrite what is being typed.
  const [seed] = useState(() =>
    draft ? toDialogSeed(draft, { boards, labels, users }) : null
  )
  const [title, setTitleState] = useState(seed?.title ?? initialTitle)
  const [description, setDescriptionState] = useState(seed?.description ?? initialDescription)
  const [boardId, setBoardIdState] = useState(seed?.boardId ?? initialBoardId)
  // #EXP-2125: a pick of another team's board moves the draft there; the
  // page's URL (and with it `routeTeamId`, its users and its statuses)
  // follows, `moving` until it did.
  const [teamId, setTeamId] = useState(routeTeamId)
  const moving = teamId !== routeTeamId
  const [statusId, setStatusId] = useState<string | null>(
    seed ? seed.statusId : initialStatusId
  )
  const [priority, setPriorityState] = useState<IssuePriority>(
    seed?.priority ?? `none`
  )
  // In a solo team (exactly one human member) the assignee control is hidden
  // and new issues default to the sole member — the server's own default.
  // Applied in the INITIAL state too, so the reopened row's "already
  // written" key below includes it and merely looking at a draft never
  // rewrites it. `users` length 0 = still loading, never a genuine empty.
  const soleMemberId = !moving && users.length === 1 ? users[0].id : null
  // #EXP-1383: a draft assigned to an agent keeps it (no sole-member
  // default over it); the two columns stay exclusive.
  const [assigneeAgentId, setAssigneeAgentIdState] = useState<string | null>(
    seed?.assigneeAgentId ?? null
  )
  const [assigneeId, setAssigneeIdState] = useState<string | null>(
    seed?.assigneeAgentId ? null : (soleMemberId ?? seed?.assigneeId ?? null)
  )
  const [labelIds, setLabelIds] = useState<string[]>(seed?.labelIds ?? [])
  const [dueDate, setDueDateState] = useState<string | null>(
    seed?.dueDate ?? null
  )
  // EXP-1284: the chat this draft files into — a reopened draft keeps its
  // own (persisted by the upsert), a fresh page takes `?chat=`.
  const [chatId] = useState<string | null>(
    seed ? seed.sessionId : requestedChatId
  )
  const [files, setFiles] = useState<UploadedFilesSectionFile[]>([])
  const [creating, setCreating] = useState(false)
  // Eager uploads in flight (the page reports them): Create waits for them,
  // or the issue would be filed without the file the person just dropped.
  const [uploadCount, setUploadCount] = useState(0)
  // Bumped by every property pick; the effect below flushes once the pick
  // has rendered into the snapshot.
  const [chipVersion, setChipVersion] = useState(0)

  // `null` = no pick: the team's Backlog builtin, resolved live so a late
  // `issue_statuses` snapshot upgrades the constructed fallback in place.
  const status: StatusRowOption = resolveStatus({
    status: `backlog`,
    statusId,
  })

  const snapshotRef = useRef<DraftSnapshot>(null as unknown as DraftSnapshot)
  snapshotRef.current = {
    id: draftId,
    teamId,
    boardId,
    title,
    description,
    // A constructed fallback row has no real id — the draft then carries NULL
    // and resolves to the team's Backlog, which is what it means anyway.
    statusId: moving || isFallbackStatusOption(status) ? null : status.id,
    priority,
    assigneeId,
    assigneeAgentId,
    labelIds,
    dueDate,
    sessionId: chatId,
    attachmentCount: files.length,
  }
  const statusRef = useRef(status)
  statusRef.current = status
  const boardsRef = useRef(boards)
  boardsRef.current = boards

  const rowExistsRef = useRef(draft != null)
  // EXP-1272: the row existed when the page OPENED (a Drafts list, a link to
  // a saved draft) — fixed for the page's life, unlike `rowExistsRef`.
  const [reopened] = useState(draft != null)
  // What the row holds as far as this page knows: the reopened row's own
  // payload, so leaving an untouched draft writes nothing.
  const lastWrittenRef = useRef<string | null>(null)
  const initializedRef = useRef(false)
  if (!initializedRef.current) {
    initializedRef.current = true
    if (draft) lastWrittenRef.current = JSON.stringify(toUpsertInput(snapshotRef.current))
  }
  // A reopened draft's attachments are a fetch: until it SUCCEEDED the page
  // cannot know the row holds no file, so an emptied title/description must
  // not delete it (and its files) on leave. A fresh page has none to load.
  const filesLoadedRef = useRef(draft == null)
  const uploadCountRef = useRef(0)
  const failedWritesRef = useRef(0)
  const ensureDraftRef = useRef<Promise<string> | null>(null)
  const writeChainRef = useRef<Promise<void>>(Promise.resolve())
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const finalizedRef = useRef(false)
  const creatingRef = useRef(false)
  // EXP-1212 (R2): the WHOLE Create, from its first flush to the server's
  // answer. `creatingRef` above only covers the request itself (it mutes
  // the autosave, which the pre-create flush still needs); this one gates
  // the leave prompt and Discard.
  const createInFlightRef = useRef(false)
  // EXP-1231: the row has been seen synced during this page's life (the
  // seed, or the echo of our first write) — only then can it be "gone".
  const seenRef = useRef(draft != null)
  // EXP-1231: the row vanished with no issue claiming it; writes are held
  // until it returns or the grace runs out (then the page is left).
  const holdRef = useRef(false)
  const graceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  // EXP-1231: the server said the draft is consumed (CONFLICT). Nothing is
  // written again, but the page is NOT finalised: the fate effect still has
  // to land it on the issue once the shape delivers it (the CONFLICT usually
  // arrives first). Same as the natives: iOS keeps `finished` false, Android
  // never seals on it.
  const consumedRef = useRef(false)
  const unplacedRef = useRef(unplaced)
  unplacedRef.current = unplaced
  const onConsumedElsewhereRef = useRef(onConsumedElsewhere)
  onConsumedElsewhereRef.current = onConsumedElsewhere

  const clearTimer = () => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current)
      timerRef.current = null
    }
  }

  /** Serialise a write behind every earlier one; the chain never rejects. */
  const enqueue = (task: () => Promise<void>): Promise<void> => {
    const next = writeChainRef.current.then(task, task)
    writeChainRef.current = next.catch(() => undefined)
    return next
  }

  const writeTask = (mode: WriteMode) => async () => {
    if (
      finalizedRef.current ||
      consumedRef.current ||
      creatingRef.current ||
      holdRef.current ||
      unplacedRef.current
    )
      return
    const snapshot = snapshotRef.current
    if (hasDraftContent(snapshot)) {
      const input = toUpsertInput(snapshot)
      const key = JSON.stringify(input)
      if (rowExistsRef.current && key === lastWrittenRef.current) return
      // `flush` decides what a failure says (most fail quietly).
      await trpc.issueDrafts.upsert.mutate(input, SKIP_ERROR_TOAST)
      rowExistsRef.current = true
      lastWrittenRef.current = key
      return
    }
    // Emptied out: the row goes, but only on the way out — mid-edit an empty
    // field is just a moment between two thoughts — and only once the
    // attachments are known to be none.
    if (mode === `leave` && rowExistsRef.current && filesLoadedRef.current) {
      await trpc.issueDrafts.delete.mutate({ id: snapshot.id }, SKIP_ERROR_TOAST)
      rowExistsRef.current = false
      lastWrittenRef.current = null
      ensureDraftRef.current = null
    }
  }

  /**
   * Write NOW (cancelling a pending debounce). Never rejects: resolves
   * `true` when the write landed (or had nothing to do), `false` when it
   * failed. Debounced writes fail quietly (the next one retries with the
   * full row), but a failed LEAVE write — the last chance — and a second
   * failure in a row say so once.
   */
  const flush = (mode: WriteMode = `edit`): Promise<boolean> => {
    clearTimer()
    return enqueue(writeTask(mode)).then(
      () => {
        failedWritesRef.current = 0
        return true
      },
      (error: unknown) => {
        // EXP-1231: the server refused a draft an issue was already created
        // from (another client beat this write). Nothing to save any more:
        // writes stop, the shape lands the issue and the fate effect takes
        // the page there (never `finalizedRef`, or it could not).
        if (trpcErrorCode(error) === `CONFLICT`) {
          consumedRef.current = true
          clearTimer()
          return true
        }
        failedWritesRef.current += 1
        if (mode === `leave` || failedWritesRef.current === 2) {
          // FEED-79: an upsert is idempotent, so Retry writes it again.
          failedAction(`save`, `the draft`, error, { retry: () => void flush(mode) })
        }
        return false
      }
    )
  }

  const schedule = () => {
    clearTimer()
    timerRef.current = setTimeout(() => {
      timerRef.current = null
      void flush(`edit`)
    }, ISSUE_DRAFT_AUTOSAVE_MS)
  }

  /** The leave write. EXP-1212 (R3): `false` = it failed (and said so), so
   *  "Save draft" stays on the page. */
  const leave = () => flush(`leave`)

  // Property picks write at once — after the pick has rendered.
  useEffect(() => {
    if (chipVersion > 0) void flush(`edit`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chipVersion])

  useEffect(() => {
    if (soleMemberId && !snapshotRef.current.assigneeAgentId) setAssigneeIdState(soleMemberId)
  }, [soleMemberId])

  // Draft attachments are server-only (the attachments shape drops them), so
  // a reopened draft's Files section is a fetch, not a live query. EXP-1247:
  // the server lists Files rows only.
  useEffect(() => {
    if (!draft) return
    let cancelled = false
    void trpc.issueDrafts.listAttachments
      .query({ id: draftId })
      .then((rows) => {
        if (cancelled) return
        filesLoadedRef.current = true
        setFiles(
          rows.map((row) => ({
            id: row.id,
            filename: row.filename,
            contentType: row.contentType,
            sizeBytes: row.sizeBytes,
            url: row.url,
            asFile: row.asFile,
          }))
        )
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
    // The seed row decides it, once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // Leaving is a write: unmount (any navigation) and the tab going away.
  // Refs only, so the mount-time closures stay correct for the page's life.
  useEffect(() => {
    const onPageHide = () => void flush(`leave`)
    window.addEventListener(`pagehide`, onPageHide)
    return () => {
      window.removeEventListener(`pagehide`, onPageHide)
      void flush(`leave`)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // EXP-1231: what the shape says about the row. Never while the page's own
  // Create is in flight (its transaction deletes the row and lands the issue:
  // that is the page's own exit) nor after its own Create/Discard. Judged
  // whenever the shape changes AND after a failed Create, which may have
  // swallowed a verdict (the natives' `judgeFate()` after a create failure).
  const rowPresent = draft != null
  if (rowPresent) seenRef.current = true
  const rowPresentRef = useRef(rowPresent)
  rowPresentRef.current = rowPresent
  const createdElsewhereRef = useRef(createdElsewhere)
  createdElsewhereRef.current = createdElsewhere
  const createdElsewhereId = createdElsewhere?.id
  const clearGrace = () => {
    if (graceTimerRef.current !== null) {
      clearTimeout(graceTimerRef.current)
      graceTimerRef.current = null
    }
  }
  const judgeFate = () => {
    if (finalizedRef.current || createInFlightRef.current) return
    const issue = createdElsewhereRef.current
    const fate = draftFate(seenRef.current, rowPresentRef.current, issue?.id)
    if (fate.kind === `created` && issue) {
      clearGrace()
      holdRef.current = false
      finalizedRef.current = true
      clearTimer()
      onConsumedElsewhereRef.current?.({ kind: `created`, issue })
      return
    }
    if (fate.kind === `gone`) {
      holdRef.current = true
      if (graceTimerRef.current !== null) return
      graceTimerRef.current = setTimeout(() => {
        graceTimerRef.current = null
        // A Create in flight owns the exit; should it fail, its re-judge
        // arms a fresh grace (the hold stays on meanwhile).
        if (finalizedRef.current || createInFlightRef.current) return
        holdRef.current = false
        finalizedRef.current = true
        clearTimer()
        onConsumedElsewhereRef.current?.({ kind: `discarded` })
      }, ISSUE_DRAFT_DISCARDED_GRACE_MS)
      return
    }
    // Back (a resync, our own racing write landed): editing resumes, and
    // whatever was typed under the hold is written.
    clearGrace()
    if (holdRef.current) {
      holdRef.current = false
      schedule()
    }
  }
  useEffect(() => {
    judgeFate()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rowPresent, createdElsewhereId])
  useEffect(() => clearGrace, [])

  const bumpChips = () => setChipVersion((version) => version + 1)

  /**
   * Make sure the row exists before anything uploads against it (the upload
   * route needs it). Rides the write chain; cached, so concurrent uploads
   * insert one row.
   */
  const ensureDraft = (): Promise<string> => {
    // A discarded (or filed) page never brings its row back; neither does
    // one the server already called consumed.
    if (finalizedRef.current || consumedRef.current || unplacedRef.current) {
      return Promise.reject(new Error(`Draft discarded`))
    }
    if (rowExistsRef.current) return Promise.resolve(draftId)
    if (!ensureDraftRef.current) {
      ensureDraftRef.current = enqueue(async () => {
        if (finalizedRef.current || consumedRef.current) {
          throw new Error(`Draft discarded`)
        }
        if (rowExistsRef.current) return
        const input = toUpsertInput(snapshotRef.current)
        // The upload that needed the row toasts its failure.
        await trpc.issueDrafts.upsert.mutate(input, SKIP_ERROR_TOAST)
        rowExistsRef.current = true
        lastWrittenRef.current = JSON.stringify(input)
      })
        .then(() => draftId)
        .catch((error: unknown) => {
          // A failed ensure must not poison the page: the next upload retries.
          ensureDraftRef.current = null
          throw error
        })
    }
    return ensureDraftRef.current
  }

  const create = async (): Promise<CreatedIssue | null> => {
    if (creatingRef.current || finalizedRef.current) return null
    if (uploadCountRef.current > 0) return null
    if (!snapshotRef.current.title.trim() || unplacedRef.current) return null
    createInFlightRef.current = true
    setCreating(true)
    await flush(`edit`)
    creatingRef.current = true
    const snapshot = snapshotRef.current
    const statusOption = statusRef.current
    let created: { id: string; identifier: string }
    let txId: number
    try {
      const result = await trpc.issues.create.mutate({
        boardId: snapshot.boardId,
        title: snapshot.title.trim(),
        // EXP-314: real rows write `statusId`; a constructed fallback row
        // writes the anchor enum instead.
        ...statusUpdatePayload(statusOption),
        priority: snapshot.priority,
        assigneeId: snapshot.assigneeId ?? undefined,
        assigneeAgentId: snapshot.assigneeAgentId ?? undefined,
        // Already final `/api/attachments/{id}` URLs (eager uploads).
        description: toIssueDescription(snapshot.description) ?? undefined,
        dueDate: snapshot.dueDate ?? undefined,
        labelIds: snapshot.labelIds.length > 0 ? snapshot.labelIds : undefined,
        draftId: rowExistsRef.current ? draftId : undefined,
        ...(chatId ? { sessionId: chatId } : {}),
      }, SKIP_ERROR_TOAST)
      created = result.issue
      txId = result.txId
    } catch (error) {
      creatingRef.current = false
      createInFlightRef.current = false
      setCreating(false)
      // A create could file the issue twice: no Retry.
      failedAction(`create`, `the issue`, error)
      // EXP-1231: whatever the shape said while the Create was in flight
      // (the row gone or back, an issue claiming it) was not judged then;
      // and a grace that ran out meanwhile left the hold on. Judge it now.
      judgeFate()
      return null
    }
    // The create consumed the draft row in its own transaction.
    finalizedRef.current = true
    createInFlightRef.current = false
    clearTimer()
    try {
      // Land on a row that is already synced, never a "not found" flash.
      await issueCollection.utils.awaitTxId(txId)
    } catch {
      // The issue exists; the detail route catches up on its own.
    }
    const board = boardsRef.current.find((row) => row.id === snapshot.boardId)
    return {
      id: created.id,
      identifier: created.identifier,
      boardSlug: board?.slug ?? null,
    }
  }

  /** Throw the draft away: delete the row if there is one, write nothing on
   *  the way out. The caller navigates. EXP-1212 (R2): never while a Create
   *  is in flight — resolves `false` then, and the caller stays. */
  const discard = async (): Promise<boolean> => {
    if (createInFlightRef.current) return false
    if (finalizedRef.current) return true
    finalizedRef.current = true
    clearTimer()
    // An eager upload may still be creating the row: queue behind it.
    await writeChainRef.current
    if (!rowExistsRef.current) return true
    try {
      await trpc.issueDrafts.delete.mutate({ id: draftId }, SKIP_ERROR_TOAST)
      rowExistsRef.current = false
    } catch (error) {
      failedAction(`discard`, `the draft`, error)
    }
    return true
  }

  return {
    title,
    description,
    boardId,
    status,
    priority,
    assigneeId,
    assigneeAgentId,
    labelIds,
    dueDate,
    chatId,
    files,
    creating,
    uploading: uploadCount > 0,
    canCreate:
      !moving &&
      !unplaced &&
      canCreateDraft({
        title,
        creating,
        uploading: uploadCount > 0,
      }),
    // EXP-1212: what makes leaving ask. A reopened draft whose files are not
    // known yet counts as content, as it does for the leave write.
    hasContent:
      hasDraftContent(snapshotRef.current) || !filesLoadedRef.current,
    /** EXP-1272: a reopened draft leaves by saving (`keep`), never asking. */
    reopened,
    setTitle: (value: string) => {
      setTitleState(value)
      schedule()
    },
    setDescription: (value: string) => {
      // At once: a Create right after an upload reads it.
      snapshotRef.current = { ...snapshotRef.current, description: value }
      setDescriptionState(value)
      schedule()
    },
    /** A pick in the board picker (issue-draft.json `picks`): the sole
     *  member of another team lands with its users (the effect above). */
    setBoard: (board: { id: string; teamId: string }) => {
      const next = issueDraftPick({ ...snapshotRef.current, statusId }, board, null)
      setBoardIdState(next.boardId)
      setTeamId(next.teamId)
      setStatusId(next.statusId)
      setLabelIds([...next.labelIds])
      setAssigneeIdState(next.assigneeId)
      setAssigneeAgentIdState(next.assigneeAgentId)
      bumpChips()
    },
    setStatus: (option: StatusRowOption) => {
      setStatusId(isFallbackStatusOption(option) ? null : option.id)
      bumpChips()
    },
    setPriority: (value: IssuePriority) => {
      setPriorityState(value)
      bumpChips()
    },
    /** #EXP-1383: the pick as both columns, the cleared one null. */
    setAssignee: (value: IssueAssignee) => {
      const next = assigneeWrite(value)
      setAssigneeIdState(next.assigneeId)
      setAssigneeAgentIdState(next.assigneeAgentId)
      bumpChips()
    },
    toggleLabel: (labelId: string) => {
      setLabelIds((previous) =>
        previous.includes(labelId)
          ? previous.filter((id) => id !== labelId)
          : [...previous, labelId]
      )
      bumpChips()
    },
    setDueDate: (value: string | null) => {
      setDueDateState(value)
      bumpChips()
    },
    onTitleBlur: () => void flush(`edit`),
    onDescriptionBlur: () => void flush(`edit`),
    ensureDraft,
    /** The page reports each eager upload's start and end. */
    beginUpload: () => {
      uploadCountRef.current += 1
      setUploadCount(uploadCountRef.current)
    },
    endUpload: () => {
      uploadCountRef.current = Math.max(0, uploadCountRef.current - 1)
      setUploadCount(uploadCountRef.current)
    },
    /** An attachment already uploaded against the draft. */
    addFile: (file: UploadedFilesSectionFile) => {
      setFiles((previous) => [...previous, file])
      bumpChips()
    },
    /** Rejects with the message the Files section toasts (its own toast,
     *  so the link's generic one is skipped). */
    removeFile: async (file: FilesSectionFile) => {
      await trpc.attachments.delete.mutate({ id: file.id }, SKIP_ERROR_TOAST)
      setFiles((previous) => previous.filter((row) => row.id !== file.id))
    },
    /** EXP-1212 (R2): a Create is in flight (read live, not from a render). */
    isCreating: () => createInFlightRef.current,
    flush,
    leave,
    create,
    discard,
  }
}
