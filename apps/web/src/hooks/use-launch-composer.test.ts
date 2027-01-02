import { act, renderHook } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/composer-home.json" with { type: "json" }
import type { SteerDevice } from "@/lib/steer-devices"
import { TEMPORARY_PICK } from "@exp/domain-contract/composer-agent-row"

// EXP-825 / EXP-1293: the composer's model: swap rules, submit labels, the
// blocked matrix, seed consumption and THE start, ONE `sessions.send` that
// opens the new chat. The synced collections are stubbed by ALIAS: the
// hook names its query sources (`p` prompts, `issues`), so the fake
// `useLiveQuery` hands each one its own rows.

const mockState = vi.hoisted(() => ({
  rows: {} as Record<string, unknown[]>,
  boards: [] as unknown[],
  repos: null as { id: string; fullName: string }[] | null,
  upload: vi.fn(),
  send: vi.fn(),
  navigate: vi.fn(),
  awaitTxId: vi.fn(),
  scopeBoards: [] as unknown[],
  toastError: vi.fn(),
}))

// #FEED-219: the composer field as a plain field (no drafts shape here).
vi.mock(`@/hooks/use-composer-draft`, () => import(`@/test/composer-draft-plain`))
vi.mock(`@tanstack/react-db`, async (importOriginal) => {
  const actual = (await importOriginal()) as Record<string, unknown>
  return {
    ...actual,
    useLiveQuery: (build: (query: unknown) => unknown) => {
      let alias = ``
      const chain = { where: () => chain, select: () => chain }
      const query = {
        from: (source: Record<string, unknown>) => {
          alias = Object.keys(source)[0] ?? ``
          return chain
        },
      }
      const result = build(query)
      if (result === undefined) return { data: undefined }
      return { data: mockState.rows[alias] ?? [] }
    },
  }
})
vi.mock(`@/lib/enet/send-sealed`, () => import(`@/test/send-plain`))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => mockState.navigate }))
vi.mock(`@/lib/collections`, () => ({
  agentCollection: {},
  teamCollection: {},
  promptCollection: {},
  skillCollection: {},
  deviceWorktreeCollection: {},
  issueCollection: {},
  sessionCollection: { utils: { awaitTxId: mockState.awaitTxId } },
  // #EXP-2772: the Design pick's shapes (none synced here).
  designSystemCollection: {},
  designSystemVersionCollection: {},
  designSystemDefaultCollection: {},
}))
vi.mock(`@/hooks/use-team-data`, () => ({
  useTeamBoards: () => mockState.boards,
  useBoardsForTeams: () => ({ boards: mockState.scopeBoards, boardsReady: true }),
  useTeamById: () => ({ id: `t1`, slug: `acme` }),
  useTeamMemberships: () => ({ memberships: [], myTeams: [] }),
}))
vi.mock(`@/hooks/use-team-repos`, () => ({
  useTeamRepos: () => mockState.repos,
}))
vi.mock(`@/hooks/use-mcp-servers`, () => ({
  useMcpServers: () => ({ servers: null, error: null, refresh: vi.fn() }),
}))
vi.mock(`@/hooks/use-session-tree`, () => ({
}))
vi.mock(`@/lib/storage/issue-image-upload`, () => ({
  uploadTeamSessionImageFile: mockState.upload,
}))
vi.mock(`@/lib/trpc-client`, () => ({
  trpc: {
    sessions: { send: { mutate: mockState.send } },
    repositories: {
      list: { query: async ({ teamId }: { teamId: string }) => (teamId === `t1` ? [{ id: `r1`, fullName: `acme/beta` }] : []) },
    },
  },
}))
vi.mock(`@/components/agent-login-dialog`, () => ({ requestAgentLogin: vi.fn() }))
vi.mock(`sonner`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("sonner")>()),
  toast: { error: mockState.toastError, dismiss: vi.fn() },
}))

import {
  buildSendInput,
  homeEffectiveTeamId,
  plainChatTeamIds,
  submitLabelFor,
  useLaunchComposer,
  type LaunchSeed,
} from "@/hooks/use-launch-composer"

const device: SteerDevice = {
  rowId: `row-1`,
  deviceId: `dev-1`,
  deviceLabel: `buildbox`,
  agents: [`claude`],
  caps: [`steer-files`],
  online: true,
  launchDefaults: {
    defaultAgent: `claude`,
    agents: { claude: {} },
  },
}

const board = (id: string, repositoryId: string | null, defaultBranch: string | null = null) => ({
  id,
  teamId: `t1`,
  name: id,
  repositoryId,
  defaultBranch,
})

const issue = (id: string, boardId: string, status = `backlog`) => ({
  id,
  boardId,
  teamId: `t1`,
  identifier: id.toUpperCase(),
  title: `Issue ${id}`,
  status,
  priority: `none`,
  createdAt: new Date(`2026-09-01T00:00:00Z`),
})

const prompt = (id: string, extra: Record<string, unknown> = {}) => ({
  id,
  teamId: `t1`,
  name: `Prompt ${id}`,
  icon: null,
  sortOrder: 1,
  createdAt: new Date(0),
  updatedAt: new Date(0),
  ...extra,
})

