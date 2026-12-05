// @vitest-environment jsdom
// #EXP-2369 (cloud-device.json THE CREATE CARD + THE DEVICE PAGE): the card
// per state, the tier pick, the badges, the Usage rows, the limit Alert and
// the seam's failed-action toast.
import cloudDeviceFixture from "@exp/domain-contract/fixtures/cloud-device.json" with { type: "json" }
import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { CLOUD_DEVICE_COPY as COPY, CLOUD_SPECIMEN } from "@exp/domain-contract/cloud-device"
import { WEEKLY_USAGE } from "@exp/domain-contract/weekly-usage"

const calls = vi.hoisted(() => ({ failedAction: vi.fn() }))
vi.mock(`@/lib/action-error`, () => ({ failedAction: calls.failedAction, SKIP_ERROR_TOAST: {} }))
vi.mock(`@/lib/collections`, () => ({
  cloudDeviceCollection: {},
  deviceCollection: {},
  sessionCollection: {},
  repositoryCollection: {},
  teamCollection: {},
}))
const nav = vi.hoisted(() => ({ navigate: vi.fn() }))
vi.mock(`@tanstack/react-router`, () => ({ useNavigate: () => nav.navigate, useParams: () => ({}) }))
vi.mock(`@/lib/trpc-client`, () => ({ trpc: {} }))
vi.mock(`@/components/session-account-switch`, () => ({
  SessionAccountSwitchButton: ({ label }: { label: string }) => <button data-action="ownAccount">{label}</button>,
}))
const {
  CloudCardHostProvider,
  CloudDeviceBadges,
  CloudDeviceCard,
  CloudDeviceSetupCard,
  CloudDeviceSourceProvider,
  CloudDeviceUsage,
  CloudLimitAlert,
  LIVE_CLOUD_SOURCE,
  cloudMenuEntries,
  cloudViewFromRow,
  useSessionLimitAlert,
  useDevicePresence,
  CloudPresenceBadge,
} = await import(`./cloud-device`)

beforeEach(() => calls.failedAction.mockReset())

