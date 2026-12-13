import { fireEvent, render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/chats.json"
import type { Board } from "@/db/schema"

// #EXP-2109 (chats.json `shell.dock`): the docked bar over every member team.

const h = vi.hoisted(() => ({
  pathname: `/chats`,
  params: {} as Record<string, string>,
  navigate: vi.fn(),
  openNewComposer: vi.fn(),
  scope: undefined as readonly string[] | undefined,
  chats: { count: 0, tone: `muted` } as { count: number; tone: `attention` | `muted` },
  assistant: { count: 0, tone: `muted` } as { count: number; tone: `attention` | `muted` },
  boards: [] as unknown[],
  last: null as { teamSlug: string; boardSlug?: string } | null,
  bulk: false,
}))

vi.mock(`@tanstack/react-router`, () => ({
  Link: ({ children, to, ...props }: { children?: unknown; to?: string } & Record<string, unknown>) => (
    <a href={to} {...(props as Record<string, never>)}>
      {children as never}
    </a>
  ),
  useParams: () => h.params,
  useSearch: () => ({}),
  useNavigate: () => h.navigate,
  useRouterState: ({ select }: { select: (s: unknown) => unknown }) => select({ location: { pathname: h.pathname } }),
}))
vi.mock(`@/lib/collections`, () => ({ sidebarLayoutCollection: { preload: () => Promise.resolve() }, issueCollection: {}, sessionCollection: {} }))
vi.mock(`@/lib/launch-dialog-store`, () => ({ openNewComposer: h.openNewComposer }))
vi.mock(`@/lib/last-visited`, () => ({ readLastVisited: () => h.last }))
vi.mock(`@/hooks/use-chrome-height-var`, () => ({ useChromeHeightVar: () => () => {} }))
vi.mock(`@/hooks/use-mobile-chrome`, () => ({ useMobileChrome: () => ({ bulkBarPresent: h.bulk }) }))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `u-1` } } }) }))
vi.mock(`@/hooks/use-nav-counts`, () => ({
  useChatsBadge: (teamIds: readonly string[]) => {
    h.scope = teamIds
    return h.chats
  },
}))
vi.mock(`@/hooks/use-sidebar-assistant`, () => ({ useSidebarAssistant: () => ({ badge: h.assistant }) }))
vi.mock(`@/components/home/use-member-teams`, () => ({
  useMemberTeams: () => ({
    teams: [
      { id: `t1`, slug: `acme` },
      { id: `t2`, slug: `globex` },
    ],
    teamIds: [`t1`, `t2`],
  }),
}))
vi.mock(`@/hooks/use-team-data`, () => ({ useBoardsForTeams: () => ({ boards: h.boards, boardsReady: true }) }))

import { MobileTabBar, moreMenuRows } from "@/components/team/mobile-tab-bar"

const web = { id: `b1`, slug: `web`, teamId: `t1` } as Board
const ios = { id: `b2`, slug: `ios`, teamId: `t2` } as Board
const IDS = fixture.testIds

beforeEach(() => {
  Object.assign(h, { pathname: `/chats`, params: {}, scope: undefined, chats: { count: 0, tone: `muted` }, boards: [web, ios], last: null, bulk: false })
  h.navigate.mockReset()
  h.openNewComposer.mockReset()
})