// S-3: the synced `agents` rows the agent row lists.
const agentRow = (id: string, name = `Triage`, role = `agent`, ownerId = `u-x`) => ({
  id,
  teamId: `t1`,
  name,
  icon: `bot`,
  color: `#8b5cf6`,
  sortOrder: 1,
  role,
  ownerId,
})

function mount(
  seed: LaunchSeed | null = null,
  devices: SteerDevice[] | null = [device],
  agentRowShown = false
) {
  const onSeedConsumed = vi.fn()
  const onStarted = vi.fn()
  const hook = renderHook(() =>
    useLaunchComposer({
      teamId: `t1`,
      devices,
      seed,
      onSeedConsumed,
      onStarted,
      agentRow: agentRowShown,
      me: `u-me`,
    })
  )
  return { ...hook, onSeedConsumed, onStarted }
}

beforeEach(() => {
  mockState.rows = {
    p: [prompt(`pr-1`)],
    issues: [issue(`i1`, `b1`), issue(`i2`, `b1`), issue(`i3`, `b2`)],
  }
  mockState.boards = [board(`b1`, `repo-1`), board(`b2`, `repo-1`)]
  mockState.repos = [{ id: `repo-1`, fullName: `acme/app` }]
  mockState.rows.agents = [agentRow(`ag-1`), agentRow(`ag-me`, `Assistant`, `assistant`, `u-me`)]
  mockState.upload.mockReset()
  mockState.send.mockReset()
  mockState.send.mockResolvedValue({ sessionId: `s-new`, messageId: null, txid: 42 })
  mockState.navigate.mockReset()
  mockState.awaitTxId.mockReset()
  mockState.awaitTxId.mockResolvedValue(true)
  mockState.toastError.mockReset()
  vi.stubGlobal(`URL`, {
    ...URL,
    createObjectURL: vi.fn((file: File) => `blob:${file.name}`),
    revokeObjectURL: vi.fn(),
  })
})

describe(`submitLabelFor`, () => {
  it(`labels each subject`, () => {
    expect(submitLabelFor(null)).toBe(`Start session`)
    expect(submitLabelFor({ kind: `issues`, ids: [`a`] })).toBe(`Start coding`)
    expect(submitLabelFor({ kind: `issues`, ids: [`a`, `b`] })).toBe(`Start batch · 2`)
    expect(submitLabelFor({ kind: `prompt`, id: `x` })).toBe(`Start session`)
    // S-3: a message to the agent row's pick sends; it starts nothing.
    expect(submitLabelFor({ kind: `issues`, ids: [`a`] }, true)).toBe(`Send`)
  })
})

describe(`buildSendInput`, () => {
  const options = {
    agent: `claude`,
    model: `opus`,
    effort: ``,
    account: `work`,
    mcpServerIds: [`m1`],
  }

  it(`maps the runner picks and an issue subject`, () => {
    expect(
      buildSendInput({
        teamId: `t1`,
        deviceId: `dev-1`,
        options,
        text: `  `,
        attachmentIds: [],
        subject: { kind: `issues`, ids: [`i1`, `i2`] },
        repoId: `repo-1`,
      })
    ).toEqual({
      teamId: `t1`,
      deviceId: `dev-1`,
      cli: `claude`,
      account: `work`,
      model: `opus`,
      mcpServerIds: [`m1`],
      issueIds: [`i1`, `i2`],
    })
  })

  // #EXP-2772 (design-systems.json `composerPick`): a Temporary session's
  // Design pick rides as `designSystemPick`; the default (null) stays out.
  it(`carries the Design pick only when it differs from the default`, () => {
    const base = { teamId: `t1`, deviceId: `dev-1`, options, text: `Hi`, attachmentIds: [], subject: null, repoId: `` }
    expect(buildSendInput({ ...base, designSystemPick: `ds-1` })).toMatchObject({ designSystemPick: `ds-1` })
    expect(buildSendInput({ ...base, designSystemPick: `none` })).toMatchObject({ designSystemPick: `none` })
    expect(buildSendInput({ ...base, designSystemPick: null })).not.toHaveProperty(`designSystemPick`)
    expect(buildSendInput({ ...base, agentId: `a1`, designSystemPick: `ds-1` })).not.toHaveProperty(`designSystemPick`)
  })

  it(`sends a prompt beside its repository, a chat with its repository`, () => {
    const base = {
      teamId: `t1`,
      deviceId: `dev-1`,
      options: { ...options, account: undefined, mcpServerIds: undefined },
      text: `hello`,
      attachmentIds: [`att-1`],
      repoId: `repo-1`,
    }
    expect(buildSendInput({ ...base, subject: { kind: `prompt`, id: `pr-1` } })).toMatchObject({
      promptId: `pr-1`,
      repositoryId: `repo-1`,
      text: `hello`,
      attachmentIds: [`att-1`],
    })
    expect(
      buildSendInput({ ...base, subject: { kind: `prompt`, id: `pr-1` }, repoId: `` })
    ).not.toHaveProperty(`repositoryId`)
    const chat = buildSendInput({ ...base, subject: null })
    expect(chat).toMatchObject({ repositoryId: `repo-1` })
    expect(chat).not.toHaveProperty(`issueIds`)
    expect(chat).not.toHaveProperty(`promptId`)
    expect(buildSendInput({ ...base, subject: null, repoId: `` })).not.toHaveProperty(`repositoryId`)
  })
  it(`S-3: a picked agent is a message: agentId, text, attachments and issues, no runner picks`, () => {
    expect(
      buildSendInput({
        teamId: `t1`,
        deviceId: `dev-1`,
        options,
        text: `triage the inbox`,
        attachmentIds: [`att-1`],
        subject: { kind: `issues`, ids: [`i1`] },
        repoId: `repo-1`,
        agentId: `ag-1`,
      })
    ).toEqual({
      teamId: `t1`,
      agentId: `ag-1`,
      text: `triage the inbox`,
      attachmentIds: [`att-1`],
      issueIds: [`i1`],
    })
  })
  it(`#FEED-316: a message to an agent carries the turn's Computer use pick, both ways`, () => {
    const send = { teamId: `t1`, deviceId: `dev-1`, options, text: `go`, attachmentIds: [], subject: null, repoId: ``, agentId: `ag-1` }
    expect(buildSendInput({ ...send, agentComputerUse: true })).toMatchObject({ computerUse: true })
    expect(buildSendInput({ ...send, agentComputerUse: false })).toMatchObject({ computerUse: false })
    expect(buildSendInput(send)).not.toHaveProperty(`computerUse`)
  })
  // #EXP-2696: the agent tab's model pick rides the message (the
  // conversation's from that turn on, created or resumed).
  it(`#EXP-2696: a message to an agent carries its model pick, none = unchanged`, () => {
    const send = { teamId: `t1`, deviceId: `dev-1`, options, text: `go`, attachmentIds: [], subject: null, repoId: ``, agentId: `ag-1` }
    expect(buildSendInput({ ...send, agentModel: `haiku` })).toMatchObject({ agentId: `ag-1`, model: `haiku` })
    expect(buildSendInput({ ...send, agentModel: null })).not.toHaveProperty(`model`)
    expect(buildSendInput(send)).not.toHaveProperty(`model`)
  })
})

