import { act, renderHook } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import type { SteerDevice } from "@/lib/steer-devices"

// new-composer.json #EXP-2974: WHAT IS LIT IS WHAT SEND USES. The hook over
// the REAL launcher (`use-launch-composer`, `use-launch-options`) with the
// synced collections stubbed by alias: a picked target that is gone holds
// Send, never reaches another device or agent, and works again once back;
// plus the two rules only the fixture's comment states (the default becomes
// the pick once the draft has content; a play button's device becomes the
// pick once it resolves).

const state = vi.hoisted(() => ({
  rows: {} as Record<string, unknown[]>,
  ready: true,
  send: vi.fn(),
  draft: { text: ``, state: null as unknown },
  setState: vi.fn(),
  boards: [] as unknown[],
  upload: vi.fn(),
  create: vi.fn(),
  toastError: vi.fn(),
}))
vi.mock(`sonner`, async (importOriginal) => ({
  ...((await importOriginal()) as Record<string, unknown>),
  toast: { error: state.toastError, dismiss: vi.fn() },
}))

vi.mock(`@/hooks/use-composer-draft`, async () => {
  const { useRef, useState } = await import(`react`)
  return {
    useComposerDraft: () => {
      const [text, set] = useState(state.draft.text)
      const textRef = useRef(text)
      const setText = useRef((next: string | ((current: string) => string)) => {
        textRef.current = typeof next === `function` ? next(textRef.current) : next
        set(textRef.current)
      }).current
      return { text, textRef, setText, state: state.draft.state, setState: state.setState }
    },
  }
})
vi.mock(`@tanstack/react-db`, async (importOriginal) => ({
  ...((await importOriginal()) as Record<string, unknown>),
  useLiveQuery: (build: (query: unknown) => unknown) => {
    let alias = ``
    const chain = { where: () => chain, select: () => chain }
    const result = build({
      from: (source: Record<string, unknown>) => {
        alias = Object.keys(source)[0] ?? ``
        return chain
      },
    })
    if (result === undefined) return { data: undefined, isReady: false }
    return { data: state.rows[alias] ?? [], isReady: state.ready }
  },
}))
vi.mock(`@/lib/enet/send-sealed`, () => import(`@/test/send-plain`))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => vi.fn() }))
vi.mock(`@/lib/collections`, () => ({
  agentCollection: {},
  teamCollection: {},
  promptCollection: {},
  skillCollection: {},
  deviceWorktreeCollection: {},
  issueCollection: { get: () => undefined, utils: { awaitTxId: vi.fn(async () => undefined) } },
  sessionCollection: { utils: { awaitTxId: vi.fn(async () => undefined) } },
  designSystemCollection: {},
  designSystemVersionCollection: {},
  designSystemDefaultCollection: {},
}))
const team = { id: `t1`, name: `Acme`, slug: `acme`, iconUrl: null }
vi.mock(`@/hooks/use-team-data`, () => ({
  useTeamBoards: () => [],
  useBoardsForTeams: () => ({ boards: state.boards, boardsReady: true }),
  useTeamById: () => ({ id: `t1`, slug: `acme` }),
  useTeamMemberships: () => ({ memberships: [], myTeams: [team] }),
}))
vi.mock(`@/hooks/use-team-statuses`, () => ({ useTeamStatuses: () => ({ resolve: () => ({ id: `s1`, status: `backlog` }) }) }))
vi.mock(`@/hooks/use-team-repos`, () => ({ useTeamRepos: () => [] }))
vi.mock(`@/hooks/use-mcp-servers`, () => ({ useMcpServers: () => ({ servers: null, error: null, refresh: vi.fn() }) }))
vi.mock(`@/lib/storage/issue-image-upload`, () => ({ uploadTeamSessionImageFile: state.upload }))
vi.mock(`@/lib/trpc-client`, () => ({
  trpc: { sessions: { send: { mutate: state.send } }, repositories: { list: { query: async () => [] } }, issues: { create: { mutate: state.create } } },
}))
vi.mock(`@/components/agent-login-dialog`, () => ({ requestAgentLogin: vi.fn() }))

import { resetKeptComposerFiles, useNewComposer, type NewComposerSeed } from "@/components/new-composer/use-new-composer"

