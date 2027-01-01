import type { ComponentProps, ReactNode } from "react"
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { TooltipProvider } from "@exp/ui"
import type { Board } from "@/db/schema"
import { IssueDraftPage } from "@/components/issue-draft-page"
import { ISSUE_DRAFT_COPY } from "@/lib/issue-draft-page"

// EXP-1212: the New issue page's two prompts. The draft controller and the
// router are stand-ins: what is under test is which prompt each exit raises
// and where each choice goes.

const mobileState = vi.hoisted(() => ({ mobile: false }))
const navigate = vi.hoisted(() => vi.fn())
type ShouldBlock = (args: {
  current: { pathname: string }
  next: { pathname: string }
}) => boolean
const HELD = { pathname: `/t/acme/inbox`, search: { tab: `my-issues` } }
const blockerState = vi.hoisted(() => ({
  status: `idle` as `idle` | `blocked`,
  // The held navigation: a push by default (the case that leaves the draft
  // entry behind), BACK for a popstate.
  action: `PUSH` as `PUSH` | `BACK`,
  proceed: vi.fn(),
  reset: vi.fn(),
  shouldBlockFn: null as null | ShouldBlock,
  /** EXP-1272: the resolver-less blocker a reopened draft's `keep` runs in. */
  keepFn: null as
    | null
    | ((args: Parameters<ShouldBlock>[0]) => Promise<boolean>),
  enableBeforeUnload: undefined as unknown,
}))
const editor = vi.hoisted(() => ({
  hasContent: true,
  reopened: false,
  canCreate: true,
  creating: false,
  create: vi.fn(),
  discard: vi.fn(async () => true),
  leave: vi.fn(async () => true),
  ensureDraft: vi.fn(async () => `d1`),
  beginUpload: vi.fn(),
  endUpload: vi.fn(),
  addFile: vi.fn(),
  /** EXP-1231: the options the page handed the controller (its callbacks). */
  options: null as null | { onConsumedElsewhere?: (consumed: unknown) => void },
}))
const toastMessage = vi.hoisted(() => vi.fn())
const toastError = vi.hoisted(() => vi.fn())
const filesView = vi.hoisted(() => ({
  onAttach: null as null | ((files: File[]) => Promise<void> | void),
  onDelete: null as null | ((file: { id: string }) => Promise<void>),
  files: [] as { id: string; filename: string; url: string | null }[],
}))
const uploads = vi.hoisted(() => ({ uploadDraftAttachment: vi.fn() }))
const pendingShare = vi.hoisted(() => ({ clear: vi.fn(async () => {}) }))

