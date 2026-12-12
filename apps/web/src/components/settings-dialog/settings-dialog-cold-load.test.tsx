import { act, render, screen } from "@testing-library/react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { SettingsDialog } from "@/components/settings-dialog/settings-dialog"
import { closeSettings, openSettings } from "@/lib/settings-dialog-state"

// #EXP-2616: a cold load of /t/<team>/settings/<page> renders the dialog
// before the teams collection syncs (teamSlug null). Once the teams arrive,
// the pane must repaint with the resolved team, not keep the first render's
// empty slug (an empty pane that never filled).

const memberships = vi.hoisted(() => ({ myTeams: [] as unknown[] }))
vi.mock(`@/hooks/use-team-data`, () => ({ useTeamMemberships: () => memberships }))
vi.mock(`@/hooks/use-team-permissions`, () => ({ useTeamPermissions: () => ({ isOwner: true, isMember: true }) }))
vi.mock(`@/hooks/use-sidebar-tree`, () => ({ useSidebarDevices: () => [] }))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `u1` } } }) }))
vi.mock(`@/hooks/use-sign-out`, () => ({ useSignOut: () => () => {} }))
vi.mock(`@/lib/runtime-config`, () => ({ getRuntimeConfig: async () => ({ isCloud: false }) }))
vi.mock(`@/components/whats-new`, () => ({ ChangelogSheet: () => null }))
vi.mock(`@/components/feedback-widget-provider`, () => ({ openFeedbackWidget: () => {} }))
vi.mock(`@/components/feedback-button`, () => ({ useFeedbackWidgetAvailable: () => false }))
vi.mock(`@/components/getting-started/getting-started-button`, () => ({
  GettingStartedDialog: () => null,
  useGettingStartedEntryVisible: () => false,
}))
vi.mock(`@/components/settings-dialog/pages`, () => ({
  SettingsPageBody: ({ page, teamSlug }: { page: string; teamSlug: string }) => <div data-testid="pane-body">{`${page}:${teamSlug}`}</div>,
}))
vi.mock(`@tanstack/react-router`, async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  useNavigate: () => () => {},
}))
vi.mock(`@exp/ui`, async (original) => ({
  ...(await original<typeof import("@exp/ui")>()),
  useIsMobile: () => false,
}))

const ACME = { id: `t1`, slug: `acme`, name: `Acme`, kind: `team` }

describe(`settings dialog cold load`, () => {
  afterEach(() => {
    act(() => closeSettings())
    memberships.myTeams = []
  })

  it.each([`agents`, `general`, `boards`])(`the %s pane repaints with the team once the teams sync`, async (page) => {
    act(() => openSettings({ page, team: `acme` }))
    const { rerender } = render(<SettingsDialog routeTeamSlug="acme" userId="u1" />)
    // Before the sync the pane has no team yet (a team-only page like
    // General is not even listed yet and shows the first personal page).
    expect((await screen.findByTestId(`pane-body`)).textContent).toMatch(/:$/)
    memberships.myTeams = [ACME]
    rerender(<SettingsDialog routeTeamSlug="acme" userId="u1" />)
    await vi.waitFor(() => expect(screen.getByTestId(`pane-body`).textContent).toBe(`${page}:acme`))
  })
})