describe(`useLaunchComposer subject`, () => {
  it(`swaps between issues and a prompt`, () => {
    const { result } = mount()
    act(() => result.current.toggleIssue(`i1`))
    act(() => result.current.toggleIssue(`i2`))
    expect(result.current.subject).toEqual({ kind: `issues`, ids: [`i1`, `i2`] })
    expect(result.current.submitLabel).toBe(`Start batch · 2`)
    act(() => result.current.pickPrompt(`pr-1`))
    expect(result.current.subject).toEqual({ kind: `prompt`, id: `pr-1` })
    expect(result.current.selectedPrompt?.name).toBe(`Prompt pr-1`)
    act(() => result.current.toggleIssue(`i3`))
    expect(result.current.subject).toEqual({ kind: `issues`, ids: [`i3`] })
    act(() => result.current.toggleIssue(`i3`))
    expect(result.current.subject).toBeNull()
    act(() => result.current.pickPrompt(`pr-1`))
    act(() => result.current.clearPrompt())
    expect(result.current.subject).toBeNull()
  })

  it(`lists the team's prompts in server order`, () => {
    mockState.rows.p = [prompt(`b`, { sortOrder: 2 }), prompt(`a`, { sortOrder: 1 })]
    const { result } = mount()
    expect(result.current.prompts.map((row) => row.id)).toEqual([`a`, `b`])
  })

  it(`blocks a subjectless start without text; a synced prompt needs none`, () => {
    const { result } = mount()
    expect(result.current.blocked).toBe(true)
    act(() => result.current.setText(`hi`))
    expect(result.current.blocked).toBe(false)
    act(() => result.current.setText(``))
    act(() => result.current.pickPrompt(`pr-1`))
    expect(result.current.blocked).toBe(false)
    // A prompt whose row is not synced (or gone) cannot start.
    act(() => result.current.pickPrompt(`pr-gone`))
    expect(result.current.blocked).toBe(true)
  })

  it(`#EXP-2171: a batch whose boards default to different repositories asks for one`, () => {
    mockState.boards = [board(`b1`, `repo-1`), board(`b2`, `repo-2`)]
    const { result } = mount()
    act(() => result.current.toggleIssue(`i1`))
    act(() => result.current.toggleIssue(`i3`))
    act(() => result.current.setRepoId(``))
    expect(result.current.spansRepos).toBe(true)
    expect(result.current.blocked).toBe(true)
    act(() => result.current.setRepoId(`repo-2`))
    expect(result.current.blocked).toBe(false)
  })

  it(`#EXP-2171: the picked repository rides an issues send only when asked for`, () => {
    const base = {
      teamId: `t`,
      deviceId: `d`,
      options: { agent: `claude` } as never,
      text: `go`,
      attachmentIds: [],
      subject: { kind: `issues` as const, ids: [`i1`] },
      repoId: `repo-1`,
    }
    expect(buildSendInput(base)).not.toHaveProperty(`repositoryId`)
    expect(buildSendInput({ ...base, issuesRepoId: `repo-2` })).toMatchObject({ issueIds: [`i1`], repositoryId: `repo-2` })
  })

  it(`blocks without a device`, () => {
    const { result } = mount(null, [])
    act(() => result.current.setText(`hi`))
    expect(result.current.blocked).toBe(true)
  })

  it(`S-3: the agent row preselects the viewer's Assistant; a message needs no device`, () => {
    const { result } = mount(null, [], true)
    expect(result.current.agentRow?.options).toEqual([`ag-me`, `ag-1`, `temporary`])
    expect(result.current.recipient?.id).toBe(`ag-me`)
    expect(result.current.submitLabel).toBe(`Send`)
    // Something to say, then it sends without any machine of the caller's.
    expect(result.current.blocked).toBe(true)
    act(() => result.current.setText(`hi`))
    expect(result.current.blocked).toBe(false)
    act(() => result.current.pickRecipient(`temporary`))
    expect(result.current.recipient).toBeNull()
    expect(result.current.agentRow?.label).toBe(`Temporary session`)
    // A temporary session needs a device again.
    expect(result.current.blocked).toBe(true)
  })

  it(`S-3: without the agent row it is a temporary session`, () => {
    const { result } = mount()
    expect(result.current.agentRow).toBeNull()
    expect(result.current.recipient).toBeNull()
  })

  it(`S-3: a seeded issue starts the row on Temporary session (composer-home.json seedCases)`, () => {
    const { result } = mount({ issueIds: [`i1`] }, [device], true)
    expect(result.current.subject).toEqual({ kind: `issues`, ids: [`i1`] })
    expect(result.current.agentRow?.selected).toBe(`temporary`)
    expect(result.current.recipient).toBeNull()
    // A tap on an agent afterwards wins; the chipped issue rides along.
    act(() => result.current.pickRecipient(`ag-1`))
    expect(result.current.recipient?.id).toBe(`ag-1`)
    expect(result.current.subject).toEqual({ kind: `issues`, ids: [`i1`] })
  })

  it(`S-3: a device seed starts the row on Temporary session`, () => {
    const { result } = mount({ issueIds: [], deviceId: `dev-1` }, [device], true)
    expect(result.current.agentRow?.selected).toBe(`temporary`)
  })

  it(`S-3: picking an issue or a prompt moves the row to Temporary session (subjectCases)`, () => {
    const { result } = mount(null, [device], true)
    expect(result.current.recipient?.id).toBe(`ag-me`)
    act(() => result.current.toggleIssue(`i1`))
    expect(result.current.agentRow?.selected).toBe(`temporary`)
    act(() => result.current.pickRecipient(`ag-1`))
    act(() => result.current.pickPrompt(`pr-1`))
    expect(result.current.agentRow?.selected).toBe(`temporary`)
    expect(result.current.subject).toEqual({ kind: `prompt`, id: `pr-1` })
  })

  // EXP-1450 (composer-home.json `agentRow.pickCases`): a tap on the row
  // never drops the issue chips; only a prompt goes when an agent is picked.
  for (const c of fixture.agentRow.pickCases) {
    it(`pickCases: ${c.name}`, () => {
      const { result } = mount(null, [device], true)
      const subject = c.subject as { kind: string; ids?: string[]; id?: string } | null
      if (subject?.kind === `issues`) for (const id of subject.ids ?? []) act(() => result.current.toggleIssue(id))
      if (subject?.kind === `prompt`) act(() => result.current.pickPrompt(subject.id ?? ``))
      act(() => result.current.pickRecipient(c.pick === `g-me` ? `ag-me` : c.pick === `g-b` ? `ag-1` : c.pick))
      expect(result.current.subject).toEqual(c.expected)
    })
  }

  // EXP-1450 (composer-home.json `agentRow.controlCases`): start coding from
  // an issue, switch a control: the issue stays attached.
  for (const c of fixture.agentRow.controlCases) {
    it(`controlCases: ${c.name}`, () => {
      const other: SteerDevice = { ...device, rowId: `row-2`, deviceId: `dev-2`, agents: [`claude`, `codex`] }
      const { result } = mount({ issueIds: [`i1`] }, [device, other], true)
      expect(result.current.subject).toEqual({ kind: `issues`, ids: [`i1`] })
      act(() => {
        const launch = result.current.launch
        if (c.control === `agentRow`) result.current.pickRecipient(`ag-1`)
        if (c.control === `device`) launch.setDeviceId(`dev-2`)
        if (c.control === `agent`) launch.switchAgent(`codex`)
        if (c.control === `account`) launch.setAccountKey(`codex:ambient`)
        if (c.control === `model`) launch.setModel(`opus`)
        if (c.control === `effort`) launch.setEffortValue(`high`)
      })
      expect(result.current.subject).toEqual({ kind: `issues`, ids: [`i1`] })
      expect(result.current.checkedIssues.map((row) => row.id)).toEqual([`i1`])
    })
  }

  it(`consumes a seed once: issues, text only into an empty draft`, () => {
    const { result, onSeedConsumed } = mount({ issueIds: [`i1`, `i1`], text: `do it` })
    expect(result.current.subject).toEqual({ kind: `issues`, ids: [`i1`] })
    expect(result.current.text).toBe(`do it`)
    expect(onSeedConsumed).toHaveBeenCalledTimes(1)
  })

  describe(`EXP-1635: a share's seed (share-targets.json step 2)`, () => {
    const png = (name: string) => new File([`x`], name, { type: `image/png` })

    beforeEach(() => {
      URL.createObjectURL = vi.fn((file: Blob) => `blob:${(file as File).name}`)
      URL.revokeObjectURL = vi.fn()
    })

    it(`the agent row lands on the picked agent, the text and files are pending, nothing is sent`, () => {
      const { result, onSeedConsumed } = mount(
        { issueIds: [], text: `look`, files: [png(`a.png`)], pick: `ag-1` },
        [device],
        true
      )
      expect(result.current.recipient?.id).toBe(`ag-1`)
      expect(result.current.images.map((image) => image.file.name)).toEqual([`a.png`])
      expect(result.current.text).toContain(`look`)
      expect(result.current.text).toContain(`[Image #1]`)
      expect(onSeedConsumed).toHaveBeenCalledTimes(1)
      expect(mockState.send).not.toHaveBeenCalled()
    })

    it(`New chat lands on Temporary session`, () => {
      const { result } = mount({ issueIds: [], text: `hi`, pick: `temporary` }, [device], true)
      expect(result.current.agentRow?.selected).toBe(`temporary`)
      expect(result.current.recipient).toBeNull()
    })

    it(`the composer's own cap applies`, () => {
      // #EXP-2900: 25 attachments per message, images and files together.
      const files = Array.from({ length: 26 }, (_, n) => png(`${n}.png`))
      const { result } = mount({ issueIds: [], files, pick: `temporary` }, [device], true)
      expect(result.current.images).toHaveLength(25)
    })
  })
})

