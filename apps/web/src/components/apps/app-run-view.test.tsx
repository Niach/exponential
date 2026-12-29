// #FEED-421 (fixtures/apps.json THE RUN VIEW): Back in a running app returns
// through its own `app_navigate` screens and leaves the app from the first.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { act, cleanup, render, screen, waitFor } from "@testing-library/react"
import { createMemoryHistory, createRootRoute, createRoute, createRouter, RouterProvider, useParams } from "@tanstack/react-router"
import type { ScreenRequest } from "@/lib/app-screens"

type Ask = { onScreen: (r: ScreenRequest) => void; onNavigateScreen: (shown: ScreenRequest, target: ScreenRequest) => void }
const { preview } = vi.hoisted(() => ({ preview: { current: null as unknown } }))
const ask = () => preview.current as Ask

vi.mock(`@/components/apps/app-preview`, () => ({
  AppPreview: (props: { screen: ScreenRequest | null }) => {
    preview.current = props
    return <p data-testid="shown">{props.screen?.screen ?? `first`}</p>
  },
}))
vi.mock(`@/components/apps/app-export-dialog`, () => ({ AppExportDialog: () => null }))
vi.mock(`@/hooks/use-app-access`, () => ({ useAppAccess: () => `write` }))
vi.mock(`@/lib/collections`, () => ({ appCollection: {} }))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: {} }))
vi.mock(`@exp/ui`, async (importOriginal) => ({ ...((await importOriginal()) as object), useIsMobile: () => true }))
vi.mock(`@/components/team/mobile-detail-header`, () => ({
  HeaderAction: () => null,
  MobileDetailHeader: ({ onBack }: { onBack: () => void }) => <button onClick={onBack}>Back</button>,
}))

import { AppRunView } from "./app-run-view"

const app = { id: `a1`, slug: `flats`, name: `Flats`, icon: null, color: null, publishedVersion: 1, row: { express: {} } }

function Page() {
  const { screen: shown } = useParams({ strict: false }) as { screen?: string }
  return <AppRunView app={app as never} teamId="t1" teamSlug="acme" me={null} canManage={false} requestedScreen={shown ? { screen: shown, params: {} } : null} />
}

const at = (id: string): ScreenRequest => ({ screen: id, params: {} })

async function open() {
  const root = createRootRoute()
  const team = createRoute({ getParentRoute: () => root, path: `/t/$teamSlug/team`, component: () => <p data-testid="shown">team</p> })
  const run = createRoute({ getParentRoute: () => root, path: `/t/$teamSlug/apps/$appSlug`, component: Page })
  const child = createRoute({ getParentRoute: () => run, path: `$screen` })
  const router = createRouter({
    routeTree: root.addChildren([team, run.addChildren([child])]),
    history: createMemoryHistory({ initialEntries: [`/t/acme/team`, `/t/acme/apps/flats`], initialIndex: 1 }),
  })
  render(<RouterProvider router={router as never} />)
  await shows(`first`)
  return router
}
const shows = (id: string) => waitFor(() => expect(screen.getByTestId(`shown`).textContent).toBe(id))

beforeEach(() => vi.stubGlobal(`scrollTo`, () => {}))
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

describe(`Back in a running app`, () => {
  it(`returns to the screen app_navigate came from, then leaves the app`, async () => {
    const router = await open()
    act(() => ask().onNavigateScreen(at(`watch`), at(`recordings`)))
    await shows(`recordings`)
    act(() => router.history.back())
    await shows(`first`)
    act(() => router.history.back())
    await shows(`team`)
  })

  it(`the phone header's back does the same`, async () => {
    await open()
    act(() => ask().onNavigateScreen(at(`watch`), at(`recordings`)))
    await shows(`recordings`)
    act(() => screen.getByText(`Back`).click())
    await shows(`first`)
    act(() => screen.getByText(`Back`).click())
    await shows(`team`)
  })

  it(`a tab tap swaps the screen in place; navigating to the one beneath goes back`, async () => {
    const router = await open()
    act(() => ask().onScreen(at(`list`)))
    await shows(`list`)
    act(() => ask().onNavigateScreen(at(`list`), at(`form`)))
    await shows(`form`)
    act(() => ask().onNavigateScreen(at(`form`), at(`list`)))
    await shows(`list`)
    act(() => router.history.back())
    await shows(`team`)
  })
})
