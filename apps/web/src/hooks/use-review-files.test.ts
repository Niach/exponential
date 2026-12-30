import { act, renderHook, waitFor } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"

const files = vi.hoisted(() => vi.fn())
const setFileViewed = vi.hoisted(() => vi.fn())
const failedAction = vi.hoisted(() => vi.fn())

vi.mock(`@/lib/trpc-client`, () => ({
  trpc: { pullRequests: { files: { query: files }, setFileViewed: { mutate: setFileViewed } } },
}))
vi.mock(`@/lib/action-error`, () => ({ failedAction, SKIP_ERROR_TOAST: {} }))

import { usePullRequestFiles } from "@/hooks/use-review-files"

const patchFile = (path: string) => ({
  path,
  additions: 3,
  deletions: 1,
  patch: `@@ -1 +1 @@\n-a\n+b`,
})

// EXP-1154: a reused route never shows PR A's files on PR B.
describe(`usePullRequestFiles`, () => {
  beforeEach(() => {
    files.mockReset()
    files.mockResolvedValue({ files: [patchFile(`src/a.ts`)] })
  })

  it(`resets to loading on a PR change, before B's files land`, async () => {
    const { result, rerender } = renderHook(({ id }: { id: string }) => usePullRequestFiles(id), {
      initialProps: { id: `a` },
    })
    await waitFor(() => expect(result.current.state.kind).toBe(`files`))
    expect(files).toHaveBeenCalledWith({ pullRequestId: `a` })

    files.mockReturnValueOnce(new Promise(() => {}))
    await act(async () => {
      rerender({ id: `b` })
    })
    expect(result.current.state).toEqual({ kind: `loading` })
    expect(files).toHaveBeenLastCalledWith({ pullRequestId: `b` })
  })

  it(`reports an empty diff as none and a failure as error`, async () => {
    files.mockResolvedValueOnce({ files: [] })
    const { result } = renderHook(() => usePullRequestFiles(`a`))
    await waitFor(() => expect(result.current.state.kind).toBe(`none`))
    files.mockRejectedValueOnce(new Error(`boom`))
    await act(async () => {
      result.current.reload()
    })
    await waitFor(() => expect(result.current.state).toEqual({ kind: `error`, message: `boom` }))
  })
})

// #EXP-2975 (fixtures/diff/viewed.json).
describe(`viewed marks`, () => {
  const row = (path: string, viewKey: string, viewed = false) => ({ ...patchFile(path), viewKey, viewed })
  const open = async () => {
    const hook = renderHook(({ revision }) => usePullRequestFiles(`a`, revision), { initialProps: { revision: `1` } })
    await waitFor(() => expect(hook.result.current.viewed).not.toBeNull())
    return hook
  }
  beforeEach(() => {
    files.mockReset()
    setFileViewed.mockReset()
    setFileViewed.mockResolvedValue({ ok: true })
    failedAction.mockReset()
    files.mockResolvedValue({ files: [row(`a.ts`, `k1`), row(`b.ts`, `k2`)], complete: true })
  })

  it(`marks at once, sends the patch's key and takes the mark back`, async () => {
    const { result } = await open()
    expect(result.current.viewed?.label).toBe(`0 of 2 viewed`)
    act(() => result.current.viewed!.onViewedChange(0, true))
    expect(result.current.viewed?.viewed).toEqual([true, false])
    act(() => result.current.viewed!.onViewedChange(0, false))
    expect(result.current.viewed?.viewed).toEqual([false, false])
    await waitFor(() => expect(setFileViewed).toHaveBeenCalledTimes(2))
    expect(setFileViewed.mock.calls.map(([input]) => input)).toEqual([
      { pullRequestId: `a`, viewKey: `k1`, viewed: true },
      { pullRequestId: `a`, viewKey: `k1`, viewed: false },
    ])
  })

  it(`a new commit makes a changed file unread again and keeps the other mark`, async () => {
    const { result, rerender } = await open()
    await act(async () => {
      result.current.viewed!.onViewedChange(0, true)
      result.current.viewed!.onViewedChange(1, true)
    })
    expect(result.current.viewed?.all).toBe(true)
    files.mockResolvedValue({ files: [row(`a.ts`, `k1-changed`), row(`b.ts`, `k2`, true)], complete: true })
    await act(async () => rerender({ revision: `2` }))
    await waitFor(() => expect(result.current.viewed?.viewed).toEqual([false, true]))
    expect(result.current.viewed?.label).toBe(`1 of 2 viewed`)
  })

  it(`a mark taken back on another device follows on the next read`, async () => {
    const { result } = await open()
    await act(async () => result.current.viewed!.onViewedChange(0, true))
    await act(async () => result.current.reload())
    await waitFor(() => expect(result.current.viewed?.viewed).toEqual([false, false]))
  })

  it(`a refused mark goes back and says so`, async () => {
    setFileViewed.mockRejectedValueOnce(new Error(`offline`))
    const { result } = await open()
    await act(async () => result.current.viewed!.onViewedChange(0, true))
    await waitFor(() => expect(result.current.viewed?.viewed).toEqual([false, false]))
    expect(failedAction).toHaveBeenCalledTimes(1)
  })

  it(`an incomplete list never says everything is viewed`, async () => {
    files.mockResolvedValue({ files: [row(`a.ts`, `k1`, true)], complete: false })
    const { result } = await open()
    expect(result.current.viewed).toMatchObject({ label: `1 viewed`, all: false })
  })
})