const device = (id: string, extra: Partial<SteerDevice> = {}): SteerDevice => ({
  rowId: `row-${id}`,
  deviceId: id,
  deviceLabel: id,
  agents: [`claude`],
  caps: [`steer-files`],
  online: true,
  launchDefaults: { defaultAgent: `claude`, agents: { claude: {} } },
  ...extra,
})
const agent = (id: string, role: string | null, sortOrder: number) => ({ id, teamId: `t1`, name: id, role, ownerId: `u1`, sortOrder, icon: null, color: null })
const assistant = agent(`Assistant`, `assistant`, 0)
const builder = agent(`Builder`, null, 1)
const release = agent(`Release`, null, 2)

function mount(devices: SteerDevice[] | null, seed: NewComposerSeed | null = null) {
  const onSeedConsumed = vi.fn()
  return renderHook(
    (props: { devices: SteerDevice[] | null }) =>
      useNewComposer({ team: team as never, me: `u1`, devices: props.devices, seed, onSeedConsumed }),
    { initialProps: { devices } }
  )
}
type Hook = ReturnType<typeof mount>
const lit = (hook: Hook) => hook.result.current.tabs.selected
const type = (hook: Hook, text: string) => act(() => hook.result.current.launch.setText(text))
const submit = (hook: Hook) => act(async () => hook.result.current.submit())
const setAgents = (hook: Hook, agents: unknown[], devices: SteerDevice[] | null) => {
  state.rows = { ...state.rows, agents }
  hook.rerender({ devices })
}

beforeEach(() => {
  state.rows = { agents: [assistant, builder, release], teams: [team] }
  state.ready = true
  state.draft = { text: ``, state: null }
  state.send.mockReset().mockResolvedValue({ sessionId: `s1`, txid: 1 })
  state.setState.mockReset()
  state.boards = []
  state.upload.mockReset()
  state.create.mockReset().mockResolvedValue({ issue: { id: `i9`, identifier: `WEB-9` }, txId: 1 })
  state.toastError.mockReset()
  vi.unstubAllGlobals()
  localStorage.clear()
})

describe(`a pick stays, and Send goes there or nowhere`, () => {
  it(`a picked device that goes offline never becomes another computer`, async () => {
    const both = [device(`mint`), device(`macbook`, { isDefault: true })]
    const hook = mount(both)
    act(() => hook.result.current.selectTab(`device:mint`))
    type(hook, `Profile the launch path`)
    hook.rerender({ devices: [device(`mint`, { online: false }), both[1]!] })
    expect(lit(hook)).toBe(`device:mint`)
    expect(hook.result.current.tabs.notice).toBe(`mint is offline.`)
    expect(hook.result.current.launch.launch.device).toBeUndefined()
    expect(hook.result.current.blocked).toBe(true)
    await submit(hook)
    // The launcher's own send too: the screen is not its only guard.
    await act(async () => hook.result.current.launch.submit())
    expect(state.send).not.toHaveBeenCalled()
    expect(hook.result.current.launch.text).toBe(`Profile the launch path`)
    // Back: it works again, on that device.
    hook.rerender({ devices: both })
    expect(hook.result.current.tabs.state).toBe(`ready`)
    await submit(hook)
    expect(state.send).toHaveBeenCalledTimes(1)
    expect(state.send.mock.calls[0]![0]).toMatchObject({ deviceId: `mint` })
  })

  it(`a picked agent that is gone never becomes the Assistant`, async () => {
    const hook = mount([])
    act(() => hook.result.current.selectTab(`agent:Release`))
    type(hook, `Ship it`)
    setAgents(hook, [assistant, builder], [])
    expect(lit(hook)).toBe(`agent:Release`)
    expect(hook.result.current.tabs.notice).toBe(`Release is not available.`)
    await submit(hook)
    await act(async () => hook.result.current.launch.submit())
    expect(state.send).not.toHaveBeenCalled()
    setAgents(hook, [assistant, builder, release], [])
    await submit(hook)
    expect(state.send.mock.calls[0]![0]).toMatchObject({ agentId: `Release` })
  })

  it(`a restored tab stays while its list loads (no notice), and when its target is gone (its saved name)`, async () => {
    state.draft = { text: `Fix it`, state: { tab: `device:old`, tabName: `homelab`, teams: `all`, issue: null, picks: {}, attachmentIds: [], expanded: false } }
    const hook = mount(null)
    expect(lit(hook)).toBe(`device:old`)
    expect(hook.result.current.tabs).toMatchObject({ state: `loading`, notice: null })
    expect(hook.result.current.blocked).toBe(true)
    hook.rerender({ devices: [device(`macbook`)] })
    expect(lit(hook)).toBe(`device:old`)
    expect(hook.result.current.tabs).toMatchObject({ state: `missing`, notice: `homelab is not available.` })
    await submit(hook)
    expect(state.send).not.toHaveBeenCalled()
  })

  it(`the pick's name is saved with the draft`, () => {
    const hook = mount([device(`mint`)])
    act(() => hook.result.current.selectTab(`agent:Release`))
    type(hook, `Ship it`)
    expect(state.setState.mock.lastCall![0]).toMatchObject({ tab: `agent:Release`, tabName: `Release` })
  })
})