describe(`cloud device`, () => {
  it(`no plan and no device: the setup card stays hidden`, () => {
    const { container } = render(<CloudDeviceSetupCard />)
    expect(container.innerHTML).toBe(``)
  })

  it(`create: S then M, S ticked, a pick moves the tick and creates that tier`, async () => {
    const act = vi.fn().mockResolvedValue(undefined)
    render(
      <CloudDeviceSourceProvider source={{ ...LIVE_CLOUD_SOURCE, enabled: true, act }}>
        <CloudDeviceSetupCard />
      </CloudDeviceSourceProvider>
    )
    const radios = screen.getAllByRole(`radio`)
    expect(radios.map((r) => r.textContent)).toEqual([`S1 vCPU · 2 GB · 10 GB`, `M2 vCPU · 4 GB · 25 GB`])
    expect(radios[0]!.getAttribute(`aria-checked`)).toBe(`true`)
    fireEvent.click(radios[1]!)
    expect(screen.getAllByRole(`radio`)[1]!.getAttribute(`aria-checked`)).toBe(`true`)
    fireEvent.click(screen.getByText(COPY.create))
    await waitFor(() => expect(act).toHaveBeenCalledWith(`create`, `m`, null))
  })

  it(`live with a plan: its tier is ticked and fixed, Create runs on it`, async () => {
    const act = vi.fn().mockResolvedValue(undefined)
    render(
      <CloudDeviceSourceProvider source={{ ...LIVE_CLOUD_SOURCE, enabled: true, plan: `m`, act }}>
        <CloudDeviceSetupCard />
      </CloudDeviceSourceProvider>
    )
    const radios = screen.getAllByRole(`radio`)
    expect(radios.map((r) => r.getAttribute(`aria-checked`))).toEqual([`false`, `true`])
    fireEvent.click(radios[0]!)
    expect(screen.getAllByRole(`radio`)[1]!.getAttribute(`aria-checked`)).toBe(`true`)
    fireEvent.click(screen.getByText(COPY.create))
    await waitFor(() => expect(act).toHaveBeenCalledWith(`create`, `m`, null))
  })

  it(`#EXP-2372: the create names the host's team as the starter team`, async () => {
    const act = vi.fn().mockResolvedValue(undefined)
    render(
      <CloudCardHostProvider host={{ teamId: `team-1` }}>
        <CloudDeviceSourceProvider source={{ ...LIVE_CLOUD_SOURCE, enabled: true, act }}>
          <CloudDeviceSetupCard />
        </CloudDeviceSourceProvider>
      </CloudCardHostProvider>
    )
    fireEvent.click(screen.getByText(COPY.create))
    await waitFor(() => expect(act).toHaveBeenCalledWith(`create`, `s`, `team-1`))
  })

  it(`#EXP-2372: a running device on a step shows the progress`, () => {
    render(<CloudDeviceCard view={CLOUD_SPECIMEN.cloning} />)
    const steps = screen.getByTestId(`cloud-device-progress`).querySelectorAll(`[data-step]`)
    expect([...steps].map((s) => s.getAttribute(`data-status`))).toEqual([`done`, `done`, `done`, `running`])
  })

  it(`#EXP-2372: ready with the starter repository = the first prompt, which opens the composer after the wizard's stamp`, async () => {
    const order: string[] = []
    nav.navigate.mockImplementation(() => order.push(`navigate`))
    const starter = { repositoryId: `r-hello`, teamId: `team-1`, remote: `exp://acme/hello`, machineId: `m-cloud` }
    render(
      <CloudCardHostProvider
        host={{
          teamId: `team-1`,
          beforeFirstPrompt: async () => {
            order.push(`complete`)
          },
        }}
      >
        <CloudDeviceSourceProvider source={{ ...LIVE_CLOUD_SOURCE, enabled: true, mine: CLOUD_SPECIMEN.firstPrompt, starter }}>
          <CloudDeviceSetupCard />
        </CloudDeviceSourceProvider>
      </CloudCardHostProvider>
    )
    expect(screen.getByTestId(`cloud-device-starter`).textContent).toBe(`exp://acme/hello`)
    fireEvent.click(screen.getByText(COPY.firstPrompt))
    await waitFor(() =>
      expect(nav.navigate).toHaveBeenCalledWith({
        to: `/home`,
        search: { team: `team-1`, repo: `r-hello`, device: `m-cloud` },
      })
    )
    expect(order).toEqual([`complete`, `navigate`])
  })

  it(`#EXP-2372: once a session ran (no starter offered) a ready device shows no card`, () => {
    const { container } = render(
      <CloudDeviceSourceProvider source={{ ...LIVE_CLOUD_SOURCE, enabled: true, mine: CLOUD_SPECIMEN.firstPrompt }}>
        <CloudDeviceSetupCard />
      </CloudDeviceSourceProvider>
    )
    expect(container.innerHTML).toBe(``)
  })

  it(`a synced row maps to THE view (period end from period_start)`, () => {
    const view = cloudViewFromRow(
      {
        tier: `s`,
        state: `running`,
        queued: false,
        step: null,
        activeSeconds: 9000,
        diskBytes: 3_200_000_000,
        periodStart: new Date(`2026-01-31T10:00:00Z`),
      } as never,
      2
    )
    expect(view).toEqual({
      tier: `s`,
      state: `running`,
      queued: false,
      step: null,
      activeSeconds: 9000,
      diskBytes: 3_200_000_000,
      busySessions: 2,
      periodEnd: `2026-02-28T10:00:00Z`,
    })
  })

  it(`a failed create is THE failed-action toast`, async () => {
    render(
      <CloudDeviceSourceProvider source={{ ...LIVE_CLOUD_SOURCE, enabled: true }}>
        <CloudDeviceSetupCard />
      </CloudDeviceSourceProvider>
    )
    fireEvent.click(screen.getByText(COPY.create))
    await waitFor(() => expect(calls.failedAction).toHaveBeenCalled())
    expect(calls.failedAction.mock.calls[0]![0]).toBe(`create`)
  })

  it(`progress: the four steps with their marks, Queued as the detail`, () => {
    render(<CloudDeviceCard view={CLOUD_SPECIMEN.queued} />)
    const lines = document.querySelectorAll(`[data-step]`)
    expect([...lines].map((l) => l.getAttribute(`data-status`))).toEqual([`running`, `pending`, `pending`, `pending`])
    expect(screen.getByText(COPY.queued)).toBeTruthy()
  })

  it(`running: no card (it is one of the devices)`, () => {
    const { container } = render(<CloudDeviceCard view={CLOUD_SPECIMEN.page} />)
    expect(container.innerHTML).toBe(``)
  })

  it(`badges, Usage rows and no Alert with hours left`, () => {
    const view = CLOUD_SPECIMEN.page!
    render(
      <>
        <CloudDeviceBadges view={view} />
        <CloudLimitAlert view={view} />
        <CloudDeviceUsage view={view} />
      </>
    )
    expect(screen.getByTestId(`cloud-device-tier`).textContent).toBe(`S`)
    expect(screen.getByTestId(`cloud-device-state`).textContent).toBe(`Running`)
    expect(screen.queryByTestId(`cloud-device-limit`)).toBeNull()
    expect(screen.getByText(`12 of 60 h`)).toBeTruthy()
    expect(screen.getByText(`3.1 of 10 GB`)).toBeTruthy()
    expect(screen.getByText(`1 of 1`)).toBeTruthy()
  })

  it(`hours used up: the Alert with Upgrade to M + Use own account`, () => {
    const own = vi.fn()
    render(<CloudLimitAlert view={CLOUD_SPECIMEN.limit!} onOwnAccount={own} />)
    expect(screen.getByText(`Active hours used up · resets Jan 3`)).toBeTruthy()
    expect(screen.getByText(COPY.upgrade)).toBeTruthy()
    // As the weekly bar: Upgrade = the pricing page, Use own account = the
    // device's add-account flow; never the failed-action toast.
    expect(screen.getByText(COPY.upgrade).closest(`a`)?.getAttribute(`href`)).toBe(WEEKLY_USAGE.upgradeUrl)
    fireEvent.click(screen.getByText(COPY.ownAccount))
    expect(own).toHaveBeenCalled()
    expect(calls.failedAction).not.toHaveBeenCalled()
  })

  it(`the menu = menuItems in order (disabled where not allowed), then settings`, () => {
    const entries = cloudMenuEntries(CLOUD_SPECIMEN.limit!, () => {}, () => {})
    const items = entries.filter((e) => e.kind === `item`) as Array<{ id: string; disabled: boolean }>
    const expected = cloudDeviceFixture.menuCases.find((c) => c.state === `suspended`)!.expected
    expect(items.slice(0, 4).map((e) => [e.id, !e.disabled])).toEqual(expected.map((m) => [m.key, m.enabled]))
    expect(items.at(-1)!.id).toBe(`settings`)
  })

  // sessionAlertCases at the composer: the cloud Alert wins THE Dock slot.
  function SessionSlot({ deviceId, weekly }: { deviceId: string; weekly: boolean }) {
    const limit = useSessionLimitAlert(
      { id: `s-1`, deviceId } as never,
      weekly ? <div data-testid="weekly-alert" /> : null
    )
    return (
      <div data-send-disabled={limit.sendDisabled}>
        {limit.node}
      </div>
    )
  }
  const sessionSource = (view: unknown) => ({ ...LIVE_CLOUD_SOURCE, machine: (id: string) => (id === `cloud-1` ? (view as never) : null) })

  it(`a session on a cloud device with its hours used up: the cloud Alert over the weekly one, Send disabled`, () => {
    const { container } = render(
      <CloudDeviceSourceProvider source={sessionSource(CLOUD_SPECIMEN.limit)}>
        <SessionSlot deviceId="cloud-1" weekly />
      </CloudDeviceSourceProvider>
    )
    expect(screen.getByTestId(`cloud-device-limit`).textContent).toContain(`Active hours used up · resets Jan 3`)
    expect(screen.queryByTestId(`weekly-alert`)).toBeNull()
    expect([...container.querySelectorAll(`[data-action]`)].map((b) => b.textContent)).toEqual([COPY.upgrade, COPY.ownAccount])
    expect(container.firstElementChild?.getAttribute(`data-send-disabled`)).toBe(`true`)
  })

  it(`hours left or another device: the weekly Alert keeps its slot`, () => {
    render(
      <CloudDeviceSourceProvider source={sessionSource(CLOUD_SPECIMEN.page)}>
        <SessionSlot deviceId="cloud-1" weekly />
        <SessionSlot deviceId="mac" weekly={false} />
      </CloudDeviceSourceProvider>
    )
    expect(screen.queryByTestId(`cloud-device-limit`)).toBeNull()
    expect(screen.getAllByTestId(`weekly-alert`)).toHaveLength(1)
  })

  it(`presence: a suspended cloud device says Suspended, never online`, () => {
    function Presence() {
      const presence = useDevicePresence()(`cloud-1`, true)
      return presence.badge ? <CloudPresenceBadge badge={presence.badge} /> : <span>online</span>
    }
    render(
      <CloudDeviceSourceProvider source={sessionSource(CLOUD_SPECIMEN.limit)}>
        <Presence />
      </CloudDeviceSourceProvider>
    )
    expect(screen.getByTestId(`cloud-device-presence`).textContent).toBe(`Suspended`)
  })
})