describe(`useLaunchComposer start`, () => {
  it(`sends ONE sessions.send in the team and opens the new chat`, async () => {
    const { result, onStarted } = mount()
    act(() => result.current.toggleIssue(`i1`))
    act(() => result.current.setText(`keep it small`))
    await act(() => result.current.submit())
    expect(mockState.send).toHaveBeenCalledTimes(1)
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({
      teamId: `t1`,
      deviceId: `dev-1`,
      cli: `claude`,
      issueIds: [`i1`],
      text: `keep it small`,
    })
    expect(mockState.awaitTxId).toHaveBeenCalledWith(42)
    expect(onStarted).toHaveBeenCalledWith(`s-new`)
    expect(mockState.navigate).toHaveBeenCalledWith({
      to: `/t/$teamSlug/sessions/$sessionId`,
      params: { teamSlug: `acme`, sessionId: `s-new` },
    })
    // The draft is done with.
    expect(result.current.subject).toBeNull()
    expect(result.current.text).toBe(``)
  })

  it(`S-3: a seeded issue sends a launch with the issue, not a message to the Assistant`, async () => {
    const { result } = mount({ issueIds: [`i1`] }, [device], true)
    act(() => result.current.setText(`fix it`))
    await act(() => result.current.submit())
    expect(mockState.send).toHaveBeenCalledTimes(1)
    const input = mockState.send.mock.calls[0]![0]
    expect(input).toMatchObject({ teamId: `t1`, deviceId: `dev-1`, issueIds: [`i1`] })
    expect(input).not.toHaveProperty(`agentId`)
  })

  it(`S-3: a picked agent sends sessions.send({agentId}) and opens its chat`, async () => {
    const { result, onStarted } = mount(null, [], true)
    act(() => result.current.pickRecipient(`ag-1`))
    act(() => result.current.setText(`what is open?`))
    await act(() => result.current.submit())
    expect(mockState.send).toHaveBeenCalledTimes(1)
    expect(mockState.send.mock.calls[0]![0]).toEqual({
      teamId: `t1`,
      agentId: `ag-1`,
      text: `what is open?`,
    })
    expect(onStarted).toHaveBeenCalledWith(`s-new`)
    expect(mockState.navigate).toHaveBeenCalledWith({
      to: `/t/$teamSlug/agents/$agentId`,
      params: { teamSlug: `acme`, agentId: `ag-1` },
    })
    expect(result.current.subject).toBeNull()
    expect(result.current.text).toBe(``)
  })

  it(`starts a prompt run: promptId beside the repository and the typed text`, async () => {
    const { result } = mount()
    act(() => result.current.pickPrompt(`pr-1`))
    act(() => result.current.setText(`only the web app`))
    await act(() => result.current.submit())
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({
      teamId: `t1`,
      promptId: `pr-1`,
      repositoryId: `repo-1`,
      text: `only the web app`,
    })
    expect(result.current.subject).toBeNull()
  })

  it(`uploads files first and sends their ids`, async () => {
    mockState.upload.mockResolvedValue({ id: `att-1`, filename: `shot.png` })
    const { result } = mount()
    act(() => {
      result.current.addFiles([new File([`x`], `shot.png`, { type: `image/png` })], 0)
    })
    await act(() => result.current.submit())
    expect(mockState.upload).toHaveBeenCalledTimes(1)
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({
      attachmentIds: [`att-1`],
      repositoryId: `repo-1`,
    })
  })

  it(`keeps the draft and toasts when the send fails`, async () => {
    mockState.send.mockRejectedValue(new Error(`nope`))
    const { result, onStarted } = mount()
    act(() => result.current.setText(`hi`))
    await act(() => result.current.submit())
    expect(mockState.toastError).toHaveBeenCalled()
    expect(onStarted).not.toHaveBeenCalled()
    expect(mockState.navigate).not.toHaveBeenCalled()
    expect(result.current.text).toBe(`hi`)
    expect(result.current.busy).toBe(false)
  })

  it(`EXP-1537: text typed while the start was in flight stays (composer-send.json)`, async () => {
    let resolve!: (value: { sessionId: string; txid: number }) => void
    mockState.send.mockImplementation(() => new Promise((res) => (resolve = res)))
    const { result } = mount()
    act(() => result.current.setText(`hi`))
    let done: Promise<void> | undefined
    act(() => {
      done = result.current.submit()
    })
    await vi.waitFor(() => expect(mockState.send).toHaveBeenCalledTimes(1))
    act(() => result.current.setText(`hi, and the docs`))
    await act(async () => {
      resolve({ sessionId: `s-new`, txid: 42 })
      await done
    })
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({ text: `hi` })
    expect(result.current.text).toBe(`hi, and the docs`)
  })

  it(`opens the chat anyway when the sync wait gives up`, async () => {
    vi.useFakeTimers()
    try {
      mockState.awaitTxId.mockReturnValue(new Promise(() => {}))
      const { result } = mount()
      act(() => result.current.setText(`hi`))
      let done: Promise<void> | undefined
      act(() => {
        done = result.current.submit()
      })
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000)
        await done
      })
      expect(mockState.navigate).toHaveBeenCalledTimes(1)
    } finally {
      vi.useRealTimers()
    }
  })
})

