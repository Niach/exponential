import { act, fireEvent, render, screen } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/new-composer.json"

import type { Team } from "@/db/schema"

// EXP-1019 → #EXP-2696 (new-composer.json): the launcher's SHELL is THE New
// composer's host. The composer has its own suites; this proves what the
// host owns: it opens on a request (its seed, its tab), floats on md+, gets
// out of the way once a send / Create is done, refuses a dismissal while one
// is in flight, and a dismissal NEVER discards: a draft with content stays
// and the toast offers "Reopen" (`composerDismiss`).

const state = vi.hoisted(() => ({
  busy: false,
  hasContent: false,
  steer: { enabled: true } as { enabled: boolean } | null,
  isMobile: false,
  kind: `agent` as `issue` | `agent` | `device`,
  onDone: undefined as (() => void) | undefined,
  calls: [] as { seed: unknown; formFactor: string; me: string | null }[],
  toasts: [] as { message: string; action?: { label: string; onClick: () => void } }[],
}))

vi.mock(`@/hooks/use-steer-config`, () => ({ useSteerConfig: () => state.steer }))
vi.mock(`@/hooks/use-team-permissions`, () => ({ useTeamPermissions: () => ({ isMember: true }) }))
vi.mock(`@/hooks/use-session`, () => ({ useSession: () => ({ data: { user: { id: `u1` } } }) }))
vi.mock(`@/hooks/use-team-data`, () => ({ useTeamUsers: () => ({ users: [] }) }))
vi.mock(`@/hooks/use-steer-devices`, () => ({ useSteerDevices: () => ({ devices: [] }) }))
vi.mock(`@/hooks/use-ensure-assistant`, () => ({ useEnsureAssistant: () => undefined }))
vi.mock(`@exp/ui`, async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useIsMobile: () => state.isMobile,
  toast: (message: string, options?: { action?: { label: string; onClick: () => void } }) => {
    state.toasts.push({ message, action: options?.action })
  },
}))
vi.mock(`@/components/new-composer/use-new-composer`, () => ({
  useNewComposer: (args: { seed: unknown; formFactor: string; me: string | null; onDone?: () => void }) => {
    state.calls.push({ seed: args.seed, formFactor: args.formFactor, me: args.me })
    state.onDone = args.onDone
    return {
      busy: state.busy,
      hasContent: state.hasContent,
      expanded: false,
      launch: { teamId: `t1` },
      target: { kind: state.kind, id: null },
    }
  },
}))
// The composer is stubbed: the host's job is to mount it and route closes.
vi.mock(`@/components/new-composer/new-composer`, () => ({
  NewComposer: ({
    presentation,
    onClose,
    onDiscard,
    steeringUnavailable,
  }: {
    presentation: string
    onClose?: () => void
    onDiscard?: () => void
    steeringUnavailable?: boolean
  }) => (
    <div data-testid="new-composer" data-presentation={presentation} data-steering-off={String(Boolean(steeringUnavailable))}>
      <button type="button" onClick={onClose}>
        {fixture.copy.close}
      </button>
      <button type="button" onClick={onDiscard}>
        {fixture.copy.discard}
      </button>
    </div>
  ),
}))

import { LaunchDialogHost } from "@/components/launch-dialog/launch-dialog"
import { closeLaunchDialog, openNewComposer, requestLaunchDialog } from "@/lib/launch-dialog-store"

const team = { id: `t1`, slug: `acme`, name: `Acme` } as unknown as Team

beforeEach(() => {
  closeLaunchDialog()
  state.busy = false
  state.hasContent = false
  state.steer = { enabled: true }
  state.isMobile = false
  state.kind = `agent`
  state.onDone = undefined
  state.calls.length = 0
  state.toasts.length = 0
})

const close = () => fireEvent.click(screen.getByRole(`button`, { name: fixture.copy.close }))

