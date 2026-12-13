// Review #27 / EXP-1293 → #EXP-2696: the Agent page's HOME column against
// composer-home.json + new-composer.json: the DAWN (FEED-100: the brand
// mark's top half) over THE New composer hosted INLINE on md+ (no close, no
// expand), no greeting, nothing beneath it, and a board-less team's Getting
// started block `composerToGettingStarted` px below it; phones host the
// composer as a docked sheet (the
// Issue tab alone full screen; no dawn). Lives under a `-` prefix so the
// route generator ignores it.
import { render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/composer-home.json"
import type { Team } from "@/db/schema"

const mocks = vi.hoisted(() => ({
  boards: [] as unknown[],
  isMobile: false,
  calls: [] as { formFactor: string; seed: unknown }[],
  kind: `agent` as string,
}))

vi.mock(`@/hooks/use-team-data`, () => ({
  useTeamBoardsWithReady: () => ({ boards: mocks.boards, boardsReady: true }),
  useTeamUsers: () => ({ users: [] }),
}))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `u1` } } }) }))
vi.mock(`@/hooks/use-ensure-assistant`, () => ({ useEnsureAssistant: () => undefined }))
vi.mock(`@/components/getting-started/getting-started-section`, () => ({
  GettingStartedSection: () => <div data-testid="getting-started" />,
}))
// The composer and its model have their own suites (new-composer/*).
vi.mock(`@/components/new-composer/use-new-composer`, () => ({
  useNewComposer: (args: { formFactor: string; seed: unknown }) => {
    mocks.calls.push({ formFactor: args.formFactor, seed: args.seed })
    return { launch: { teamId: `t1` }, target: { kind: mocks.kind } }
  },
}))
vi.mock(`@/components/new-composer/new-composer`, () => ({
  NewComposer: ({ presentation, onClose }: { presentation: string; onClose?: () => void }) => (
    <div data-testid="new-composer" data-presentation={presentation} data-closable={String(Boolean(onClose))} />
  ),
}))
vi.mock(`@exp/ui`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useIsMobile: () => mocks.isMobile,
}))

import { HomeColumn } from "@/components/home/home-column"

const team = { id: `t1`, slug: `acme`, name: `Acme` } as Team

function renderHome() {
  return render(
    <HomeColumn team={team} isMember steerEnabled devices={[]} seed={null} onSeedConsumed={() => {}} />
  )
}

beforeEach(() => {
  mocks.boards = [{ id: `b1` }]
  mocks.isMobile = false
  mocks.kind = `agent`
  mocks.calls.length = 0
})

describe(`the Agent home column (composer-home.json + new-composer.json)`, () => {
  it(`draws the dawn over the inline New composer, no greeting`, () => {
    renderHome()
    const dawn = screen.getByTestId(fixture.testIds.mark)
    expect(dawn.getAttribute(`aria-hidden`)).toBe(`true`)
    expect(screen.queryByTestId(fixture.testIds.greeting)).toBeNull()
    const composer = screen.getByTestId(`new-composer`)
    expect(composer.getAttribute(`data-presentation`)).toBe(`inline`)
    // Inline: no close (nothing to dismiss to).
    expect(composer.getAttribute(`data-closable`)).toBe(`false`)
    expect(mocks.calls[0]?.formFactor).toBe(`wide`)
    // The dawn leads the column; the composer follows it.
    expect(dawn.compareDocumentPosition(composer) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(screen.queryByTestId(`recent-runs-toggle`)).toBeNull()
  })

  it(`renders nothing beneath the composer`, () => {
    const { container } = renderHome()
    expect(container.firstElementChild!.lastElementChild).toBe(screen.getByTestId(`new-composer`))
    expect(screen.queryByTestId(`getting-started`)).toBeNull()
  })

  it(`puts Getting started composerToGettingStarted px below a board-less team's composer`, () => {
    mocks.boards = []
    const { container } = renderHome()
    const block = screen.getByTestId(`getting-started`)
    expect(container.firstElementChild!.lastElementChild).toBe(block.parentElement)
    expect(block.parentElement?.style.marginTop).toBe(`${fixture.geometry.composerToGettingStarted}px`)
  })

  it(`phones: the composer's docked sheet on a chat tab, no dawn`, () => {
    mocks.isMobile = true
    renderHome()
    expect(screen.queryByTestId(fixture.testIds.mark)).toBeNull()
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-presentation`)).toBe(`sheet`)
    expect(mocks.calls[0]?.formFactor).toBe(`phone`)
  })

  it(`phones: the Issue tab alone goes full screen`, () => {
    mocks.isMobile = true
    mocks.kind = `issue`
    renderHome()
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-presentation`)).toBe(`fullscreen`)
  })
})