describe(`the rules only new-composer.json's comment states`, () => {
  it(`the shown default becomes the pick once the draft has content`, () => {
    state.rows = { ...state.rows, agents: [builder, release] }
    const hook = mount([])
    expect(lit(hook)).toBe(`agent:Builder`)
    // Nothing written: the default may still move.
    setAgents(hook, [release], [])
    expect(lit(hook)).toBe(`agent:Release`)
    type(hook, `Ship it`)
    setAgents(hook, [assistant, builder, release], [])
    expect(lit(hook)).toBe(`agent:Release`)
  })

  it(`never before the lists are in`, () => {
    state.ready = false
    state.rows = { ...state.rows, agents: [] }
    const hook = mount([])
    type(hook, `Ship it`)
    expect(lit(hook)).toBe(`issue`)
    state.ready = true
    setAgents(hook, [assistant], [])
    expect(lit(hook)).toBe(`agent:Assistant`)
  })

  const play: NewComposerSeed = { issueIds: [`i1`] }

  it(`a play button's device becomes the pick once it resolves; Send is held until then`, () => {
    const hook = mount(null, play)
    expect(hook.result.current.tabs.state).toBe(`loading`)
    expect(hook.result.current.blocked).toBe(true)
    const mint = device(`mint`, { isDefault: true })
    hook.rerender({ devices: [mint, device(`macbook`)] })
    expect(lit(hook)).toBe(`device:mint`)
    // It goes: not another computer.
    hook.rerender({ devices: [{ ...mint, online: false }, device(`macbook`)] })
    expect(lit(hook)).toBe(`device:mint`)
    expect(hook.result.current.tabs.state).toBe(`missing`)
  })

  it(`no device to start on: the default, and a device that comes later changes nothing`, () => {
    const hook = mount([], play)
    expect(lit(hook)).toBe(`agent:Assistant`)
    hook.rerender({ devices: [device(`mint`)] })
    expect(lit(hook)).toBe(`agent:Assistant`)
  })

  it(`a play button that names a device keeps it, offline or not`, () => {
    const hook = mount([device(`mint`, { online: false }), device(`macbook`)], { issueIds: [`i1`], deviceId: `mint` })
    expect(lit(hook)).toBe(`device:mint`)
    expect(hook.result.current.tabs.notice).toBe(`mint is offline.`)
  })
})

