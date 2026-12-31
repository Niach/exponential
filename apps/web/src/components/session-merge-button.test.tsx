import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"

const merge = vi.hoisted(() => vi.fn())
const look = vi.hoisted(() => vi.fn())
const failedAction = vi.hoisted(() => vi.fn())
const stack = vi.hoisted(() => ({ ready: true, confirm: null as unknown, landing: [] as Array<{ id: string; number: number }> }))
const checkRows = vi.hoisted(() => ({ toArray: [] as Array<{ pullRequestId: string; headSha: string }> }))
const checks = vi.hoisted(() => ({ rows: [] as Array<{ name: string; status: string; conclusion: string | null }> }))

vi.mock(`@/lib/trpc-client`, () => ({
  trpc: {
    pullRequests: { merge: { mutate: merge }, close: { mutate: vi.fn() } },
  },
}))
vi.mock(`@/lib/collections`, () => ({
  pullRequestCollection: { utils: { awaitTxId: vi.fn(async () => undefined) } },
  pullRequestIssueCollection: {},
  pullRequestCheckCollection: checkRows,
}))
vi.mock(`@/hooks/use-pull-request-checks`, async (importOriginal) => ({
  ...((await importOriginal()) as object),
  usePullRequestChecks: () => checks.rows,
  usePullRequestFirst: () => ({ first: null, waiting: false }),
}))
vi.mock(`@/lib/action-error`, () => ({ failedAction, SKIP_ERROR_TOAST: {} }))
vi.mock(`@/hooks/use-stack-merge-choice`, () => ({
  usePullRequestStackConfirm: () => stack,
}))
vi.mock(`@tanstack/react-db`, async (importOriginal) => ({
  ...((await importOriginal()) as object),
  useLiveQuery: () => ({ data: [] }),
}))

import { PullRequestStatusPill } from "@/components/session-merge-button"
import { TRPCClientError } from "@trpc/client"
import { noteChangesLoaded, noteChangesShown, onSeenChanges, seenChanges } from "@/lib/seen-head"
import { MERGE_STACK_LABEL } from "@/lib/pr-stack"
import mergeTrain from "@exp/domain-contract/fixtures/merge-train.json"

const pr = {
  id: `pr-1`,
  number: 42,
  head: `exp/APP-5`,
  base: `main`,
  state: `open` as const,
  url: `https://github.com/acme/app/pull/42`,
  repositoryId: `repo-1`,
  mergeState: `checks` as const,
  mergeWait: null as string | null,
  mergeHold: null as string | null,
  mergePosition: null as number | null,
  mergeTrainId: null as string | null,
}

const pill = () => screen.getByTestId(mergeTrain.testIds.statusPill)
const approval = { ...pr, mergeWait: `approval` }