vi.mock(`@exp/ui`, async (importOriginal) => {
  // eslint-disable-next-line quotes -- esbuild rejects template literals inside typeof import()
  const actual = await importOriginal<typeof import("@exp/ui")>()
  return {
    ...actual,
    useIsMobile: () => mobileState.mobile,
    toast: { ...actual.toast, message: toastMessage },
    toastActionError: toastError,
  }
})
vi.mock(`@tanstack/react-router`, () => ({
  useNavigate: () => navigate,
  useBlocker: (opts: {
    shouldBlockFn: ShouldBlock
    enableBeforeUnload?: unknown
    withResolver?: boolean
  }) => {
    if (!opts.withResolver) {
      blockerState.keepFn = opts.shouldBlockFn as never
      return undefined
    }
    blockerState.shouldBlockFn = opts.shouldBlockFn
    blockerState.enableBeforeUnload = opts.enableBeforeUnload
    return blockerState.status === `blocked`
      ? {
          status: `blocked`,
          action: blockerState.action,
          next: { pathname: `/t/acme/inbox`, search: { tab: `my-issues` } },
          proceed: blockerState.proceed,
          reset: blockerState.reset,
        }
      : { status: `idle` }
  },
}))
vi.mock(`@/hooks/use-issue-draft-editor`, () => ({
  useIssueDraftEditor: (options: typeof editor.options) => {
    editor.options = options
    return {
    title: `Fix it`,
    description: ``,
    boardId: `b1`,
    status: null,
    priority: `none`,
    assigneeId: null,
    labelIds: [],
    dueDate: null,
    files: [],
    uploading: false,
    setTitle: vi.fn(),
    setDescription: vi.fn(),
    onTitleBlur: vi.fn(),
    onDescriptionBlur: vi.fn(),
    ...editor,
    isCreating: () => editor.creating,
    }
  },
}))
vi.mock(`@/hooks/use-detail-chrome`, () => ({
  useMeasuredSize: () => [() => {}, { width: 0, height: 0 }],
  useTitleCollapsed: () => ({
    scrollRef: () => {},
    titleRef: () => {},
    collapsed: false,
  }),
}))
vi.mock(`@/components/issue-editor/markdown-editor`, () => ({
  MarkdownEditor: () => null,
  partitionUploadFiles: (files: File[]) => ({
    images: files.filter((file) => file.type.startsWith(`image/`)),
    media: [],
    others: files.filter((file) => !file.type.startsWith(`image/`)),
  }),
}))
vi.mock(`@/components/issue-files-section`, () => ({
  FilesSectionView: (props: typeof filesView) => {
    filesView.onAttach = props.onAttach
    filesView.onDelete = props.onDelete
    filesView.files = props.files
    return null
  },
}))
// #EXP-2668: the panel's own chips stand in as one Status marker after the
// page's leading board chip.
vi.mock(`@/components/issue-properties-panel`, () => ({
  IssuePropertiesPanel: (props: { leading?: ReactNode }) => (
    <div data-testid="issue-draft-chips">
      {props.leading}
      <span data-testid="issue-draft-status-chip" />
    </div>
  ),
}))
vi.mock(`@/hooks/use-next-issue-identifier`, () => ({
  useNextIssueIdentifier: (board?: { prefix: string }) => (board ? `${board.prefix}-8` : null),
}))
vi.mock(`@/lib/storage/issue-image-upload`, () => uploads)
vi.mock(`@/lib/share/pending-share`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  clearPendingShare: pendingShare.clear,
}))
vi.mock(`@/lib/storage/media-upload`, () => ({
  mediaPlayabilityHint: () => null,
  prepareMediaUpload: vi.fn(),
  uploadDraftMediaFile: vi.fn(),
}))

const board = { id: `b1`, slug: `web`, name: `Web`, prefix: `WEB`, teamId: `t1`, sortOrder: 1 } as Board

function renderPage(props: Partial<ComponentProps<typeof IssueDraftPage>> = {}) {
  return render(
    <TooltipProvider>
      <IssueDraftPage
      draftId="d1"
      teamId="t1"
      teamSlug="acme"
      boards={[board]}
      users={[]}
      labels={[]}
      initialBoardId="b1"
      {...props}
      />
    </TooltipProvider>
  )
}

beforeEach(() => {
  mobileState.mobile = false
  navigate.mockReset()
  blockerState.status = `idle`
  blockerState.action = `PUSH`
  blockerState.proceed.mockReset()
  blockerState.reset.mockReset()
  editor.hasContent = true
  editor.reopened = false
  editor.canCreate = true
  editor.create.mockReset()
  editor.creating = false
  editor.discard.mockReset()
  editor.discard.mockImplementation(async () => true)
  editor.leave.mockReset()
  editor.leave.mockImplementation(async () => true)
  editor.options = null
  toastMessage.mockReset()
})

// EXP-1231: the draft consumed on another client — the controller's
// verdict, the page's exit. Both are the page's OWN exits: they replace or
// leave with the blocker ignored, nothing is asked.
describe(`IssueDraftPage consumed elsewhere`, () => {
  it(`created elsewhere: becomes that issue's detail, replacing the draft entry`, () => {
    renderPage()
    act(() => {
      editor.options?.onConsumedElsewhere?.({
        kind: `created`,
        issue: { id: `i9`, identifier: `WEB-9`, boardId: `b1` },
      })
    })
    expect(navigate).toHaveBeenCalledWith(
      expect.objectContaining({
        to: `/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier`,
        params: { teamSlug: `acme`, boardSlug: `web`, issueIdentifier: `WEB-9` },
        replace: true,
        ignoreBlocker: true,
      })
    )
    expect(toastMessage).not.toHaveBeenCalled()
    expect(screen.queryByTestId(`issue-draft-leave-dialog`)).toBeNull()
  })

  it(`discarded elsewhere: says so and goes Back past the blocker`, () => {
    renderPage()
    act(() => {
      editor.options?.onConsumedElsewhere?.({ kind: `discarded` })
    })
    expect(toastMessage).toHaveBeenCalledWith(ISSUE_DRAFT_COPY.discardedElsewhere)
    expect(navigate).toHaveBeenCalledWith(
      expect.objectContaining({
        to: `/t/$teamSlug/boards/$boardSlug`,
        params: { teamSlug: `acme`, boardSlug: `web` },
        ignoreBlocker: true,
      })
    )
    expect(editor.leave).not.toHaveBeenCalled()
    expect(editor.discard).not.toHaveBeenCalled()
  })
})