// #EXP-3045: the files upload before the issue is created.
describe(`the Issue tab's files`, () => {
  const pdf = (name: string) => new File([`x`], name, { type: `application/pdf` })
  const toasts = () => state.toastError.mock.calls as [string, { description?: string; action?: { onClick: () => void } }][]
  let down: Set<string>

  const open = async (files: File[]) => {
    const hook = mount([], { issueIds: [], tab: `issue`, title: `Crash`, text: `It broke`, files })
    await act(async () => {})
    return hook
  }

  beforeEach(() => {
    down = new Set()
    resetKeptComposerFiles()
    state.boards = [{ id: `b1`, slug: `web`, name: `Web`, prefix: `WEB`, teamId: `t1`, sortOrder: 1 }]
    state.upload.mockImplementation(async (teamId: string, file: File) => {
      if (down.has(file.name)) throw new Error(`No room`)
      return { id: `${teamId}-${file.name}`, filename: file.name }
    })
  })

  it(`one fails: no issue, everything stays; Retry uploads it and creates one issue`, async () => {
    down.add(`b.pdf`)
    const hook = await open([pdf(`a.pdf`), pdf(`b.pdf`)])
    await submit(hook)
    expect(state.create).not.toHaveBeenCalled()
    expect(hook.result.current.issue.title).toBe(`Crash`)
    expect(hook.result.current.launch.text).toBe(`It broke`)
    expect(hook.result.current.launch.images).toHaveLength(2)
    expect(hook.result.current.busy).toBe(false)
    expect(toasts().at(-1)![0]).toBe(`Couldn't upload b.pdf`)

    down.clear()
    state.upload.mockClear()
    await act(async () => toasts().at(-1)![1].action!.onClick())
    expect(state.upload).toHaveBeenCalledTimes(1)
    expect(state.create).toHaveBeenCalledTimes(1)
    expect(state.create.mock.calls[0]![0]).toMatchObject({ title: `Crash`, description: `It broke`, attachmentIds: [`t1-a.pdf`, `t1-b.pdf`] })
    expect(hook.result.current.launch.images).toEqual([])
    expect(hook.result.current.launch.text).toBe(``)
  })

  it(`removed, the file no longer holds it back`, async () => {
    down.add(`b.pdf`)
    const hook = await open([pdf(`a.pdf`), pdf(`b.pdf`)])
    act(() => void hook.result.current.launch.removeImage(hook.result.current.launch.images[1]!.url))
    await submit(hook)
    expect(state.create.mock.calls[0]![0]).toMatchObject({ attachmentIds: [`t1-a.pdf`] })
  })

  it(`two presses create one issue`, async () => {
    const hook = await open([pdf(`a.pdf`)])
    await act(async () => void (await Promise.all([hook.result.current.submit(), hook.result.current.submit()])))
    expect(state.create).toHaveBeenCalledTimes(1)
  })

  it(`a file picked while the issue is being created stays in the draft`, async () => {
    const hook = await open([pdf(`a.pdf`)])
    let created: (value: unknown) => void = () => {}
    state.create.mockImplementation(() => new Promise((resolve) => (created = resolve)))
    let done: Promise<void>
    await act(async () => void (done = hook.result.current.submit()))
    await act(async () => void hook.result.current.launch.addFiles([pdf(`late.pdf`)], 0))
    await act(async () => {
      created({ issue: { id: `i9`, identifier: `WEB-9` }, txId: 1 })
      await done
    })
    expect(hook.result.current.launch.images.map((image) => image.file.name)).toEqual([`late.pdf`])
  })

  it(`a reopened draft offline keeps its files and sends nothing without them`, async () => {
    state.draft = {
      text: `It broke`,
      state: { tab: `issue`, teams: `all`, issue: { title: `Crash`, teamId: `t1`, boardId: `b1`, status: null, priority: 0, assigneeId: null, labelIds: [] }, picks: {}, attachmentIds: [`att-1`], expanded: false },
    }
    const fetcher = vi.fn(async (): Promise<Response> => Promise.reject(new TypeError(`Failed to fetch`)))
    vi.stubGlobal(`fetch`, fetcher)
    const hook = mount([])
    await act(async () => {})
    act(() => hook.result.current.issue.setTitle(`Crash again`))
    expect(state.setState.mock.lastCall![0]).toMatchObject({ attachmentIds: [`att-1`] })
    await submit(hook)
    expect(state.create).not.toHaveBeenCalled()
    expect(toasts().at(-1)![0]).toBe(`Couldn't load the file`)

    fetcher.mockImplementation(async () => new Response(`x`, { headers: { "Content-Type": `application/pdf` } }))
    await act(async () => void window.dispatchEvent(new Event(`online`)))
    await act(async () => {})
    expect(hook.result.current.launch.images.map((image) => image.uploadedId)).toEqual([`att-1`])
    await submit(hook)
    expect(state.create).toHaveBeenCalledTimes(1)
  })

  it(`a reopened draft names the files that are gone, once and without Retry`, async () => {
    state.draft = {
      text: `It broke`,
      state: { tab: `issue`, teams: `all`, issue: { title: `Crash`, teamId: `t1`, boardId: `b1`, status: null, priority: 0, assigneeId: null, labelIds: [] }, picks: {}, attachmentIds: [`att-1`, `att-2`, `att-3`], expanded: false },
    }
    const answers: Record<string, () => Response> = {
      "att-1": () => new Response(null, { status: 404 }),
      "att-2": () => new Response(null, { status: 404 }),
      "att-3": () => new Response(`x`, { headers: { "Content-Type": `application/pdf` } }),
    }
    vi.stubGlobal(`fetch`, vi.fn(async (url: string) => answers[url.split(`/`).at(-1)!]!()))
    const hook = mount([])
    await act(async () => {})
    await act(async () => void window.dispatchEvent(new Event(`online`)))
    expect(toasts()).toHaveLength(1)
    expect(toasts()[0]![0]).toBe(`Couldn't load 2 files`)
    expect(toasts()[0]![1]?.action).toBeUndefined()
    act(() => hook.result.current.issue.setTitle(`Crash again`))
    expect(state.setState.mock.lastCall![0]).toMatchObject({ attachmentIds: [`att-3`] })
  })
})
