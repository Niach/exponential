import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { TRPCClientError } from "@trpc/client"
import { beforeEach, describe, expect, it, vi } from "vitest"

const h = vi.hoisted(() => ({
  merge: vi.fn(),
  files: vi.fn(),
  failedAction: vi.fn(),
  rows: new Map<string, { id: string; number: number }>(),
  stacked: true,
}))

vi.mock(`@/lib/trpc-client`, () => ({
  trpc: { pullRequests: { merge: { mutate: h.merge }, files: { query: h.files } } },
}))
vi.mock(`@/lib/collections`, () => ({
  pullRequestCollection: { get: (id: string) => h.rows.get(id), utils: { awaitTxId: vi.fn(async () => undefined) } },
  pullRequestCheckCollection: { toArray: [{ pullRequestId: `t-1`, headSha: `b2` }] },
}))
vi.mock(`@/lib/action-error`, () => ({ failedAction: h.failedAction, SKIP_ERROR_TOAST: {} }))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => vi.fn() }))
vi.mock(`@/hooks/use-stack-merge-choice`, () => ({
  usePullRequestStackConfirm: (pr: unknown) => ({
    ready: true,
    confirm: pr && h.stacked
      ? { title: `Merge through here`, landing: [`#1`, `#2`], staysOpen: [], body: `Lands 2.`, input: { issueId: `t-2`, mergeStack: true } }
      : null,
    landing: pr && h.stacked ? [...h.rows.values()] : [],
  }),
  usePullRequestStackView: () => ({
    rows: [...h.rows.values()].map((row) => ({ issueId: row.id, identifier: `#${row.number}`, title: `PR ${row.number}`, prNumber: row.number, isCurrent: row.id === `t-2` })),
    baseBranch: `main`,
  }),
}))
vi.mock(`@exp/ui`, async (importOriginal) => ({
  ...((await importOriginal()) as object),
  StackRail: ({ members, onMergeThrough }: { members: { key: string }[]; onMergeThrough: (member: { key: string }) => void }) => (
    <button data-testid="through" onClick={() => onMergeThrough(members[1]!)} />
  ),
  FileDiffList: ({ files }: { files: { path: string }[] }) => <div data-testid="diff">{files.length}</div>,
}))

import { ChatResults } from "@/components/chat/chat-results"
import { seenChanges } from "@/lib/seen-head"

const file = { path: `a.ts`, additions: 1, deletions: 0, patch: `@@ -1 +1 @@\n-a\n+b` }

const view = (over: Partial<Parameters<typeof ChatResults>[0]> = {}) => (
  <ChatResults
    tab={{ loading: false, results: [], cardFor: () => null } as never}
    teamSlug="acme"
    pullRequest={{ id: `t-2`, number: 2, state: `open` } as never}
    canMerge
    review={false}
    reviewPr={null}
    file={null}
    onReview={vi.fn()}
    onLook={vi.fn()}
    {...over}
  />
)

const mergeThrough = async () => {
  fireEvent.click(screen.getByTestId(`through`))
  const dialog = await screen.findByTestId(`stack-merge-confirm-dialog`)
  fireEvent.click([...dialog.querySelectorAll(`button`)].find((button) => button.textContent === `Merge through here`)!)
}

// merge-train.json `approvalCall`: a merge through a stack row.
describe(`ChatResults: approving`, () => {
  beforeEach(() => {
    vi.clearAllMocks()
    h.stacked = true
    h.rows = new Map([
      [`t-1`, { id: `t-1`, number: 1 }],
      [`t-2`, { id: `t-2`, number: 2 }],
    ])
    h.files.mockImplementation(async ({ pullRequestId }: { pullRequestId: string }) => ({ files: [file], headSha: pullRequestId === `t-1` ? `b2` : `c3` }))
  })

  it(`names every commit; the refused PR's changes open, and count once they are on screen`, async () => {
    const message = `#1 has new commits. Look at them, then approve again.`
    h.merge.mockRejectedValueOnce(Object.assign(new TRPCClientError(message), { data: { code: `CONFLICT` } })).mockResolvedValue({ merged: false, queued: true })
    const onLook = vi.fn()
    const { rerender } = render(view({ onLook }))
    await waitFor(() => expect(seenChanges(`t-2`).changes).toBe(`c3`))
    await mergeThrough()
    await waitFor(() =>
      expect(h.merge).toHaveBeenCalledWith({ pullRequestId: `t-2`, stack: true, heads: { "t-1": `b2`, "t-2": `c3` } }, {})
    )
    await waitFor(() => expect(h.failedAction).toHaveBeenCalledWith(`merge`, `the stack`, message))
    await waitFor(() => expect(screen.queryByTestId(`stack-merge-confirm-dialog`)).toBeNull())

    fireEvent.click(screen.getByTestId(`through`))
    await waitFor(() => expect(onLook).toHaveBeenCalledWith(`t-1`))
    expect(h.merge).toHaveBeenCalledTimes(1)
    expect(screen.queryByTestId(`stack-merge-confirm-dialog`)).toBeNull()

    rerender(view({ onLook, review: true, reviewPr: `t-1` }))
    await screen.findByTestId(`diff`)
    await waitFor(() => expect(seenChanges(`t-1`)).toEqual({ changes: `b2`, refused: false }))
    rerender(view({ onLook }))
    await mergeThrough()
    await waitFor(() => expect(h.merge).toHaveBeenCalledTimes(2))
  })

  it(`a stack that comes apart closes the open confirm for good`, async () => {
    const { rerender } = render(view())
    fireEvent.click(screen.getByTestId(`through`))
    await screen.findByTestId(`stack-merge-confirm-dialog`)
    h.stacked = false
    rerender(view())
    await waitFor(() => expect(screen.queryByTestId(`stack-merge-confirm-dialog`)).toBeNull())
    h.stacked = true
    rerender(view())
    expect(screen.queryByTestId(`stack-merge-confirm-dialog`)).toBeNull()
    fireEvent.click(screen.getByTestId(`through`))
    await screen.findByTestId(`stack-merge-confirm-dialog`)
    expect(h.merge).not.toHaveBeenCalled()
  })

  it(`changes that don't load say so and close the pane`, async () => {
    h.files.mockRejectedValue(new Error(`offline`))
    const onReview = vi.fn()
    render(view({ review: true, reviewPr: `t-1`, onReview }))
    await waitFor(() => expect(h.failedAction).toHaveBeenCalledWith(`load`, `the changes`, `offline`))
    expect(onReview).toHaveBeenCalledWith(false)
  })
})
