// @vitest-environment jsdom
// #EXP-2369 (cloud-device.json THE CREATE CARD + THE DEVICE PAGE): the card
// per state, the tier pick, the badges, the Usage rows, the limit Alert and
// the seam's failed-action toast.
import cloudDeviceFixture from "@exp/domain-contract/fixtures/cloud-device.json" with { type: "json" }
import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { CLOUD_DEVICE_COPY as COPY, CLOUD_SPECIMEN } from "@exp/domain-contract/cloud-device"

const calls = vi.hoisted(() => ({ failedAction: vi.fn() }))
vi.mock(`@/lib/action-error`, () => ({ failedAction: calls.failedAction }))
const {
  CloudDeviceBadges,
  CloudDeviceCard,
  CloudDeviceSetupCard,
  CloudDeviceSourceProvider,
  CloudDeviceUsage,
  CloudLimitAlert,
  LIVE_CLOUD_SOURCE,
  cloudMenuEntries,
} = await import(`./cloud-device`)

beforeEach(() => calls.failedAction.mockReset())

describe(`cloud device`, () => {
  it(`live: the seam has no data, the setup card stays hidden`, () => {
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
    await waitFor(() => expect(act).toHaveBeenCalledWith(`create`, `m`))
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
    render(<CloudLimitAlert view={CLOUD_SPECIMEN.limit!} />)
    expect(screen.getByText(`Active hours used up · resets Jan 3`)).toBeTruthy()
    expect(screen.getByText(COPY.upgrade)).toBeTruthy()
    expect(screen.getByText(COPY.ownAccount)).toBeTruthy()
  })

  it(`the menu = menuItems in order (disabled where not allowed), then settings`, () => {
    const entries = cloudMenuEntries(CLOUD_SPECIMEN.limit!, () => {}, () => {})
    const items = entries.filter((e) => e.kind === `item`) as Array<{ id: string; disabled: boolean }>
    const expected = cloudDeviceFixture.menuCases.find((c) => c.state === `suspended`)!.expected
    expect(items.slice(0, 4).map((e) => [e.id, !e.disabled])).toEqual(expected.map((m) => [m.key, m.enabled]))
    expect(items.at(-1)!.id).toBe(`settings`)
  })
})
