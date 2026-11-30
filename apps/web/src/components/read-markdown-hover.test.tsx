import { act, render } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { FeedText } from "@/components/feed-text"
import { identifierOfIssueHref } from "@/components/issue-editor/issue-ref-hover-layer"

// #EXP-2246: a `#IDENT` chip of READ-ONLY Markdown (a chat message, a
// comment, a plan) opens the issue preview on hover, as the editor's pills
// do (EXP-760). #VAPP-258 moved the read-only text to genUI's Markdown and
// left the hover behind on the editor: this file is the lock for the text.

const mobile = vi.hoisted(() => ({ value: false }))
vi.mock(`@exp/ui`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useIsMobile: () => mobile.value,
}))

const liveRows = vi.hoisted(() => ({ byTable: {} as Record<string, unknown[]> }))
vi.mock(`@tanstack/react-db`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useLiveQuery: (build: (query: unknown) => unknown) => {
    let table: string | null = null
    const query = {
      from(source: Record<string, unknown>) {
        table = Object.keys(source)[0] ?? null
        return { where: () => ({}) }
      },
    }
    // `undefined` is the skipped query.
    if (build(query) === undefined) return { data: [] }
    return { data: table ? (liveRows.byTable[table] ?? []) : [] }
  },
}))
vi.mock(`@/lib/collections`, () => {
  const rows = { get: () => undefined, has: () => false, toArray: [] }
  return {
    issueCollection: rows,
    issueLabelCollection: rows,
    labelCollection: rows,
    userCollection: rows,
    agentCollection: rows,
    attachmentCollection: rows,
    boardCollection: rows,
    sessionCollection: rows,
    teamCollection: rows,
  }
})
vi.mock(`@/hooks/use-agent-row`, () => ({ useAgentRow: () => ({ agent: null }) }))
vi.mock(`@/hooks/use-app-link-click`, () => ({ useAppLinkClick: () => () => {} }))
vi.mock(`@/components/mention-provider`, () => ({ useMentions: () => null }))

const issues: Record<string, { id: string; identifier: string; title: string; statusIcon: string; statusColor: string }> = {
  "EXP-7": { id: `i7`, identifier: `EXP-7`, title: `Fix login`, statusIcon: `status-todo`, statusColor: `#888` },
}
const refs = { resolve: (id: string) => (issues[id.toUpperCase()] as never) ?? null }
vi.mock(`@/components/issue-ref-provider`, () => ({ useIssueRefs: () => refs }))

function previewCard(): Element | null {
  return document.body.querySelector(`[data-slot="popover-content"]`)
}

/** A real pointer boundary event: the layer listens for `pointerover` /
 *  `pointerout` and reads `pointerType` (a touch never opens a preview). */
function pointer(type: `pointerover` | `pointerout`, target: Element, pointerType = `mouse`) {
  const event = new MouseEvent(type, { bubbles: true })
  Object.defineProperty(event, `pointerType`, { value: pointerType })
  act(() => {
    target.dispatchEvent(event)
  })
}

describe(`read-only Markdown: the #IDENT chip's hover preview`, () => {
  beforeEach(() => {
    vi.useFakeTimers()
    mobile.value = false
    window.history.pushState({}, ``, `/t/acme/inbox`)
    liveRows.byTable = {
      issues: [{ id: `i7`, identifier: `EXP-7`, title: `Fix login`, status: `in_progress`, statusId: null, priority: `high`, assigneeId: null }],
    }
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it(`opens the issue preview after the dwell, and closes it when the pointer leaves`, () => {
    const { container } = render(<FeedText text="landed #EXP-7 today" ariaLabel="message" />)
    const chip = container.querySelector(`a[data-chip="issue"]`)!
    expect(chip).toBeTruthy()
    expect(previewCard()).toBeNull()

    // The ident span inside the chip: the hover is delegated from the root.
    pointer(`pointerover`, chip.querySelector(`.xui-Markdown-chipIdent`)!)
    act(() => {
      vi.advanceTimersByTime(300)
    })
    expect(previewCard()).toBeNull()
    act(() => {
      vi.advanceTimersByTime(200)
    })
    const card = previewCard()
    expect(card).not.toBeNull()
    expect(card!.textContent).toContain(`EXP-7`)
    expect(card!.textContent).toContain(`Fix login`)
    // The priority pill: THE issue preview card, not a tooltip.
    expect(card!.textContent).toContain(`High`)

    pointer(`pointerout`, chip)
    act(() => {
      vi.advanceTimersByTime(150)
    })
    expect(previewCard()).toBeNull()
  })

  it(`a pointer that only crosses the chip opens nothing`, () => {
    const { container } = render(<FeedText text="landed #EXP-7 today" ariaLabel="message" />)
    const chip = container.querySelector(`a[data-chip="issue"]`)!
    pointer(`pointerover`, chip)
    act(() => {
      vi.advanceTimersByTime(200)
    })
    pointer(`pointerout`, chip)
    act(() => {
      vi.advanceTimersByTime(600)
    })
    expect(previewCard()).toBeNull()
  })

  it(`a touch, and a phone, open nothing (the chip is a link there)`, () => {
    const first = render(<FeedText text="landed #EXP-7 today" ariaLabel="message" />)
    pointer(`pointerover`, first.container.querySelector(`a[data-chip="issue"]`)!, `touch`)
    act(() => {
      vi.advanceTimersByTime(600)
    })
    expect(previewCard()).toBeNull()
    first.unmount()

    mobile.value = true
    const phone = render(<FeedText text="landed #EXP-7 today" ariaLabel="message" />)
    pointer(`pointerover`, phone.container.querySelector(`a[data-chip="issue"]`)!)
    act(() => {
      vi.advanceTimersByTime(600)
    })
    expect(previewCard()).toBeNull()
  })

  it(`reads the identifier a chip link opens`, () => {
    expect(identifierOfIssueHref(`https://app.dev/t/acme/issues/EXP-7`)).toBe(`EXP-7`)
    expect(identifierOfIssueHref(`/t/acme/issues/EXP-7?x=1#y`)).toBe(`EXP-7`)
    expect(identifierOfIssueHref(`~/issues/APP-12`)).toBe(`APP-12`)
    expect(identifierOfIssueHref(`https://app.dev/t/acme/boards/web`)).toBeNull()
    expect(identifierOfIssueHref(null)).toBeNull()
  })
})
