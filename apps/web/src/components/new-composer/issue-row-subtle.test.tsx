// #EXP-2696 (new-composer.json `bottomRow.issue`): the New composer's Issue
// row draws its values like the agent/device tabs (and desktop/iOS/Android):
// THE genUI Select `subtle` (icon + text + chevron, no border or fill, muted).
// Status and Priority ARE that Select; assignee and labels (their own
// pickers) take the same look via `SubtleTrigger`. The issue page keeps its
// bordered chips (`variant` defaults to `chips`).
import { fireEvent, render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import type { Label, User } from "@/db/schema"

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub as never
Element.prototype.scrollIntoView ??= function scrollIntoView() {}

const LABELS = [
  { id: `label-1`, teamId: `team-1`, name: `bug`, color: `#ef4444` },
  { id: `label-2`, teamId: `team-1`, name: `chore`, color: `#22c55e` },
] as unknown as Label[]

const USERS = [
  { id: `u-1`, name: `Ada Lovelace`, email: `ada@example.com`, image: null },
  { id: `u-2`, name: `Alan Turing`, email: `alan@example.com`, image: null },
] as unknown as User[]

const STATUS = { id: `s-backlog`, name: `Backlog`, category: `backlog`, builtinKey: `backlog`, icon: `status-backlog`, colorHex: null, sortOrder: 0 }

interface SelectCall {
  surfaceId: string
  props: Record<string, unknown>
  onChange: (value: string | string[]) => void
}
const selects: SelectCall[] = []

vi.mock(`@/lib/collections`, () => ({ labelCollection: {} }))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: {} }))
vi.mock(`@tanstack/react-db`, async (importOriginal) => {
  const actual = (await importOriginal()) as Record<string, unknown>
  return { ...actual, useLiveQuery: () => ({ data: LABELS }) }
})
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `u-1` } } }) }))
vi.mock(`@/hooks/use-agent-row`, () => ({ useAgentRows: () => [] }))
vi.mock(`@/hooks/use-team-statuses`, () => ({ useTeamStatusesContext: () => ({ options: [STATUS] }) }))
vi.mock(`@/components/issue-properties/status-dropdown`, () => ({
  toStatusMenuOption: (status: typeof STATUS) => ({ label: status.name, icon: () => null, color: ``, colorHex: null }),
}))
vi.mock(`@/components/genui-select`, () => ({
  GenuiSelect: (call: SelectCall) => {
    selects.push(call)
    return <span data-testid={`genui-${call.surfaceId}`} data-variant={String(call.props.triggerVariant)} />
  },
  GenuiSelectAt: ({ trigger, surfaceId }: { trigger?: React.ReactNode; surfaceId: string }) => (
    <span data-testid={`genui-at-${surfaceId}`}>{trigger}</span>
  ),
}))

const { IssuePropertiesPanel } = await import(`@/components/issue-properties-panel`)

const onStatusChange = vi.fn()
const onPriorityChange = vi.fn()
const onAssigneeChange = vi.fn()
const onToggleLabel = vi.fn()

const panel = (variant?: `chips` | `subtle`, labelIds: string[] = [], assigneeId: string | null = null) =>
  render(
    <IssuePropertiesPanel
      variant={variant}
      status={STATUS as never}
      onStatusChange={onStatusChange}
      priority={`none` as never}
      onPriorityChange={onPriorityChange}
      assigneeId={assigneeId}
      onAssigneeChange={onAssigneeChange}
      users={USERS}
      teamId="team-1"
      selectedLabelIds={labelIds}
      onToggleLabel={onToggleLabel}
      dueDate={null}
      onDueDateSelect={() => {}}
      boardColor="#fff"
      boardPrefix="APP"
      hideBoard
      hideDueDate
      creatableOnly
    />
  )

describe(`New composer Issue row (variant subtle)`, () => {
  beforeEach(() => {
    selects.length = 0
    vi.clearAllMocks()
  })

  it(`draws Status and Priority as THE Select's subtle trigger, no chips`, () => {
    const { container } = panel(`subtle`)
    expect(screen.getByTestId(`genui-issue-status-select`).dataset.variant).toBe(`subtle`)
    expect(screen.getByTestId(`genui-issue-priority-select`).dataset.variant).toBe(`subtle`)
    expect(container.querySelector(`[data-slot=pill]`)).toBeNull()
    expect(screen.queryByTestId(`genui-at-issue-status-select`)).toBeNull()
  })

  it(`still picks: a status and a priority reach the model`, () => {
    panel(`subtle`)
    selects.find((call) => call.surfaceId === `issue-status-select`)!.onChange(`s-backlog`)
    expect(onStatusChange).toHaveBeenCalledWith(STATUS)
    selects.find((call) => call.surfaceId === `issue-priority-select`)!.onChange(`high`)
    expect(onPriorityChange).toHaveBeenCalledWith(`high`)
  })

  it(`draws assignee and labels with the subtle trigger (borderless, muted, chevron)`, () => {
    panel(`subtle`)
    const assignee = screen.getByTestId(`assignee-subtle-trigger`)
    const labels = screen.getByTestId(`labels-subtle-trigger`)
    for (const trigger of [assignee, labels]) {
      expect(trigger.className).toContain(`text-muted-foreground`)
      expect(trigger.className).not.toMatch(/\bborder\b/)
      expect(trigger.querySelector(`svg:last-child`)).not.toBeNull()
    }
    expect(assignee.textContent).toBe(`Unassigned`)
    expect(labels.textContent).toBe(`Labels`)
  })

  it(`names the picked assignee and labels`, () => {
    panel(`subtle`, [`label-1`, `label-2`], `u-2`)
    expect(screen.getByTestId(`assignee-subtle-trigger`).textContent).toContain(`Alan Turing`)
    expect(screen.getByTestId(`labels-subtle-trigger`).textContent).toBe(`bug, chore`)
  })

  it(`opens the assignee and label pickers and reports their picks`, () => {
    panel(`subtle`)
    fireEvent.click(screen.getByTestId(`assignee-subtle-trigger`))
    const people = Array.from(document.querySelectorAll(`[data-slot=command-item]`))
    fireEvent.click(people.find((row) => row.textContent?.includes(`Alan Turing`))!)
    expect(onAssigneeChange).toHaveBeenCalledWith({ assigneeId: `u-2`, assigneeAgentId: null })

    fireEvent.click(screen.getByTestId(`labels-subtle-trigger`))
    const labels = Array.from(document.querySelectorAll(`[data-slot=command-item]`))
    fireEvent.click(labels.find((row) => row.textContent?.includes(`chore`))!)
    expect(onToggleLabel).toHaveBeenCalledWith(`label-2`)
  })

  it(`keeps the bordered chips elsewhere (the default variant)`, () => {
    const { container } = panel()
    // Status + Priority chips (the pickers' Popover re-slots their own pill).
    expect(container.querySelectorAll(`[data-slot=pill]`).length).toBeGreaterThanOrEqual(2)
    expect(container.textContent).toContain(`Assignee`)
    expect(container.textContent).toContain(`Label`)
    expect(screen.getByTestId(`genui-at-issue-status-select`)).toBeTruthy()
    expect(screen.queryByTestId(`assignee-subtle-trigger`)).toBeNull()
    expect(screen.queryByTestId(`labels-subtle-trigger`)).toBeNull()
  })
})