// EXP-1247: Back + Create only, ×4 — the `×` and its confirm are gone;
// discarding is the leave dialog's answer.
describe(`IssueDraftPage chrome`, () => {
  it(`has no discard button on desktop`, () => {
    renderPage()
    expect(screen.getByTestId(`issue-draft-create`)).toBeTruthy()
    expect(screen.queryByTestId(`issue-draft-discard`)).toBeNull()
  })

  it(`has no discard button on phones`, () => {
    mobileState.mobile = true
    renderPage()
    expect(screen.getByTestId(`issue-draft-create`)).toBeTruthy()
    expect(screen.queryByTestId(`issue-draft-discard`)).toBeNull()
  })
})

// #EXP-2249 / #EXP-2668: the board chip, and a share's Create in group.
describe(`IssueDraftPage scope`, () => {
  const teams = [
    { id: `t1`, name: `Acme`, iconUrl: null },
    { id: `t2`, name: `Globex`, iconUrl: null },
  ]
  const ios = { id: `b2`, slug: `ios`, name: `iOS`, prefix: `IOS`, teamId: `t2`, sortOrder: 1 } as Board
  const at = { teamId: `t1`, boardId: `b1`, teamIds: null, reason: `recent` as const }
  const nowhere = { teamId: null, boardId: null, teamIds: null, reason: null }

  it(`#EXP-2668: the board is the FIRST chip, Team › Board, the next identifier after it`, () => {
    renderPage({ boards: [board, ios], scope: { teams, resolved: at, recents: [] } })
    const chips = screen.getByTestId(`issue-draft-chips`)
    const chip = screen.getByTestId(`issue-draft-board-chip`)
    expect(chips.contains(chip)).toBe(true)
    expect(chip.compareDocumentPosition(screen.getByTestId(`issue-draft-status-chip`)) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(chip.textContent).toBe(`Acme › Web`)
    // Still THE scope pill: the flash, its hint and the shortcut ride on it.
    expect(chip.closest(`[data-testid="scope-pill"]`)).toBeTruthy()
    expect(screen.getAllByTestId(`scope-pill`)).toHaveLength(1)
    expect(screen.getByTestId(`issue-draft-next-identifier`).textContent).toBe(`WEB-8`)
    expect(screen.getByTestId(`issue-draft-create`).textContent).toBe(`Create WEB issue`)
  })

  it(`#EXP-2668: one team reads the board alone`, () => {
    renderPage({ boards: [board, { ...ios, id: `b3`, teamId: `t1` } as Board], scope: { teams, resolved: at, recents: [] } })
    expect(screen.getByTestId(`issue-draft-board-chip`).textContent).toBe(`Web`)
  })

  it(`no default: Choose board, nothing written until a pick`, () => {
    renderPage({ boards: [board, ios], scope: { teams, resolved: nowhere, recents: [] } })
    expect(screen.getByTestId(`issue-draft-board-chip`).textContent).toBe(`Choose board`)
    expect(editor.options).toMatchObject({ unplaced: true })
  })

  it(`#EXP-2273: a cue in what is written moves the board of a fresh draft, never a reopened one`, () => {
    const cue = { teamId: `t2`, boardId: `b2`, teamIds: null, reason: `cue:issue` as const }
    const scope = { teams, resolved: at, recents: [], resolve: () => cue }
    const onTeamChange = vi.fn()
    const write = editor as typeof editor & { description?: string; setBoard?: unknown }
    write.description = `see #IOS-4`
    write.setBoard = vi.fn()
    const { unmount } = renderPage({ boards: [board, ios], scope, onTeamChange })
    expect(write.setBoard).toHaveBeenCalledExactlyOnceWith(ios)
    expect(onTeamChange).toHaveBeenCalledExactlyOnceWith(ios, true)
    unmount()
    write.reopened = true
    renderPage({ boards: [board, ios], scope, onTeamChange })
    expect(write.setBoard).toHaveBeenCalledOnce()
    delete write.description
    delete write.setBoard
  })

  it(`a share: Team and Board rows, the recent chips, the full-width submit; filing records the share`, async () => {
    localStorage.clear()
    editor.create.mockResolvedValue({ id: `i1`, identifier: `WEB-1`, boardSlug: `web` })
    renderPage({
      me: `u1`,
      fromShare: true,
      share: { title: ``, text: `Crash`, url: ``, files: [] },
      boards: [board, ios],
      scope: { teams, resolved: at, recents: [{ teamId: `t1`, boardId: `b1` }, { teamId: `t2`, boardId: `b2` }] },
    })
    expect(screen.getByTestId(`share-issue-team`).textContent).toContain(`Acme`)
    expect(screen.getByTestId(`share-issue-board`).textContent).toContain(`Web · WEB`)
    expect(screen.getByTestId(`share-issue-recent-b1`).getAttribute(`data-selected`)).toBe(`true`)
    expect(screen.getByTestId(`share-issue-recent-b2`).textContent).toBe(`Globex › iOS`)
    await act(async () => {
      fireEvent.click(screen.getByTestId(`issue-draft-create`))
    })
    expect(JSON.parse(localStorage.getItem(`scope-recent:v1:u1:share`)!)).toEqual([{ teamId: `t1`, boardId: `b1` }])
  })
})

// EXP-1247: the Files paperclip is a FILE path — an image picked there is a
// Files row (`asFile`), never inlined into the description.
describe(`IssueDraftPage files`, () => {
  it(`uploads every paperclip pick as a file, images included`, async () => {
    uploads.uploadDraftAttachment.mockReset()
    uploads.uploadDraftAttachment.mockImplementation(
      async (_id: string, file: File) => ({
        id: `att-${file.name}`,
        filename: file.name,
        contentType: file.type,
        sizeBytes: 1,
        url: `/api/attachments/att-${file.name}`,
        width: null,
        height: null,
        asFile: true,
      })
    )
    editor.addFile.mockReset()
    renderPage()
    const png = new File([`x`], `mock.png`, { type: `image/png` })
    const pdf = new File([`x`], `notes.pdf`, { type: `application/pdf` })
    await act(async () => {
      await filesView.onAttach?.([png, pdf])
    })
    expect(uploads.uploadDraftAttachment).toHaveBeenCalledWith(`d1`, png, {
      asFile: true,
    })
    expect(uploads.uploadDraftAttachment).toHaveBeenCalledWith(`d1`, pdf, {
      asFile: true,
    })
    expect(editor.addFile).toHaveBeenCalledTimes(2)
    expect(editor.addFile.mock.calls[0][0]).toMatchObject({
      filename: `mock.png`,
      asFile: true,
    })
  })
})

// #EXP-3045: a file that fails to upload stays on the page, and no issue is
// created without it.
describe(`IssueDraftPage failed uploads`, () => {
  const files = [`a.pdf`, `b.pdf`, `c.pdf`].map((name) => new File([`x`], name, { type: `application/pdf` }))
  let down: Set<string>
  const landed = () => editor.addFile.mock.calls.map(([file]) => file.filename)
  const toasts = () => toastError.mock.calls as unknown as [string, { description?: string; retry?: () => void }][]
  const press = () => act(async () => void fireEvent.click(screen.getByTestId(`issue-draft-create`)))

  beforeEach(() => {
    down = new Set([`b.pdf`])
    toastError.mockClear()
    editor.addFile.mockReset()
    editor.create.mockResolvedValue({ id: `i1`, identifier: `WEB-1`, boardSlug: `web` })
    uploads.uploadDraftAttachment.mockReset()
    uploads.uploadDraftAttachment.mockImplementation(async (_id: string, file: File) => {
      if (down.has(file.name)) throw new Error(`No room`)
      return { id: `att-${file.name}`, filename: file.name, contentType: file.type, sizeBytes: 1, url: `/x` }
    })
  })

  it(`one of three fails: the others land, it stays listed, Create waits for it`, async () => {
    renderPage()
    await act(async () => filesView.onAttach?.(files))
    expect(landed()).toEqual([`a.pdf`, `c.pdf`])
    expect(toasts().at(-1)).toMatchObject([`Couldn't upload b.pdf`, { description: `No room` }])
    expect(filesView.files).toMatchObject([{ filename: `b.pdf`, url: null }])

    await press()
    expect(editor.create).not.toHaveBeenCalled()

    // Retry of a refused Create: only the failed file, then the issue, once.
    down.clear()
    uploads.uploadDraftAttachment.mockClear()
    await act(async () => toasts().at(-1)![1].retry!())
    expect(uploads.uploadDraftAttachment).toHaveBeenCalledTimes(1)
    expect(landed()).toEqual([`a.pdf`, `c.pdf`, `b.pdf`])
    expect(editor.create).toHaveBeenCalledTimes(1)
    expect(filesView.files).toEqual([])
  })

  it(`removed, it no longer holds the issue back`, async () => {
    renderPage()
    await act(async () => filesView.onAttach?.([files[1]!]))
    await act(async () => filesView.onDelete?.(filesView.files[0]!))
    expect(filesView.files).toEqual([])
    await press()
    expect(editor.create).toHaveBeenCalledTimes(1)
  })

  it(`two presses create one issue`, async () => {
    renderPage()
    down.clear()
    await act(async () => {
      fireEvent.click(screen.getByTestId(`issue-draft-create`))
      fireEvent.click(screen.getByTestId(`issue-draft-create`))
    })
    expect(editor.create).toHaveBeenCalledTimes(1)
  })

  it(`too large: named and never uploaded`, async () => {
    const big = new File([`x`], `big.png`, { type: `image/png` })
    Object.defineProperty(big, `size`, { value: 11 * 1024 * 1024 })
    renderPage()
    await act(async () => filesView.onAttach?.([big, files[0]!]))
    expect(toasts()).toMatchObject([[`Couldn't attach big.png`, { description: `Images up to 10 MB and files up to 50 MB can be attached` }]])
    expect(landed()).toEqual([`a.pdf`])
  })

  it(`saving on the way out stays while a file is missing`, async () => {
    editor.reopened = true
    renderPage()
    await act(async () => filesView.onAttach?.([files[1]!]))
    const leave = () => blockerState.keepFn!({ current: { pathname: `/t/acme/drafts/d1` }, next: { pathname: `/t/acme/inbox` } })
    await act(async () => expect(await leave()).toBe(true))
    expect(editor.leave).not.toHaveBeenCalled()
    down.clear()
    await act(async () => expect(await leave()).toBe(false))
    expect(editor.leave).toHaveBeenCalledTimes(1)
  })
})

// Leaving while a file still uploads.
describe(`IssueDraftPage leaving during an upload`, () => {
  const file = new File([`x`], `slow.pdf`, { type: `application/pdf` })
  const away = { current: { pathname: `/t/acme/drafts/d1` }, next: { pathname: `/t/acme/inbox` } }
  let answer: { land: () => void; fail: () => void }

  beforeEach(() => {
    toastError.mockClear()
    editor.addFile.mockReset()
    editor.hasContent = false
    uploads.uploadDraftAttachment.mockReset()
    uploads.uploadDraftAttachment.mockImplementation(
      () =>
        new Promise((resolve, reject) => {
          answer = {
            land: () => resolve({ id: `att-1`, filename: file.name, contentType: file.type, sizeBytes: 1, url: `/x` }),
            fail: () => reject(new Error(`No room`)),
          }
        })
    )
  })

  it(`a fresh page with nothing but the upload asks`, async () => {
    renderPage()
    expect(blockerState.shouldBlockFn!(away)).toBe(false)
    await act(async () => void filesView.onAttach?.([file]))
    expect(blockerState.shouldBlockFn!(away)).toBe(true)
  })

  it(`saving waits for it, then goes`, async () => {
    editor.reopened = true
    renderPage()
    await act(async () => void filesView.onAttach?.([file]))
    let held: Promise<boolean>
    await act(async () => void (held = blockerState.keepFn!(away)))
    expect(editor.leave).not.toHaveBeenCalled()
    await act(async () => answer.land())
    await expect(held!).resolves.toBe(false)
    expect(editor.addFile).toHaveBeenCalledTimes(1)
    expect(editor.leave).toHaveBeenCalledTimes(1)
  })

  it(`it fails: the page stays and its toast names it`, async () => {
    editor.reopened = true
    renderPage()
    await act(async () => void filesView.onAttach?.([file]))
    let held: Promise<boolean>
    await act(async () => void (held = blockerState.keepFn!(away)))
    await act(async () => answer.fail())
    await expect(held!).resolves.toBe(true)
    expect(editor.leave).not.toHaveBeenCalled()
    expect(toastError.mock.calls.at(-1)![0]).toBe(`Couldn't upload slow.pdf`)
    expect(uploads.uploadDraftAttachment).toHaveBeenCalledTimes(1)
  })
})

describe(`IssueDraftPage from a share (EXP-1635)`, () => {
  const png = new File([`x`], `shot.png`, { type: `image/png` })
  const pdf = new File([`x`], `notes.pdf`, { type: `application/pdf` })
  const share = { title: ``, text: `Crash\nstack`, url: ``, files: [png, pdf] }

  beforeEach(() => {
    pendingShare.clear.mockClear()
    uploads.uploadDraftAttachment.mockReset()
    uploads.uploadDraftAttachment.mockImplementation(async (_id: string, file: File) => ({
      id: `att-${file.name}`,
      filename: file.name,
      contentType: file.type,
      sizeBytes: 1,
      url: `/api/attachments/att-${file.name}`,
    }))
    editor.addFile.mockReset()
  })

  it(`prefills a fresh draft, the files through the page's own upload path, once`, async () => {
    renderPage({ fromShare: true, share })
    expect(editor.options).toMatchObject({ initialTitle: `Crash`, initialDescription: `stack` })
    await waitFor(() => expect(editor.addFile).toHaveBeenCalledTimes(1))
    expect(uploads.uploadDraftAttachment).toHaveBeenCalledTimes(2)
    expect(uploads.uploadDraftAttachment).toHaveBeenCalledWith(`d1`, png)
    expect(uploads.uploadDraftAttachment).toHaveBeenCalledWith(`d1`, pdf, { asFile: false })
    expect(editor.addFile.mock.calls[0][0]).toMatchObject({ filename: `notes.pdf` })
  })

  it(`a reopened draft keeps its own row`, () => {
    renderPage({ fromShare: true, share, draft: { id: `d1` } as never })
    expect(editor.options).toMatchObject({ initialTitle: undefined, initialDescription: undefined })
    expect(uploads.uploadDraftAttachment).not.toHaveBeenCalled()
  })

  it(`Back returns to Share to, the share still pending`, () => {
    mobileState.mobile = true
    renderPage({ fromShare: true, share })
    fireEvent.click(screen.getByRole(`button`, { name: `Back` }))
    expect(navigate).toHaveBeenCalledWith({ to: `/share`, ignoreBlocker: false })
    expect(pendingShare.clear).not.toHaveBeenCalled()
  })

  it(`a filed issue ends the share`, async () => {
    editor.create.mockResolvedValue({ id: `i1`, identifier: `WEB-1`, boardId: `b1` })
    renderPage({ fromShare: true, share })
    await act(async () => {
      fireEvent.click(screen.getByTestId(`issue-draft-create`))
    })
    expect(pendingShare.clear).toHaveBeenCalledOnce()
  })
})

describe(`IssueDraftPage leaving`, () => {
  it(`holds in-app navigation to another path only with content`, () => {
    renderPage()
    const shouldBlock = blockerState.shouldBlockFn!
    expect(blockerState.enableBeforeUnload).toBe(false)
    const away = {
      current: { pathname: `/t/acme/drafts/d1` },
      next: { pathname: `/t/acme/inbox` },
    }
    expect(shouldBlock(away)).toBe(true)
    expect(
      shouldBlock({ current: away.current, next: away.current })
    ).toBe(false)
    editor.hasContent = false
    renderPage()
    expect(blockerState.shouldBlockFn!(away)).toBe(false)
  })

  // EXP-1272: a reopened draft never asks — leaving saves, then goes on.
  it(`a reopened draft with content saves and leaves without the dialog`, async () => {
    editor.reopened = true
    renderPage()
    const away = {
      current: { pathname: `/t/acme/drafts/d1` },
      next: { pathname: `/t/acme/inbox` },
    }
    expect(blockerState.shouldBlockFn!(away)).toBe(false)
    await expect(blockerState.keepFn!(away)).resolves.toBe(false)
    expect(editor.leave).toHaveBeenCalledTimes(1)
    expect(screen.queryByTestId(`issue-draft-leave-dialog`)).toBeNull()
  })

  it(`a reopened draft whose save fails stays, with no dialog`, async () => {
    editor.reopened = true
    editor.leave.mockImplementation(async () => false)
    renderPage()
    const away = {
      current: { pathname: `/t/acme/drafts/d1` },
      next: { pathname: `/t/acme/inbox` },
    }
    expect(blockerState.shouldBlockFn!(away)).toBe(false)
    await expect(blockerState.keepFn!(away)).resolves.toBe(true)
    expect(screen.queryByTestId(`issue-draft-leave-dialog`)).toBeNull()
  })

  it(`a fresh or emptied draft never runs the keep write`, async () => {
    renderPage()
    const away = {
      current: { pathname: `/t/acme/drafts/d1` },
      next: { pathname: `/t/acme/inbox` },
    }
    await expect(blockerState.keepFn!(away)).resolves.toBe(false)
    editor.reopened = true
    editor.hasContent = false
    renderPage()
    await expect(blockerState.keepFn!(away)).resolves.toBe(false)
    expect(editor.leave).not.toHaveBeenCalled()
  })

  it(`holds nothing while a Create is in flight`, () => {
    renderPage()
    const away = {
      current: { pathname: `/t/acme/drafts/d1` },
      next: { pathname: `/t/acme/inbox` },
    }
    expect(blockerState.shouldBlockFn!(away)).toBe(true)
    // Read live: the flag flips without a re-render.
    editor.creating = true
    expect(blockerState.shouldBlockFn!(away)).toBe(false)
  })

  it(`opens with focus on Create issue, never on Discard`, async () => {
    blockerState.status = `blocked`
    renderPage()
    await screen.findByTestId(`issue-draft-leave-dialog`)
    await waitFor(() =>
      expect(document.activeElement?.textContent).toBe(
        ISSUE_DRAFT_COPY.leave.create
      )
    )
    expect(document.activeElement?.textContent).not.toBe(
      ISSUE_DRAFT_COPY.leave.discard
    )
  })

  it(`opens with focus on Save draft while Create is disabled`, async () => {
    editor.canCreate = false
    blockerState.status = `blocked`
    renderPage()
    await screen.findByTestId(`issue-draft-leave-dialog`)
    await waitFor(() =>
      expect(document.activeElement?.textContent).toBe(
        ISSUE_DRAFT_COPY.leave.keep
      )
    )
  })

  it(`asks one question over Discard · Save draft · Create issue, no ✕`, async () => {
    blockerState.status = `blocked`
    renderPage()
    const dialog = await screen.findByTestId(`issue-draft-leave-dialog`)
    expect(dialog.querySelector(`[data-slot=dialog-description]`)).toBeNull()
    expect(dialog.querySelector(`[data-slot=dialog-close]`)).toBeNull()
    expect(
      Array.from(dialog.querySelectorAll(`button`)).map((b) => b.textContent)
    ).toEqual([
      ISSUE_DRAFT_COPY.leave.discard,
      ISSUE_DRAFT_COPY.leave.keep,
      ISSUE_DRAFT_COPY.leave.create,
    ])
  })

  it(`Save draft whose save fails stays and drops the held navigation`, async () => {
    editor.leave.mockImplementation(async () => false)
    blockerState.status = `blocked`
    renderPage()
    await screen.findByTestId(`issue-draft-leave-dialog`)
    await act(async () => {
      fireEvent.click(
        screen.getByRole(`button`, { name: ISSUE_DRAFT_COPY.leave.keep })
      )
    })
    await waitFor(() => expect(blockerState.reset).toHaveBeenCalledTimes(1))
    expect(editor.leave).toHaveBeenCalledTimes(1)
    expect(blockerState.proceed).not.toHaveBeenCalled()
  })

  it(`a double click answers the held navigation once`, async () => {
    let release: (ok: boolean) => void = () => {}
    editor.leave.mockImplementation(
      () => new Promise<boolean>((resolve) => (release = resolve))
    )
    blockerState.status = `blocked`
    renderPage()
    await screen.findByTestId(`issue-draft-leave-dialog`)
    const keep = screen.getByRole(`button`, {
      name: ISSUE_DRAFT_COPY.leave.keep,
    })
    fireEvent.click(keep)
    fireEvent.click(keep)
    await act(async () => release(true))
    await waitFor(() => expect(blockerState.proceed).toHaveBeenCalledTimes(1))
    expect(editor.leave).toHaveBeenCalledTimes(1)
  })

  it.each([false, true])(
    `Save draft saves, then continues (phone: %s)`,
    async (phone) => {
      mobileState.mobile = phone
      blockerState.status = `blocked`
      renderPage()
      const dialog = await screen.findByTestId(`issue-draft-leave-dialog`)
      expect(dialog.textContent).toContain(ISSUE_DRAFT_COPY.leave.title)
      fireEvent.click(
        screen.getByRole(`button`, { name: ISSUE_DRAFT_COPY.leave.keep })
      )
      await waitFor(() => expect(blockerState.proceed).toHaveBeenCalled())
      expect(editor.leave).toHaveBeenCalledTimes(1)
      expect(blockerState.reset).not.toHaveBeenCalled()
    }
  )

  // EXP-1212: a consumed draft (Discard, Create) REPLACES its history entry
  // with the held destination instead of replaying the push, so Back never
  // lands on an empty New issue page at the consumed id.
  it(`Discard deletes, then replaces the draft entry with the held destination`, async () => {
    blockerState.status = `blocked`
    renderPage()
    const dialog = await screen.findByTestId(`issue-draft-leave-dialog`)
    fireEvent.click(
      Array.from(dialog.querySelectorAll(`button`)).find(
        (button) => button.textContent === ISSUE_DRAFT_COPY.leave.discard
      )!
    )
    await waitFor(() => expect(navigate).toHaveBeenCalledTimes(1))
    expect(editor.discard).toHaveBeenCalledTimes(1)
    expect(navigate.mock.calls[0][0]).toEqual({
      to: HELD.pathname,
      search: HELD.search,
      replace: true,
      ignoreBlocker: true,
    })
    expect(blockerState.reset).toHaveBeenCalledTimes(1)
    expect(blockerState.proceed).not.toHaveBeenCalled()
  })

  it(`Create files it and replaces the draft entry with the HELD destination`, async () => {
    editor.create.mockResolvedValue({ identifier: `WEB-1`, boardSlug: `web` })
    blockerState.status = `blocked`
    renderPage()
    const dialog = await screen.findByTestId(`issue-draft-leave-dialog`)
    fireEvent.click(
      Array.from(dialog.querySelectorAll(`button`)).find(
        (button) => button.textContent === ISSUE_DRAFT_COPY.leave.create
      )!
    )
    await waitFor(() => expect(navigate).toHaveBeenCalledTimes(1))
    // Never the new issue: the held destination, in place of this entry.
    expect(navigate.mock.calls[0][0]).toMatchObject({
      to: HELD.pathname,
      replace: true,
      ignoreBlocker: true,
    })
    expect(blockerState.reset).toHaveBeenCalledTimes(1)
    expect(blockerState.proceed).not.toHaveBeenCalled()
  })

  it(`a consumed draft on a held Back goes on as held (nothing to replace)`, async () => {
    blockerState.status = `blocked`
    blockerState.action = `BACK`
    renderPage()
    const dialog = await screen.findByTestId(`issue-draft-leave-dialog`)
    fireEvent.click(
      Array.from(dialog.querySelectorAll(`button`)).find(
        (button) => button.textContent === ISSUE_DRAFT_COPY.leave.discard
      )!
    )
    await waitFor(() => expect(blockerState.proceed).toHaveBeenCalledTimes(1))
    expect(editor.discard).toHaveBeenCalledTimes(1)
    expect(navigate).not.toHaveBeenCalled()
    expect(blockerState.reset).not.toHaveBeenCalled()
  })

  it(`a failed Create stays on the page`, async () => {
    editor.create.mockResolvedValue(null)
    blockerState.status = `blocked`
    renderPage()
    const dialog = await screen.findByTestId(`issue-draft-leave-dialog`)
    await act(async () => {
      fireEvent.click(
        Array.from(dialog.querySelectorAll(`button`)).find(
          (button) => button.textContent === ISSUE_DRAFT_COPY.leave.create
        )!
      )
    })
    await waitFor(() => expect(blockerState.reset).toHaveBeenCalled())
    expect(blockerState.proceed).not.toHaveBeenCalled()
  })

  it(`disables Create without a title`, async () => {
    editor.canCreate = false
    blockerState.status = `blocked`
    renderPage()
    const dialog = await screen.findByTestId(`issue-draft-leave-dialog`)
    const create = Array.from(dialog.querySelectorAll(`button`)).find(
      (button) => button.textContent === ISSUE_DRAFT_COPY.leave.create
    )!
    expect(create.disabled).toBe(true)
  })

  it(`dismissing stays on the page`, async () => {
    blockerState.status = `blocked`
    renderPage()
    await screen.findByTestId(`issue-draft-leave-dialog`)
    fireEvent.keyDown(document.activeElement ?? document.body, {
      key: `Escape`,
    })
    await waitFor(() => expect(blockerState.reset).toHaveBeenCalled())
    expect(blockerState.proceed).not.toHaveBeenCalled()
  })
})
