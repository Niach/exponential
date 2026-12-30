import { act, fireEvent, render, screen, within } from "@testing-library/react"
import type { ReactNode } from "react"
import { describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/new-composer.json"
import { composerBottomRow, composerTabs, type ComposerPresentation } from "@exp/domain-contract/new-composer"
import type { LaunchComposerModel } from "@/hooks/use-launch-composer"
import type { NewComposerModel } from "@/components/new-composer/use-new-composer"

// #EXP-2696 (new-composer.json): THE New composer's chrome over a FAKE
// model: the tabs, the Issue tab's title and Create, the one field and its
// chips, the action cluster, the top row per presentation, and no title
// line / "Implement …" line / implement button. The model has its own
// suites (the contract fixtures, `new-composer-model.test.ts`).

vi.mock(`@tanstack/react-db`, async (importOriginal) => {
  const actual = (await importOriginal()) as Record<string, unknown>
  return { ...actual, useLiveQuery: () => ({ data: [] }) }
})
vi.mock(`@/lib/collections`, () => ({
  promptCollection: {},
  boardCollection: {},
  issueCollection: {},
  pullRequestCollection: {},
  pullRequestIssueCollection: {},
}))
vi.mock(`@exp/ui`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useIsMobile: () => false,
}))
// THE genUI Tabs is hosted by `genui-tabs.tsx` (its own surface); here the
// headers are plain buttons so the test reads them.
vi.mock(`@/components/genui-tabs`, () => ({
  ASSISTANT_MARK_ICON: `exp-assistant-mark`,
  GenuiTabs: ({ tabs, value, onChange, ...rest }: { tabs: { value: string; label: string; separatorBefore?: boolean }[]; value: string; onChange: (v: string) => void; "data-testid"?: string }) => (
    <div data-testid={rest[`data-testid`]}>
      {tabs.map((tab) => (
        <button
          key={tab.value}
          type="button"
          role="tab"
          aria-selected={tab.value === value}
          data-separator={tab.separatorBefore || undefined}
          onClick={() => onChange(tab.value)}
        >
          {tab.label}
        </button>
      ))}
    </div>
  ),
}))
// THE genUI Select, as plain rows under its trigger.
vi.mock(`@/components/genui-select`, () => {
  const GenuiSelect = ({ trigger, props, onChange, disabled }: { trigger?: ReactNode; props: { title: string; value: string; options: { value: string; label: string }[] }; onChange: (v: string) => void; disabled?: boolean }) => (
    <div>
      {trigger}
      <ul data-testid={`menu-${props.title}`} data-disabled={disabled || undefined}>
        {props.options.map((option) => (
          <li key={option.value} role="option" aria-selected={option.value === props.value} onClick={() => onChange(option.value)}>
            {option.label}
          </li>
        ))}
      </ul>
    </div>
  )
  return { GenuiSelect, GenuiSelectAt: GenuiSelect }
})
vi.mock(`@/components/new-composer/new-composer-fields`, () => ({
  NewComposerFields: ({ model }: { model: NewComposerModel }) => (
    <div data-testid="fields">{model.bottomRow.fields.map((field) => `${field.id}:${field.mode}`).join(` `)}</div>
  ),
}))
vi.mock(`@/components/launch-dialog/composer-plus-menu`, () => ({
  // #EXP-2763: the phone's Team row, as the + would draw it first.
  ComposerPlusMenu: ({ team }: { team?: { value: string; onOpen: () => void } }) => (
    <>
      <button type="button" data-testid="agent-composer-plus-button" />
      {team && (
        <button type="button" data-testid="composer-menu-team" onClick={team.onOpen}>
          {team.value}
        </button>
      )}
    </>
  ),
}))
vi.mock(`@/components/launch-dialog/launch-notes`, () => ({ LaunchNotes: () => null }))

import { NewComposer, STEERING_UNAVAILABLE } from "@/components/new-composer/new-composer"

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as never
Element.prototype.scrollIntoView ??= function scrollIntoView() {}

const agents = [
  { id: `a0`, name: `Assistant`, role: `assistant`, sortOrder: 0, ownerId: `u1`, icon: null, color: null },
  { id: `a1`, name: `Builder`, role: null, sortOrder: 1, ownerId: `u2`, icon: null, color: null },
]

const mint = { id: `d1`, name: `niach-mint`, online: true, coding: true }