describe(`MobileTabBar`, () => {
  it(`draws the five cells in order and links four of them`, () => {
    render(<MobileTabBar />)
    const cells = [...document.querySelectorAll(`[data-slot=phone-dock-tab]`)]
    expect(cells.map((cell) => cell.getAttribute(`aria-label`))).toEqual(
      fixture.shell.tabs.map((tab) => fixture.copy.tabs[tab as keyof typeof fixture.copy.tabs])
    )
    expect(cells.map((cell) => cell.getAttribute(`href`))).toEqual([`/chats`, `/teams`, `/assistant`, null, null])
  })

  it.each([
    [`/chats`, IDS.tabChats],
    [`/t/acme/boards/web`, IDS.tabTeams],
    [`/t/acme/settings/general`, IDS.tabTeams],
    [`/assistant`, IDS.tabAssistant],
    [`/devices`, IDS.tabMore],
    [`/settings`, IDS.tabMore],
  ])(`%s lights %s`, (pathname, testId) => {
    h.pathname = pathname
    render(<MobileTabBar />)
    const lit = [...document.querySelectorAll(`[aria-current=page]`)].map((cell) => cell.getAttribute(`data-testid`))
    expect(lit).toEqual([testId])
  })

  it(`#EXP-2171: More lists Devices and Settings (CI waits for its page)`, () => {
    expect(moreMenuRows().map((row) => [row.id, row.href])).toEqual([
      [`devices`, `/devices`],
      [`settings`, `/settings`],
    ])
  })

  it(`hides on a detail and under a selection`, () => {
    h.pathname = `/t/acme/sessions/s-1`
    const { container, unmount } = render(<MobileTabBar />)
    expect(container.firstChild).toBeNull()
    unmount()
    h.pathname = `/chats`
    h.bulk = true
    expect(render(<MobileTabBar />).container.firstChild).toBeNull()
  })

  it(`badges Chats over every team`, () => {
    h.chats = { count: 3, tone: `muted` }
    render(<MobileTabBar />)
    expect(h.scope).toEqual([`t1`, `t2`])
    expect(screen.getByTestId(IDS.tabChats).textContent).toContain(`3`)
  })

  it(`badges the Assistant's disc, never Teams (nav-badges.json teams-tab, #EXP-2666)`, () => {
    h.assistant = { count: 2, tone: `muted` }
    render(<MobileTabBar />)
    expect(screen.getByTestId(IDS.tabAssistant).textContent).toBe(`2`)
    expect(screen.getByTestId(IDS.tabTeams).querySelector(`[data-slot=phone-dock-badge]`)).toBeNull()
    expect(screen.getByTestId(IDS.tabTeams).textContent).not.toMatch(/\d/)
  })

  it(`New opens the popup: Chat opens the composer, Issue THE New composer on its Issue tab (#EXP-2696)`, () => {
    h.last = { teamSlug: `globex`, boardSlug: `ios` }
    h.boards = [web, ios]
    render(<MobileTabBar />)
    expect(screen.queryByTestId(IDS.newMenu)).toBeNull()
    fireEvent.click(screen.getByTestId(IDS.tabNew))
    fireEvent.click(screen.getAllByTestId(IDS.newMenuRow)[1]!)
    expect(h.navigate).toHaveBeenLastCalledWith({ to: `/home` })
    fireEvent.click(screen.getByTestId(IDS.tabNew))
    fireEvent.click(screen.getAllByTestId(IDS.newMenuRow)[0]!)
    // No board on screen: no board seed, the composer resolves.
    expect(h.openNewComposer).toHaveBeenLastCalledWith({ tab: `issue` })
  })

  it(`Issue from a board page seeds that board`, () => {
    h.params = { teamSlug: `globex`, boardSlug: `ios` }
    h.pathname = `/t/globex/boards/ios`
    h.boards = [web, ios]
    render(<MobileTabBar />)
    fireEvent.click(screen.getByTestId(IDS.tabNew))
    fireEvent.click(screen.getAllByTestId(IDS.newMenuRow)[0]!)
    expect(h.openNewComposer).toHaveBeenLastCalledWith({ tab: `issue`, boardId: `b2` })
    expect(h.navigate).not.toHaveBeenCalled()
  })

  it(`dims Issue while the viewer has no board`, () => {
    h.boards = []
    render(<MobileTabBar />)
    fireEvent.click(screen.getByTestId(IDS.tabNew))
    expect((screen.getAllByTestId(IDS.newMenuRow)[0] as HTMLButtonElement).disabled).toBe(true)
  })
})
