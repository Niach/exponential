import { act, fireEvent, render } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import type { Issue } from "@/db/schema"
import type { IssueGroup } from "@/lib/board-view"
import type { StatusRowOption } from "@/lib/team-statuses"
import { EAGER_ROWS, IssueList, ROW_CHUNK } from "@/components/issue-list"

// Importing the real modules opens a tRPC client.
vi.mock(`@/lib/trpc-client`, () => ({
  trpc: { issues: { update: { mutate: vi.fn(async () => ({})) } } },
}))
// The row's three dropdowns are scenery here: this test is about the row
// GRID, not the cells' own behaviour (the context menu is the layout's host,
// EXP-1074 — a row only carries its attribute).
vi.mock(`@/components/issue-properties/status-dropdown`, () => ({
  StatusDropdown: () => null,
  // The group header above the rows reaches for this one.
  statusColorClass: () => ``,
}))
vi.mock(`@/components/issue-properties/priority-dropdown`, () => ({
  PriorityDropdown: () => null,
}))
vi.mock(`@/components/issue-properties/assignee-picker`, () => ({
  AssigneePicker: () => null,
}))

const status: StatusRowOption = {
  id: `builtin:backlog`,
  name: `Backlog`,
  colorHex: `#888888`,
  category: `backlog`,
  builtinKey: `backlog`,
  sortOrder: 0,
  icon: `circle-dashed`,
}

const makeIssue = (id: string, dueDate: string | null): Issue =>
  ({
    id,
    identifier: id.toUpperCase(),
    teamId: `t1`,
    boardId: `b1`,
    title: `Do the thing`,
    status: `backlog`,
    statusId: null,
    priority: `none`,
    assigneeId: null,
    dueDate,
  }) as unknown as Issue

const groupOf = (...issues: Issue[]): IssueGroup[] => [{ issues, status }]

function renderList(groups: IssueGroup[]) {
  const { container } = render(
    <IssueList
      groups={groups}
      issueLabelMap={new Map()}
      users={[]}
      userMap={new Map()}
      onNewIssue={() => {}}
      onIssueClick={() => {}}
    />
  )
  return container.querySelector(`[data-testid="issue-list"]`) as HTMLElement
}

describe(`IssueList due-date column`, () => {
  // EXP-1023: a column nobody fills was a wide empty band to the right of the
  // label chips. The rule is per LIST, not per row.
  it(`collapses when no issue in the list has a due date`, () => {
    const list = renderList(groupOf(makeIssue(`a`, null), makeIssue(`b`, null)))
    expect(list.style.getPropertyValue(`--issue-due`)).toBe(`0px`)
  })

  it(`keeps the column as soon as one issue has a due date`, () => {
    const list = renderList(
      groupOf(makeIssue(`a`, null), makeIssue(`b`, `2026-01-01`))
    )
    // Unset — the grid template's own `4.5rem` fallback applies, so dated and
    // dateless rows keep their dates in one column.
    expect(list.style.getPropertyValue(`--issue-due`)).toBe(``)
  })

  it(`counts issues "Show more" hides, so revealing them never reflows the list`, () => {
    // 101 rows: the last one is behind the group cap and is the only one with
    // a date.
    const issues = Array.from({ length: 101 }, (_, i) =>
      makeIssue(`i${i}`, i === 100 ? `2026-01-01` : null)
    )
    const list = renderList(groupOf(...issues))
    expect(list.style.getPropertyValue(`--issue-due`)).toBe(``)
  })
})