function fakeModel(
  selected: string | null,
  overrides: Partial<NewComposerModel> = {},
  text = ``,
  targets: Partial<Parameters<typeof composerTabs>[0]> = {}
): NewComposerModel {
  const tabs = composerTabs({ agents, me: `u1`, devices: [mint], picked: selected, ...targets })
  const kind = tabs.selected === `issue` ? `issue` : tabs.selected.startsWith(`agent:`) ? `agent` : `device`
  const launch = {
    teamId: `t1`,
    text,
    setText: vi.fn(),
    images: [],
    addFiles: vi.fn(() => 0),
    removeImage: vi.fn(() => 0),
    prompts: [],
    pickPrompt: vi.fn(),
    agentRow: { agents, options: [], selected: `a0`, agent: agents[0], label: `` },
    eligibleIssues: [],
    submitLabel: `Send`,
    blocked: false,
    busy: false,
  } as unknown as LaunchComposerModel
  return {
    launch,
    tabs,
    selectTab: vi.fn(),
    target: { kind, id: kind === `issue` ? null : tabs.selected.split(`:`)[1]! },
    bottomRow: composerBottomRow({ kind, assistant: tabs.selected === `agent:a0` }),
    teams: [
      { id: `t1`, name: `Exponential` },
      { id: `t2`, name: `Nova` },
    ] as never,
    teamFilter: `all`,
    pickTeam: vi.fn(),
    expanded: false,
    setExpanded: vi.fn(),
    issue: {
      title: ``,
      teamId: `t1`,
      boardId: `b1`,
      statusId: null,
      priority: `none`,
      assigneeId: null,
      assigneeAgentId: null,
      labelIds: [],
      board: null,
      boards: [],
      status: {} as never,
      setTitle: vi.fn(),
      setBoard: vi.fn(),
      setStatus: vi.fn(),
      setPriority: vi.fn(),
      setAssignee: vi.fn(),
      toggleLabel: vi.fn(),
      creating: false,
      canCreate: false,
      create: vi.fn(async () => true),
    },
    toggleIssue: vi.fn(() => 0),
    chippedIssues: [],
    hasContent: text.length > 0,
    submit: vi.fn(async () => {}),
    busy: false,
    blocked: false,
    discard: vi.fn(),
    draftKey: `new:u1`,
    wantsDevice: false,
    agentModel: null,
    setAgentModel: vi.fn(),
    ...overrides,
  }
}

function renderComposer(
  model: NewComposerModel,
  presentation: ComposerPresentation = `floating`,
  extra: { onClose?: () => void; onDiscard?: () => void; steeringUnavailable?: boolean } = {}
) {
  return render(<NewComposer model={model} users={[]} me="u1" presentation={presentation} {...extra} />)
}