describe(`#EXP-2027 Home: the composer over every member team`, () => {
  const teams = [
    { id: `t2`, name: `Alpha`, iconUrl: null },
    { id: `t1`, name: `Beta`, iconUrl: null },
  ]

  it(`plainChatTeamIds: the pick in team order, else the resolver's, never silently the first`, () => {
    expect(plainChatTeamIds(null, teams, `t1`)).toEqual([`t1`])
    expect(plainChatTeamIds(null, teams, null)).toEqual([])
    expect(plainChatTeamIds([`t1`, `t2`], teams, `t1`)).toEqual([`t2`, `t1`])
    expect(plainChatTeamIds([`gone`], teams, `t1`)).toEqual([`t1`])
    expect(plainChatTeamIds(null, [], `t1`)).toEqual([])
  })

  it(`homeEffectiveTeamId: an agent's own team (the Assistant's too, never the page's), a plain chat's first pick`, () => {
    expect(homeEffectiveTeamId({ teamId: `t1`, recipient: null, plainTeamIds: [`t2`] })).toBe(`t2`)
    expect(homeEffectiveTeamId({ teamId: `t1`, recipient: { teamId: `t2` }, plainTeamIds: [`t1`] })).toBe(`t2`)
    expect(homeEffectiveTeamId({ teamId: `t1`, recipient: { teamId: `personal` }, plainTeamIds: [`t2`] })).toBe(`personal`)
  })

  beforeEach(() => {
    localStorage.clear()
    localStorage.setItem(`scope-recent:v1:u-me:chat`, JSON.stringify([{ teamId: `t2`, boardId: null }]))
  })

  it(`#EXP-2249: no default = Choose team, the submit waits for a pick`, () => {
    localStorage.clear()
    const { result } = mountHome()
    act(() => result.current.pickRecipient(TEMPORARY_PICK))
    act(() => result.current.setText(`hi`))
    expect(result.current.teams?.picked).toEqual([])
    expect(result.current.blocked).toBe(true)
    act(() => result.current.teams!.onChange([`t1`]))
    expect(result.current.blocked).toBe(false)
  })

  it(`#EXP-2273: what is written moves the team until it is picked by hand`, async () => {
    mockState.scopeBoards = [{ id: `b1`, teamId: `t1`, name: `Beta`, prefix: `BETA`, sortOrder: 1, repositoryId: `r1` }]
    const { result } = mountHome()
    act(() => result.current.pickRecipient(TEMPORARY_PICK))
    const single = () => result.current.teams?.single
    expect([result.current.teamId, single()?.reason, single()?.flash]).toEqual([`t2`, `recent`, 0])
    act(() => result.current.setText(`look at #beta-12`))
    expect([result.current.teamId, single()?.reason, single()?.flash]).toEqual([`t1`, `cue:issue`, 1])
    expect(result.current.text).toBe(`look at #beta-12`)
    act(() => result.current.setText(`look at`))
    expect([result.current.teamId, single()?.reason, single()?.flash]).toEqual([`t2`, `recent`, 1])
    act(() => result.current.setText(`https://github.com/acme/beta/pull/4`))
    await vi.waitFor(() => expect(single()?.reason).toBe(`cue:url`))
    expect([result.current.teamId, single()?.flash]).toEqual([`t1`, 2])
    act(() => result.current.setText(``))
    act(() => result.current.launch.setDeviceId(`dev-1`))
    expect(result.current.teamId).toBe(`t2`)
    mockState.rows.scopeWorktrees = [{ repoFullName: `acme/beta` }]
    act(() => result.current.setText(`hi`))
    await vi.waitFor(() => expect(single()?.reason).toBe(`cue:repo`))
    expect(result.current.teamId).toBe(`t1`)
    act(() => result.current.teams!.onChange([`t2`]))
    act(() => result.current.setText(`#BETA-1`))
    expect([result.current.teamId, single()?.reason]).toEqual([`t2`, null])
    mockState.scopeBoards = []
    mockState.rows.scopeWorktrees = []
  })

  it(`#EXP-2249: a started chat leads the chat recents; the default says why`, async () => {
    const { result } = mountHome()
    act(() => result.current.pickRecipient(TEMPORARY_PICK))
    expect(result.current.teams?.single?.reason).toBe(`recent`)
    act(() => result.current.teams!.onChange([`t1`]))
    expect(result.current.teams?.single?.reason).toBeNull()
    act(() => result.current.setText(`hi`))
    await act(() => result.current.submit())
    expect(JSON.parse(localStorage.getItem(`scope-recent:v1:u-me:chat`)!)).toEqual([
      { teamId: `t1`, boardId: null },
      { teamId: `t2`, boardId: null },
    ])
  })

  function mountHome(seedTeam: { id: string } | null = null) {
    return renderHook(() =>
      useLaunchComposer({
        teamId: `t1`,
        devices: [device],
        seed: null,
        onSeedConsumed: vi.fn(),
        agentRow: true,
        me: `u-me`,
        home: { teams, seedTeam },
      })
    )
  }

  it(`a plain chat carries the Teams pick (the resolver's team by default), sends into its first team, the others as scopeTeamIds`, async () => {
    const { result } = mountHome()
    act(() => result.current.pickRecipient(TEMPORARY_PICK))
    expect(result.current.recipient).toBeNull()
    expect(result.current.teams?.picked).toEqual([`t2`])
    expect(result.current.teamId).toBe(`t2`)
    act(() => result.current.teams!.onChange([`t1`]))
    expect(result.current.teamId).toBe(`t1`)
    // Every team checked again (null) = every team, still a list.
    act(() => result.current.teams!.onChange(null))
    expect(result.current.teams?.picked).toEqual([`t2`, `t1`])
    act(() => result.current.setText(`hi`))
    await act(() => result.current.submit())
    const input = mockState.send.mock.calls[0]![0]
    expect(input).toMatchObject({ teamId: `t2`, deviceId: `dev-1`, scopeTeamIds: [`t1`] })
  })

  it(`a plain chat with only its own team sends no scopeTeamIds`, async () => {
    const { result } = mountHome()
    act(() => result.current.pickRecipient(TEMPORARY_PICK))
    act(() => result.current.setText(`hi`))
    await act(() => result.current.submit())
    expect(mockState.send.mock.calls.at(-1)![0]).not.toHaveProperty(`scopeTeamIds`)
  })

  it(`?team= presets the plain chat's team and picks Temporary session`, () => {
    const { result } = mountHome({ id: `t1` })
    expect(result.current.recipient).toBeNull()
    expect(result.current.teams?.picked).toEqual([`t1`])
    expect(result.current.teamId).toBe(`t1`)
  })

  it(`a team agent sends into its own team; the Assistant keeps its Teams pick`, async () => {
    mockState.rows.agents = [
      { ...agentRow(`ag-2`, `Ops`), teamId: `t2` },
      agentRow(`ag-me`, `Assistant`, `assistant`, `u-me`),
    ]
    const { result } = mountHome()
    expect(result.current.recipient?.id).toBe(`ag-me`)
    expect(result.current.teamId).toBe(`t1`)
    act(() => result.current.pickRecipient(`ag-2`))
    expect(result.current.teams).toBeNull()
    expect(result.current.teamId).toBe(`t2`)
    act(() => result.current.setText(`status?`))
    await act(() => result.current.submit())
    expect(mockState.send.mock.calls[0]![0]).toEqual({ teamId: `t2`, agentId: `ag-2`, text: `status?` })
  })
})