// #EXP-1710: THE header merge STATUS pill (merge-train.json `statusPill`).
describe(`PullRequestStatusPill`, () => {
  beforeEach(() => {
    merge.mockReset()
    failedAction.mockReset()
    stack.confirm = null
    checks.rows = []
    checkRows.toArray = []
    stack.landing = []
  })

  it(`a closed PR has none; a merged one reads Merged`, () => {
    const { rerender } = render(<PullRequestStatusPill onLook={look} pr={{ ...pr, state: `closed` as never }} />)
    expect(screen.queryByTestId(mergeTrain.testIds.statusPill)).toBeNull()
    rerender(<PullRequestStatusPill onLook={look} pr={{ ...pr, state: `merged` as never }} />)
    expect(pill().textContent).toBe(`Merged`)
  })

  it(`a status without check rows is readonly`, () => {
    render(<PullRequestStatusPill onLook={look} pr={{ ...pr, mergeState: `queued` as never, mergePosition: 2 }} />)
    expect(pill().textContent).toBe(`Queued · 2nd`)
    expect(pill().getAttribute(`data-mode`)).toBe(`readonly`)
  })

  it(`a status with check rows opens the Checks list`, async () => {
    checks.rows = [{ name: `gate`, status: `in_progress`, conclusion: null }]
    render(<PullRequestStatusPill onLook={look} pr={{ ...pr, mergeState: `conflict` as never }} />)
    expect(pill().textContent).toBe(`Conflict`)
    expect(pill().getAttribute(`data-tone`)).toBe(`red`)
    expect(pill().getAttribute(`data-mode`)).toBe(`action`)
  })

  it(`approval mode: Needs approval confirms, then queues the one PR`, async () => {
    merge.mockResolvedValue({ merged: false, queued: true })
    render(<PullRequestStatusPill onLook={look} pr={approval} />)
    expect(pill().textContent).toBe(`Needs approval`)
    fireEvent.click(pill())
    fireEvent.click(await screen.findByRole(`button`, { name: /^Merge$/ }))
    await waitFor(() => expect(merge).toHaveBeenCalledWith({ pullRequestId: `pr-1` }, {}))
  })

  it(`a viewer's Needs approval is no action`, () => {
    render(<PullRequestStatusPill onLook={look} pr={approval} member={false} />)
    expect(pill().getAttribute(`data-mode`)).toBe(`readonly`)
  })

  it(`a stack member approves the stack through its top`, async () => {
    merge.mockResolvedValue({ merged: false, queued: true })
    stack.confirm = {
      title: MERGE_STACK_LABEL,
      landing: [`#42`, `#43`],
      staysOpen: [],
      body: `Lands 2 pull requests, bottom-up: #42, #43.`,
      input: { issueId: `pr-2`, mergeStack: true },
    }
    render(<PullRequestStatusPill onLook={look} pr={approval} />)
    fireEvent.click(pill())
    const dialog = await screen.findByTestId(`stack-merge-confirm-dialog`)
    fireEvent.click(
      Array.from(dialog.querySelectorAll(`button`)).find(
        (button) => button.textContent === MERGE_STACK_LABEL
      )!
    )
    await waitFor(() =>
      expect(merge).toHaveBeenCalledWith({ pullRequestId: `pr-2`, stack: true }, {})
    )
  })

  it(`an approval names the commit of the checks, or of the changes on screen`, async () => {
    merge.mockResolvedValue({ merged: false, queued: true })
    checkRows.toArray = [{ pullRequestId: `pr-1`, headSha: `b2` }, { pullRequestId: `pr-2`, headSha: `c3` }]
    render(<PullRequestStatusPill onLook={look} pr={approval} />)
    fireEvent.click(pill())
    fireEvent.click(await screen.findByRole(`button`, { name: /^Merge$/ }))
    await waitFor(() => expect(merge).toHaveBeenLastCalledWith({ pullRequestId: `pr-1`, headSha: `b2` }, {}))
    noteChangesShown(`pr-1`, `a1`)
    await waitFor(() => expect(screen.queryByRole(`button`, { name: /^Merge$/ })).toBeNull())
    fireEvent.click(pill())
    fireEvent.click(await screen.findByRole(`button`, { name: /^Merge$/ }))
    await waitFor(() => expect(merge).toHaveBeenLastCalledWith({ pullRequestId: `pr-1`, headSha: `a1` }, {}))
  })

  const refusal = (message: string) => Object.assign(new TRPCClientError(message), { data: { code: `CONFLICT` } })

  it(`another newest commit: the server's message without Retry, then a press opens the changes until they were on screen`, async () => {
    const message = `#42 has new commits. Look at them, then approve again.`
    merge.mockRejectedValueOnce(refusal(message)).mockResolvedValue({ merged: false, queued: true })
    // The checks are about the new commit already: they never stand in.
    checkRows.toArray = [{ pullRequestId: `pr-1`, headSha: `b2` }]
    noteChangesShown(`pr-1`, `a1`)
    const changes = vi.fn()
    const off = onSeenChanges(changes)
    render(<PullRequestStatusPill onLook={look} pr={approval} />)
    fireEvent.click(pill())
    fireEvent.click(await screen.findByRole(`button`, { name: /^Merge$/ }))
    await waitFor(() => expect(failedAction).toHaveBeenCalledWith(`merge`, `the PR`, message))
    expect(changes).toHaveBeenCalledWith(`pr-1`, `refused`)
    expect(seenChanges(`pr-1`)).toEqual({ changes: null, refused: true })
    await waitFor(() => expect(screen.queryByRole(`button`, { name: /^Merge$/ })).toBeNull())

    fireEvent.click(pill())
    expect(look).toHaveBeenCalledWith(`pr-1`)
    expect(changes).toHaveBeenLastCalledWith(`pr-1`, `look`)
    // Loaded behind a closed pane: nobody saw them.
    noteChangesLoaded(`pr-1`, `b2`, 3)
    fireEvent.click(pill())
    expect(look).toHaveBeenCalledTimes(2)
    expect(screen.queryByRole(`button`, { name: /^Merge$/ })).toBeNull()
    expect(merge).toHaveBeenCalledTimes(1)

    noteChangesShown(`pr-1`, `b2`)
    fireEvent.click(pill())
    fireEvent.click(await screen.findByRole(`button`, { name: /^Merge$/ }))
    await waitFor(() => expect(merge).toHaveBeenLastCalledWith({ pullRequestId: `pr-1`, headSha: `b2` }, {}))
    off()
  })

  it(`a stack names the commit of every PR it lands, and opens the one with new commits`, async () => {
    const message = `#43 has new commits. Look at them, then approve again.`
    merge.mockRejectedValueOnce(refusal(message))
    stack.confirm = {
      title: MERGE_STACK_LABEL,
      landing: [`#142`, `#43`, `#44`],
      staysOpen: [],
      body: `Lands 3 pull requests, bottom-up: #142, #43, #44.`,
      input: { issueId: `s-3`, mergeStack: true },
    }
    stack.landing = [{ id: `s-1`, number: 142 }, { id: `s-2`, number: 43 }, { id: `s-3`, number: 44 }]
    noteChangesShown(`s-1`, `a1`)
    checkRows.toArray = [{ pullRequestId: `s-2`, headSha: `b2` }]
    render(<PullRequestStatusPill onLook={look} pr={approval} />)
    fireEvent.click(pill())
    const dialog = await screen.findByTestId(`stack-merge-confirm-dialog`)
    fireEvent.click(Array.from(dialog.querySelectorAll(`button`)).find((button) => button.textContent === MERGE_STACK_LABEL)!)
    await waitFor(() =>
      expect(merge).toHaveBeenCalledWith({ pullRequestId: `s-3`, stack: true, heads: { "s-1": `a1`, "s-2": `b2` } }, {})
    )
    await waitFor(() => expect(failedAction).toHaveBeenCalledWith(`merge`, `the stack`, message))
    expect(seenChanges(`s-1`)).toEqual({ changes: `a1`, refused: false })
    fireEvent.click(pill())
    expect(look).toHaveBeenCalledWith(`s-2`)
    expect(merge).toHaveBeenCalledTimes(1)
  })

  it(`a PR that joins the stack closes the open confirm; the next press names it too`, async () => {
    merge.mockResolvedValue({ merged: false, queued: true })
    const confirm = (numbers: number[]) => ({
      title: MERGE_STACK_LABEL,
      landing: numbers.map((number) => `#${number}`),
      staysOpen: [],
      body: numbers.join(),
      input: { issueId: `j-3`, mergeStack: true },
    })
    const approve = async () => {
      const dialog = await screen.findByTestId(`stack-merge-confirm-dialog`)
      fireEvent.click(Array.from(dialog.querySelectorAll(`button`)).find((button) => button.textContent === MERGE_STACK_LABEL)!)
    }
    noteChangesShown(`j-1`, `a1`)
    noteChangesShown(`j-3`, `c3`)
    stack.confirm = confirm([51, 53])
    stack.landing = [{ id: `j-1`, number: 51 }, { id: `j-3`, number: 53 }]
    const { rerender } = render(<PullRequestStatusPill onLook={look} pr={approval} />)
    fireEvent.click(pill())
    await screen.findByTestId(`stack-merge-confirm-dialog`)
    checkRows.toArray = [{ pullRequestId: `j-2`, headSha: `b2` }]
    stack.confirm = confirm([51, 52, 53])
    stack.landing = [{ id: `j-1`, number: 51 }, { id: `j-2`, number: 52 }, { id: `j-3`, number: 53 }]
    rerender(<PullRequestStatusPill onLook={look} pr={{ ...approval }} />)
    await waitFor(() => expect(screen.queryByTestId(`stack-merge-confirm-dialog`)).toBeNull())
    expect(merge).not.toHaveBeenCalled()
    fireEvent.click(pill())
    await approve()
    await waitFor(() =>
      expect(merge).toHaveBeenCalledWith({ pullRequestId: `j-3`, stack: true, heads: { "j-1": `a1`, "j-2": `b2`, "j-3": `c3` } }, {})
    )
  })

  it(`a refusal toasts`, async () => {
    merge.mockResolvedValue({ merged: false, error: `Conflicts` })
    render(<PullRequestStatusPill onLook={look} pr={approval} />)
    fireEvent.click(pill())
    fireEvent.click(await screen.findByRole(`button`, { name: /^Merge$/ }))
    await waitFor(() => expect(failedAction).toHaveBeenCalledWith(`merge`, `the PR`, `Conflicts`))
  })
})