// #PERF-26: a long board mounts its first rows with the list and every later
// chunk of rows only once it nears the scroll port; until then a box of the
// chunk's exact height holds its place.
describe(`IssueList row chunks`, () => {
  const observers: { callback: IntersectionObserverCallback; nodes: Element[] }[] = []
  afterEach(() => {
    observers.length = 0
    vi.unstubAllGlobals()
  })
  const stubObserver = () =>
    vi.stubGlobal(
      `IntersectionObserver`,
      class {
        nodes: Element[] = []
        constructor(callback: IntersectionObserverCallback) {
          observers.push({ callback, nodes: this.nodes })
        }
        observe(node: Element) {
          this.nodes.push(node)
        }
        disconnect() {}
      }
    )
  const rowCount = (list: HTMLElement) =>
    Array.from(list.querySelectorAll(`span`)).filter((span) => /^I\d+$/.test(span.textContent ?? ``)).length

  it(`mounts the first rows at once and holds the rest in sized boxes`, () => {
    stubObserver()
    const issues = Array.from({ length: 100 }, (_, i) => makeIssue(`i${i}`, null))
    const list = renderList(groupOf(...issues))
    expect(rowCount(list)).toBe(EAGER_ROWS)
    const boxes = list.querySelectorAll(`[data-testid="issue-row-chunk"]`)
    expect(boxes).toHaveLength((100 - EAGER_ROWS) / ROW_CHUNK)
    expect((boxes[0] as HTMLElement).style.height).toContain(`${ROW_CHUNK} * 2.5rem`)
  })

  it(`mounts a chunk's rows in place once it nears the scroll port`, () => {
    stubObserver()
    const issues = Array.from({ length: 100 }, (_, i) => makeIssue(`i${i}`, null))
    const list = renderList(groupOf(...issues))
    const first = observers.find((o) => o.nodes.length > 0)!
    act(() => first.callback([{ isIntersecting: true } as IntersectionObserverEntry], {} as IntersectionObserver))
    expect(rowCount(list)).toBe(EAGER_ROWS + ROW_CHUNK)
    expect(list.querySelectorAll(`[data-testid="issue-row-chunk"]`)).toHaveLength((100 - EAGER_ROWS) / ROW_CHUNK - 1)
  })

  it(`renders every row where no observer exists`, () => {
    vi.stubGlobal(`IntersectionObserver`, undefined)
    const issues = Array.from({ length: 80 }, (_, i) => makeIssue(`i${i}`, null))
    const list = renderList(groupOf(...issues))
    expect(rowCount(list)).toBe(80)
  })
})

// #EXP-2974 (issue-signal.json THE PILL).
describe(`IssueList signals`, () => {
  function renderSignals(open: (issueId: string) => boolean) {
    const onIssueClick = vi.fn()
    const { container } = render(
      <IssueList
        groups={groupOf(makeIssue(`a`, null), makeIssue(`b`, null), makeIssue(`c`, null))}
        issueLabelMap={new Map([[`a`, [{ id: `l1`, name: `Bug`, color: `#f00` } as never]]])}
        users={[]}
        userMap={new Map()}
        onNewIssue={() => {}}
        onIssueClick={onIssueClick}
        signals={{
          byIssue: {
            a: { kind: `question`, target: { kind: `card`, messageId: `m1` } },
            b: { kind: `checks`, target: { kind: `pull`, pullRequestId: `p1` } },
          },
          open,
        }}
      />
    )
    const row = (id: string) => container.querySelector(`[data-testid="issue-row-${id}"]`) as HTMLElement
    const pill = (id: string) => row(id).querySelector(`[data-testid="issue-signal"]`) as HTMLElement | null
    return { onIssueClick, row, pill }
  }

  it(`draws one pill on the rows that wait, labels kept once`, () => {
    const { row, pill } = renderSignals(() => true)
    expect(pill(`A`)?.textContent).toBe(`Question`)
    expect(pill(`B`)?.textContent).toBe(`Checks failing`)
    expect(pill(`C`)).toBeNull()
    expect(row(`A`).textContent?.match(/Bug/g)).toHaveLength(1)
  })

  it(`the pill opens its target, never the row; the title opens the issue`, () => {
    const open = vi.fn(() => true)
    const { onIssueClick, row, pill } = renderSignals(open)
    fireEvent.click(pill(`A`)!)
    expect(open).toHaveBeenCalledWith(`a`)
    expect(onIssueClick).not.toHaveBeenCalled()
    fireEvent.click(row(`A`))
    expect(onIssueClick).toHaveBeenCalledTimes(1)
  })

  it(`an ambiguous link opens the issue`, () => {
    const { onIssueClick, pill } = renderSignals(() => false)
    fireEvent.click(pill(`B`)!)
    expect(onIssueClick.mock.calls[0]![0].id).toBe(`b`)
  })
})