// #EXP-2696 (composer-draft.json `state.attachmentIds`): the New composer
// uploads each picked file AT ONCE, so its draft keeps the files by id; a
// send reuses the upload when it lands in the same team, else uploads again
// there (`sessions.send` claims an owner-less upload only in its own team).
describe(`#EXP-2696 eager uploads`, () => {
  const png = () => new File([`x`], `shot.png`, { type: `image/png` })
  function mountEager(onUploaded = vi.fn()) {
    const hook = renderHook(() =>
      useLaunchComposer({
        teamId: `t1`,
        devices: [device],
        seed: null,
        onSeedConsumed: vi.fn(),
        me: `u-me`,
        eagerUploads: true,
        onUploaded,
      })
    )
    return { ...hook, onUploaded }
  }

  it(`a picked file uploads at once into the send's team and the send reuses it`, async () => {
    mockState.upload.mockResolvedValue({ id: `att-1`, filename: `shot.png` })
    const { result, onUploaded } = mountEager()
    await act(async () => {
      result.current.addFiles([png()], 0)
    })
    await act(async () => {})
    expect(mockState.upload).toHaveBeenCalledTimes(1)
    expect(mockState.upload.mock.calls[0]![0]).toBe(`t1`)
    expect(onUploaded).toHaveBeenCalledWith(`att-1`, `t1`)
    expect(result.current.images[0]).toMatchObject({ uploadedId: `att-1`, uploadTeamId: `t1` })
    await act(() => result.current.submit())
    expect(mockState.upload).toHaveBeenCalledTimes(1)
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({ attachmentIds: [`att-1`] })
  })

  it(`a restored file of another (or an unknown) team uploads again into the send's`, async () => {
    mockState.upload.mockResolvedValue({ id: `att-2`, filename: `shot.png` })
    const { result } = mountEager()
    act(() => {
      result.current.restoreImages?.([
        { kind: `image`, file: png(), url: `blob:restored`, uploadedId: `att-old`, uploadedName: `shot.png`, uploadTeamId: `` },
      ])
    })
    expect(result.current.images.map((image) => image.uploadedId)).toEqual([`att-old`])
    // Restoring the same id again adds nothing.
    act(() => {
      result.current.restoreImages?.([{ kind: `image`, file: png(), url: `blob:again`, uploadedId: `att-old`, uploadTeamId: `` }])
    })
    expect(result.current.images).toHaveLength(1)
    act(() => result.current.setText(`see [Image #1]`))
    await act(() => result.current.submit())
    expect(mockState.upload).toHaveBeenCalledTimes(1)
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({ attachmentIds: [`att-2`] })
  })

  // #EXP-3045
  const named = (name: string) => new File([`x`], name, { type: `application/pdf` })
  const toasts = () => mockState.toastError.mock.calls as [string, { description?: string; action?: { onClick: () => void } }][]

  it(`one of three fails: all are tried, it stays, and Retry uploads just that one before sending`, async () => {
    const down = new Set([`b.pdf`])
    mockState.upload.mockImplementation(async (_team: string, file: File) => {
      if (down.has(file.name)) throw new Error(`No room`)
      return { id: `att-${file.name}`, filename: file.name }
    })
    const { result } = mountEager()
    await act(async () => void result.current.addFiles([named(`a.pdf`), named(`b.pdf`), named(`c.pdf`)], 0))
    await act(async () => {})
    expect(toasts()).toMatchObject([[`Couldn't upload b.pdf`, { description: `No room` }]])
    expect(result.current.images.map((image) => image.uploadedId)).toEqual([`att-a.pdf`, undefined, `att-c.pdf`])

    await act(() => result.current.submit())
    expect(mockState.send).not.toHaveBeenCalled()
    expect(result.current.images).toHaveLength(3)

    down.clear()
    mockState.upload.mockClear()
    await act(async () => toasts().at(-1)![1].action!.onClick())
    expect(mockState.upload).toHaveBeenCalledTimes(1)
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({ attachmentIds: [`att-a.pdf`, `att-b.pdf`, `att-c.pdf`] })
  })

  it(`several fail: their number, a line per file`, async () => {
    mockState.upload.mockRejectedValue(new Error(`No room`))
    const { result } = mountEager()
    await act(async () => void result.current.addFiles([named(`a.pdf`), named(`b.pdf`)], 0))
    await act(async () => {})
    expect(toasts()).toMatchObject([[`Couldn't upload 2 files`, { description: `a.pdf: No room\nb.pdf: No room` }]])
  })

  it(`a file that landed just before the send is not sent twice`, async () => {
    let land: (value: unknown) => void = () => {}
    mockState.upload.mockImplementation(() => new Promise((resolve) => (land = resolve)))
    const { result } = mountEager()
    await act(async () => void result.current.addFiles([named(`a.pdf`)], 0))
    await act(async () => {
      const sent = result.current.submit()
      land({ id: `att-1`, filename: `a.pdf` })
      await sent
    })
    expect(mockState.upload).toHaveBeenCalledTimes(1)
    expect(mockState.send.mock.calls[0]![0]).toMatchObject({ attachmentIds: [`att-1`] })
  })

  it(`too large: named, with why`, async () => {
    const big = named(`big.zip`)
    Object.defineProperty(big, `size`, { value: 51 * 1024 * 1024 })
    const { result } = mountEager()
    await act(async () => void result.current.addFiles([big], 0))
    expect(toasts()).toMatchObject([[`Couldn't attach big.zip`, { description: `Images up to 10 MB and files up to 50 MB can be attached` }]])
    expect(result.current.images).toEqual([])
  })
})