describe(`LaunchDialogHost = the New composer's host`, () => {
  it(`stays shut until something asks for it`, () => {
    render(<LaunchDialogHost team={team} />)
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
    expect(state.calls.length).toBe(0)
  })

  it(`opens floating on md+, the seed handed to the composer; no "Start a session" title`, () => {
    render(<LaunchDialogHost team={team} />)
    act(() => requestLaunchDialog({ issueIds: [`i1`], deviceId: `d1` }))
    expect(screen.getByTestId(`launch-dialog`)).toBeTruthy()
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-presentation`)).toBe(`floating`)
    expect(state.calls[0]).toMatchObject({ seed: { issueIds: [`i1`], deviceId: `d1` }, formFactor: `wide`, me: `u1` })
    expect(screen.getByTestId(`launch-dialog`).textContent).not.toContain(`Start a session`)
  })

  it(`floats at the fixture's top offset and width`, () => {
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    const dialog = screen.getByTestId(`launch-dialog`)
    expect(dialog.style.top).toBe(`${fixture.presentation.topOffset}px`)
    expect(dialog.style.maxWidth).toBe(`${fixture.presentation.floatingWidth}px`)
  })

  it(`a bare open seeds nothing (the draft restores); a tab seeds`, () => {
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    expect(state.calls[0]?.seed).toBeNull()
    act(() => openNewComposer({ tab: `issue`, boardId: `b1` }))
    expect(state.calls.at(-1)?.seed).toMatchObject({ tab: `issue`, boardId: `b1` })
  })

  it(`phones: the Issue tab is a full-screen page (Back closes)`, () => {
    state.isMobile = true
    state.kind = `issue`
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer({ tab: `issue` }))
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-presentation`)).toBe(`fullscreen`)
    expect(screen.getByTestId(`launch-dialog`).getAttribute(`data-presentation`)).toBe(`fullscreen`)
    expect(state.calls[0]?.formFactor).toBe(`phone`)
    act(() => fireEvent.click(screen.getByRole(`button`, { name: `Back` })))
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
  })

  it(`phones: a chat tab is a docked sheet over the dimmed page; a tap on the page closes, keeping the draft`, () => {
    state.isMobile = true
    state.hasContent = true
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-presentation`)).toBe(`sheet`)
    expect(screen.getByTestId(`phone-composer-panel`).getAttribute(`data-presentation`)).toBe(`sheet`)
    expect(screen.queryByRole(`button`, { name: `Back` })).toBeNull()
    act(() => fireEvent.click(screen.getByTestId(`launch-dialog-scrim`)))
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
    expect(state.toasts.map((t) => t.message)).toEqual([fixture.copy.draftSaved])
  })

  it(`phones: switching to the Issue tab grows the sheet into the page`, () => {
    state.isMobile = true
    const view = render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    expect(screen.getByTestId(`phone-composer-panel`).getAttribute(`data-presentation`)).toBe(`sheet`)
    state.kind = `issue`
    view.rerender(<LaunchDialogHost team={team} />)
    expect(screen.getByTestId(`phone-composer-panel`).getAttribute(`data-presentation`)).toBe(`fullscreen`)
    expect(screen.getByTestId(`phone-composer-panel`).style.transitionDuration).toBe(`${fixture.motion.presentMs}ms`)
  })

  it(`shuts once the send is done`, () => {
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    act(() => state.onDone?.())
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
  })

  it(`close with content keeps the draft: the toast offers Reopen`, () => {
    state.hasContent = true
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    close()
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
    expect(state.toasts).toHaveLength(1)
    expect(state.toasts[0]).toMatchObject({ message: fixture.copy.draftSaved, action: { label: fixture.copy.reopen } })
    act(() => state.toasts[0]!.action!.onClick())
    expect(screen.getByTestId(`launch-dialog`)).toBeTruthy()
  })

  it(`Escape with content keeps the draft too`, () => {
    state.hasContent = true
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    fireEvent.keyDown(document.activeElement ?? document.body, { key: `Escape` })
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
    expect(state.toasts.map((toast) => toast.message)).toEqual([fixture.copy.draftSaved])
  })

  it(`close with nothing written: no toast`, () => {
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    close()
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
    expect(state.toasts).toHaveLength(0)
  })

  it(`Discard draft closes without the toast`, () => {
    state.hasContent = true
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    fireEvent.click(screen.getByRole(`button`, { name: fixture.copy.discard }))
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
    expect(state.toasts).toHaveLength(0)
  })

  it(`refuses a dismissal while a send is in flight, and closes freely after`, () => {
    const { rerender } = render(<LaunchDialogHost team={team} />)
    act(() => requestLaunchDialog({ issueIds: [`i1`] }))
    act(() => {
      state.busy = true
      rerender(<LaunchDialogHost team={team} />)
    })
    fireEvent.keyDown(document.activeElement ?? document.body, { key: `Escape` })
    close()
    expect(screen.getByTestId(`launch-dialog`)).toBeTruthy()
    act(() => {
      state.busy = false
      rerender(<LaunchDialogHost team={team} />)
    })
    close()
    expect(screen.queryByTestId(`launch-dialog`)).toBeNull()
  })

  it(`relay off: the composer is told (its device tabs say so); loading or on: not`, () => {
    const { unmount } = render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-steering-off`)).toBe(`false`)
    unmount()
    closeLaunchDialog()
    state.steer = null
    const loading = render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer())
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-steering-off`)).toBe(`false`)
    loading.unmount()
    closeLaunchDialog()
    state.steer = { enabled: false }
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer({ issueIds: [`i1`] }))
    expect(screen.getByTestId(`new-composer`).getAttribute(`data-steering-off`)).toBe(`true`)
  })

  it(`a chat's New issue and a share's seed the Issue tab`, () => {
    render(<LaunchDialogHost team={team} />)
    act(() => openNewComposer({ tab: `issue`, boardId: `b1`, chatId: `root-1` }))
    expect(state.calls.at(-1)?.seed).toMatchObject({ tab: `issue`, boardId: `b1`, chatId: `root-1` })
  })
})