describe(`NewComposer (new-composer.json)`, () => {
  it(`shows Issue, the agents, a divider and the device; the Assistant selected`, () => {
    renderComposer(fakeModel(null))
    const tabs = screen.getAllByRole(`tab`)
    expect(tabs.map((tab) => tab.textContent)).toEqual([`Issue`, `Assistant`, `Builder`, `niach-mint`])
    expect(tabs[3]!.getAttribute(`data-separator`)).toBe(`true`)
    expect(screen.getByRole(`tab`, { name: `Assistant` }).getAttribute(`aria-selected`)).toBe(`true`)
  })

  // new-composer.json #EXP-2974 (`rowCases`): the grouped row.
  const crowd = Array.from({ length: 9 }, (_, i) => ({ id: `c${i}`, name: `Agent ${i}`, role: null, sortOrder: 2 + i, ownerId: `u2`, icon: null, color: null }))
  const menu = (title: string) => within(screen.getByTestId(`menu-${title}`))

  it(`too many tabs: Issue, the agent and the device picker; a pick in a menu selects, a press on a picker does not`, () => {
    const model = fakeModel(`agent:c3`, {}, ``, { agents: [...agents, ...crowd] })
    renderComposer(model)
    expect(screen.queryAllByRole(`tab`)).toHaveLength(0)
    const row = screen.getByTestId(fixture.testIds.tabs)
    expect(within(row).getAllByRole(`button`).map((place) => [place.textContent, place.getAttribute(`aria-pressed`)])).toEqual([
      [`Issue`, `false`],
      [`Agent 3`, `true`],
      [`Device`, `false`],
    ])
    fireEvent.click(screen.getByTestId(fixture.testIds.agentPlace))
    fireEvent.click(screen.getByTestId(fixture.testIds.devicePlace))
    expect(model.selectTab).not.toHaveBeenCalled()
    // The tick is the recipient's; nothing is ticked where it is not.
    expect(menu(`Agent`).getAllByRole(`option`, { selected: true }).map((o) => o.textContent)).toEqual([`Agent 3`])
    expect(menu(`Device`).queryAllByRole(`option`, { selected: true })).toEqual([])
    fireEvent.click(menu(`Device`).getByText(`niach-mint`))
    expect(model.selectTab).toHaveBeenLastCalledWith(`device:d1`)
    fireEvent.click(within(row).getByText(`Issue`))
    expect(model.selectTab).toHaveBeenLastCalledWith(`issue`)
  })

  it(`the crowded row's ··· holds only Discard draft`, () => {
    renderComposer(fakeModel(null, {}, `x`, { agents: [...agents, ...crowd] }))
    act(() => {
      fireEvent.pointerDown(screen.getByTestId(fixture.testIds.more), { button: 0, ctrlKey: false, pointerType: `mouse` })
    })
    expect(screen.getAllByRole(`menuitem`).map((item) => item.textContent)).toEqual([fixture.copy.discard])
  })

  it(`a picked device that went offline: still lit and named, the notice, Send held, the text kept`, () => {
    const model = fakeModel(`device:d1`, { blocked: true }, `keep me`, { devices: [{ ...mint, online: false }] })
    renderComposer(model)
    expect(screen.getByRole(`tab`, { name: `niach-mint` }).getAttribute(`aria-selected`)).toBe(`true`)
    expect(screen.getByTestId(`new-composer-notice`).textContent).toBe(`niach-mint is offline.`)
    expect((screen.getByTestId(fixture.testIds.action) as HTMLButtonElement).disabled).toBe(true)
    const field = screen.getByTestId(fixture.testIds.field) as HTMLTextAreaElement
    expect(field.value).toBe(`keep me`)
    fireEvent.keyDown(field, { key: `Enter` })
    expect(model.submit).not.toHaveBeenCalled()
  })

  it(`still loading: no notice`, () => {
    renderComposer(fakeModel(`device:d1`, { blocked: true }, ``, { devices: [], devicesLoaded: false }))
    expect(screen.queryByTestId(`new-composer-notice`)).toBeNull()
  })

  it(`a tab press selects it`, () => {
    const model = fakeModel(null)
    renderComposer(model)
    fireEvent.click(screen.getByRole(`tab`, { name: `Issue` }))
    expect(model.selectTab).toHaveBeenCalledWith(`issue`)
  })

  it(`an agent tab: no title, its placeholder, Enter sends, Shift+Enter breaks the line`, () => {
    const model = fakeModel(`agent:a1`)
    renderComposer(model)
    expect(screen.queryByTestId(fixture.testIds.title)).toBeNull()
    const field = screen.getByTestId(fixture.testIds.field)
    expect(field.getAttribute(`placeholder`)).toBe(`Message Builder…`)
    fireEvent.keyDown(field, { key: `Enter`, shiftKey: true })
    expect(model.submit).not.toHaveBeenCalled()
    fireEvent.keyDown(field, { key: `Enter` })
    expect(model.submit).toHaveBeenCalledTimes(1)
    expect(screen.getByTestId(fixture.testIds.action).getAttribute(`aria-label`)).toBe(`Send`)
  })

  it(`a device tab's / menu is not clipped by the field's scroll box (#EXP-2425)`, () => {
    const model = fakeModel(`device:d1`, {}, `/`)
    ;(model.launch as { prompts: unknown }).prompts = [{ id: `p1`, name: `Release train`, body: ``, icon: null, color: null }]
    renderComposer(model)
    const menu = screen.getByTestId(`slash-menu`)
    expect(menu.getAttribute(`data-slot`)).toBe(`typeahead-menu`)
    expect(menu.parentElement!.closest(`.overflow-y-auto`)?.className ?? ``).toContain(`has-[[data-slot=typeahead-menu]]:overflow-visible`)
  })

  it(`the Issue tab: the title over the one field, Create issue, Cmd+Enter files it`, () => {
    const model = fakeModel(`issue`, {})
    model.issue.canCreate = true
    renderComposer(model)
    const title = screen.getByTestId(fixture.testIds.title) as HTMLInputElement
    expect(title.placeholder).toBe(fixture.copy.titlePlaceholder)
    fireEvent.change(title, { target: { value: `Fix the dot` } })
    expect(model.issue.setTitle).toHaveBeenCalledWith(`Fix the dot`)
    expect(screen.getByTestId(fixture.testIds.field).getAttribute(`placeholder`)).toBe(fixture.copy.descriptionPlaceholder)
    expect(screen.getByTestId(fixture.testIds.action).textContent).toBe(fixture.copy.createIssue)
    // Enter alone is a new line in a description.
    fireEvent.keyDown(screen.getByTestId(fixture.testIds.field), { key: `Enter` })
    expect(model.submit).not.toHaveBeenCalled()
    fireEvent.keyDown(screen.getByTestId(fixture.testIds.field), { key: `Enter`, metaKey: true })
    expect(model.submit).toHaveBeenCalledTimes(1)
  })

  it(`Create is disabled until the issue can be filed`, () => {
    renderComposer(fakeModel(`issue`))
    expect((screen.getByTestId(fixture.testIds.action) as HTMLButtonElement).disabled).toBe(true)
  })

  it(`the bottom row is the tab's (composerBottomRow), UNDER the box; the action cluster stays in the box`, () => {
    renderComposer(fakeModel(null))
    const row = screen.getByTestId(fixture.testIds.bottomRow)
    expect(screen.getByTestId(`fields`).textContent).toBe(`device:read account:read model:pick`)
    expect(row.contains(screen.getByTestId(`fields`))).toBe(true)
    const box = screen.getByTestId(fixture.testIds.field).closest(`[data-slot="composer"]`) as HTMLElement
    const plus = screen.getByTestId(fixture.testIds.plus)
    const action = screen.getByTestId(fixture.testIds.action)
    // plan v4: the Selects outside the box's border, after it.
    expect(box.contains(row)).toBe(false)
    expect(box.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    // `+` and send / Create pinned bottom right inside the box, never shrinking.
    expect(box.contains(plus) && box.contains(action)).toBe(true)
    expect(row.contains(plus) || row.contains(action)).toBe(false)
    const cluster = screen.getByTestId(`new-composer-actions`)
    expect(cluster.className).toContain(`shrink-0`)
    expect(cluster.className).toContain(`ml-auto`)
    // The row scrolls behind a fade, left-aligned.
    expect(row.firstElementChild!.className).toContain(`overflow-x-auto`)
    expect(row.firstElementChild!.className).toContain(`mask-image`)
  })

  it(`a tab switch cross-fades the row under the box`, () => {
    const { rerender } = renderComposer(fakeModel(null))
    const before = screen.getByTestId(fixture.testIds.bottomRow).firstElementChild
    expect(before!.className).toContain(`fade-in-0`)
    expect((before as HTMLElement).style.animationDuration).toBe(`${fixture.motion.switchMs}ms`)
    rerender(<NewComposer model={fakeModel(`issue`)} users={[]} me="u1" presentation="floating" />)
    // Keyed by the tab: a fresh row fades in.
    expect(screen.getByTestId(fixture.testIds.bottomRow).firstElementChild).not.toBe(before)
  })

  it(`has no title line, no "Implement …" line and no implement button`, () => {
    const { container } = renderComposer(fakeModel(`device:d1`, {}, `Fix #EXP-1`))
    expect(container.textContent).not.toMatch(/Start a session|Implement/)
  })

  it(`paints the issue refs and mentions in the text as chips`, () => {
    renderComposer(fakeModel(null, {}, `Compare #EXP-2696 with @danny@example.com`))
    const chips = screen.getByTestId(`new-composer-chips`).querySelectorAll(`[data-chip]`)
    expect(Array.from(chips).map((chip) => chip.textContent)).toEqual([`#EXP-2696`, `@danny@example.com`])
  })

  it(`Backspace behind a chip removes the whole chip`, () => {
    const model = fakeModel(null, {}, `See #EXP-12`)
    renderComposer(model)
    const field = screen.getByTestId(fixture.testIds.field) as HTMLTextAreaElement
    field.setSelectionRange(11, 11)
    fireEvent.keyDown(field, { key: `Backspace` })
    expect(model.launch.setText).toHaveBeenCalledWith(`See `)
  })

  it(`floating: the team filter, expand and close on the right; close never discards`, () => {
    const onClose = vi.fn()
    const model = fakeModel(`issue`)
    renderComposer(model, `floating`, { onClose })
    expect(screen.getByTestId(fixture.testIds.teamFilter).textContent).toContain(fixture.copy.allTeams)
    fireEvent.click(screen.getByTestId(fixture.testIds.expand))
    expect(model.setExpanded).toHaveBeenCalledWith(true)
    fireEvent.click(screen.getByTestId(fixture.testIds.close))
    expect(onClose).toHaveBeenCalled()
    expect(model.discard).not.toHaveBeenCalled()
  })

  it(`inline (the home page): no close, no expand; the team filter inline, no + Team row`, () => {
    renderComposer(fakeModel(`issue`), `inline`)
    expect(screen.queryByTestId(`composer-menu-team`)).toBeNull()
    expect(screen.queryByTestId(fixture.testIds.close)).toBeNull()
    expect(screen.queryByTestId(fixture.testIds.expand)).toBeNull()
    expect(screen.getByTestId(fixture.testIds.teamFilter)).toBeTruthy()
  })

  it(`full screen (phones): the team filter is the + menu's Team row (#EXP-2763), Create reads short`, () => {
    renderComposer(fakeModel(`issue`), `fullscreen`)
    expect(screen.queryByTestId(fixture.testIds.teamFilter)).toBeNull()
    expect(screen.getByTestId(`composer-menu-team`).textContent).toBe(fixture.copy.allTeams)
    expect(screen.getByTestId(`${fixture.testIds.teamFilter}-sheet`)).toBeTruthy()
    expect(screen.queryByTestId(fixture.testIds.close)).toBeNull()
    expect(screen.getByTestId(fixture.testIds.action).textContent).toBe(fixture.copy.create)
  })

  it(`sheet (a phone chat tab): no inline team filter, no close; the box does not fill the page`, () => {
    renderComposer(fakeModel(`agent:a1`), `sheet`)
    expect(screen.queryByTestId(fixture.testIds.teamFilter)).toBeNull()
    // #EXP-2782 (`teamFilterShown`): an agent tab has no team scope.
    expect(screen.queryByTestId(`composer-menu-team`)).toBeNull()
    expect(screen.queryByTestId(fixture.testIds.close)).toBeNull()
    expect(screen.queryByTestId(fixture.testIds.expand)).toBeNull()
    const root = screen.getByTestId(fixture.testIds.root)
    expect(root.getAttribute(`data-presentation`)).toBe(`sheet`)
    expect(root.className).not.toContain(`flex-1`)
    const box = screen.getByTestId(fixture.testIds.field).closest(`[data-slot="composer"]`) as HTMLElement
    expect(box.className).not.toContain(`flex-1`)
  })

  it.each([`issue`, `agent:a1`])(`#EXP-2841: expanded (%s), the box fills the dialog and the text has no cap of its own`, (tab) => {
    renderComposer(fakeModel(tab), `expanded`)
    const root = screen.getByTestId(fixture.testIds.root)
    expect(root.className).toContain(`flex-1`)
    const field = screen.getByTestId(fixture.testIds.field)
    const box = field.closest(`[data-slot="composer"]`) as HTMLElement
    expect(box.className).toContain(`flex-1`)
    expect(field.className).not.toContain(`max-h-`)
    // The row under the box stays outside it, below.
    expect(box.contains(screen.getByTestId(fixture.testIds.bottomRow))).toBe(false)
  })

  it(`collapsed (floating), the text keeps its cap`, () => {
    renderComposer(fakeModel(`issue`), `floating`)
    expect(screen.getByTestId(fixture.testIds.field).className).toContain(`max-h-[50vh]`)
  })

  it(`#EXP-2782: the Assistant's tab has no team filter (it works in every team)`, () => {
    renderComposer(fakeModel(null), `floating`)
    expect(screen.queryByTestId(fixture.testIds.teamFilter)).toBeNull()
  })

  it(`··· › Discard draft discards`, () => {
    const onDiscard = vi.fn()
    const model = fakeModel(null, {}, `keep me`)
    renderComposer(model, `floating`, { onDiscard })
    act(() => {
      fireEvent.pointerDown(screen.getByTestId(fixture.testIds.more), { button: 0, ctrlKey: false, pointerType: `mouse` })
    })
    fireEvent.click(screen.getByText(fixture.copy.discard))
    expect(model.discard).toHaveBeenCalled()
    expect(onDiscard).toHaveBeenCalled()
  })

  // Live steering off: a device tab (or an opener that asked for a device)
  // says so, quietly; the Issue and agent tabs never do.
  it(`steering off: the quiet notice on a device tab only`, () => {
    const notice = () => screen.queryByTestId(`new-composer-steering-unavailable`)
    const { unmount } = renderComposer(fakeModel(`device:d1`), `floating`, { steeringUnavailable: true })
    expect(notice()?.textContent).toBe(STEERING_UNAVAILABLE)
    unmount()
    const agent = renderComposer(fakeModel(`agent:a1`), `floating`, { steeringUnavailable: true })
    expect(notice()).toBeNull()
    agent.unmount()
    const asked = renderComposer(fakeModel(`agent:a0`, { wantsDevice: true }), `floating`, { steeringUnavailable: true })
    expect(notice()).toBeTruthy()
    asked.unmount()
    renderComposer(fakeModel(`device:d1`))
    expect(notice()).toBeNull()
  })
})
