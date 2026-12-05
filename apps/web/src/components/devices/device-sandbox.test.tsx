// @vitest-environment jsdom
// #EXP-2231 (device-sandbox.json UI ×4): THE badge, the off confirm, the
// first-share confirm and the allowed hosts' validation.
import deviceSandboxFixture from "@exp/domain-contract/fixtures/device-sandbox.json" with { type: "json" }
import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { DEVICE_SANDBOX, DEVICE_SANDBOX_COPY, SANDBOX_DOCTOR_KEY } from "@exp/domain-contract/device-sandbox"

const calls = vi.hoisted(() => ({ setSandbox: vi.fn(), setSandboxHosts: vi.fn(), awaitTxId: vi.fn() }))
vi.mock(`@/lib/trpc-client`, () => ({
  trpc: { devices: { setSandbox: { mutate: calls.setSandbox }, setSandboxHosts: { mutate: calls.setSandboxHosts } } },
}))
vi.mock(`@/lib/collections`, () => ({ deviceCollection: { utils: { awaitTxId: calls.awaitTxId } } }))
const {
  DEVICE_SANDBOX_TEST_IDS: IDS,
  DeviceSandboxBadge,
  DeviceSandboxGroup,
  DeviceSandboxSection,
  deviceSandboxBadge,
  SandboxSessionChip,
  SandboxShareConfirm,
  sandboxHostsFrom,
  shareNeedsSandboxConfirm,
} = await import(`./device-sandbox`)

/** A catalog Badge's text (the surface's own stylesheet aside). */
const badgeText = (el: Element | null) => {
  const copy = el?.cloneNode(true) as Element | undefined
  for (const style of copy?.querySelectorAll(`style`) ?? []) style.remove()
  return copy?.textContent ?? null
}

const doctor = (state: string | null) => ({ checkedAt: ``, items: state ? [{ key: SANDBOX_DOCTOR_KEY, group: `storage`, state }] : [] })

beforeEach(() => {
  for (const call of Object.values(calls)) call.mockReset().mockResolvedValue({ ok: true, txid: 7 })
})

describe(`badgeCases`, () => {
  for (const c of deviceSandboxFixture.badgeCases) {
    it(c.name, () => {
      const device = {
        sharedTeamIds: c.shared ? [`t1`] : [],
        sandbox: c.sandbox,
        platform: `linux`,
        doctor: doctor(c.available ? `ok` : `missing`),
      }
      expect(deviceSandboxBadge(device)?.badge ?? null).toBe(c.expected)
      const { container, unmount } = render(<DeviceSandboxBadge device={device} />)
      const badge = container.querySelector(`[data-testid="${IDS.badge}"]`)
      if (c.expected === null) expect(badge).toBeNull()
      else {
        // #EXP-2426: THE catalog Badge, outline, the icon by tone.
        expect(badgeText(badge)).toBe(DEVICE_SANDBOX_COPY.badge[c.expected as keyof typeof DEVICE_SANDBOX_COPY.badge])
        expect(badge?.getAttribute(`data-tone`)).toBe(c.tone)
        expect(badge?.querySelector(`[data-icon="${c.tone === `warning` ? `ui-warning` : `shield-check`}"]`)).not.toBeNull()
      }
      unmount()
    })
  }
  it(`a teammate's device is shared by definition`, () => {
    expect(deviceSandboxBadge({ owner: { id: `u`, name: `Jonas` }, sandbox: true, platform: `linux`, doctor: doctor(`ok`) })?.badge).toBe(`sandboxed`)
  })
  for (const c of deviceSandboxFixture.availableCases) {
    it(`available: ${c.name}`, () => {
      const badge = deviceSandboxBadge({ sharedTeamIds: [`t1`], sandbox: true, platform: c.platform, doctor: doctor(c.doctor) })
      expect(badge?.badge).toBe(c.expected ? `sandboxed` : `unavailable`)
    })
  }
})

describe(`the off confirm`, () => {
  const section = (sandbox: boolean, owner = true, teamOwner = false) =>
    render(
      <DeviceSandboxSection
        deviceId="srv"
        device={{ sharedTeamIds: [`t1`], sandbox, sandboxHosts: [], platform: `linux`, doctor: doctor(`ok`) }}
        owner={owner}
        teamOwner={teamOwner}
      />
    )

  it(`turning it off asks first, then sends and waits for the txid`, async () => {
    section(true)
    fireEvent.click(screen.getByRole(`switch`))
    expect(calls.setSandbox).not.toHaveBeenCalled()
    expect(await screen.findByText(DEVICE_SANDBOX_COPY.offTitle)).toBeTruthy()
    expect(screen.getByText(DEVICE_SANDBOX_COPY.offBody)).toBeTruthy()
    fireEvent.click(screen.getByTestId(IDS.offConfirm))
    await waitFor(() => expect(calls.setSandbox).toHaveBeenCalledWith({ deviceId: `srv`, sandbox: false }, expect.anything()))
    await waitFor(() => expect(calls.awaitTxId).toHaveBeenCalledWith(7))
  })

  it(`turning it on is one press`, async () => {
    section(false)
    fireEvent.click(screen.getByRole(`switch`))
    await waitFor(() => expect(calls.setSandbox).toHaveBeenCalledWith({ deviceId: `srv`, sandbox: true }, expect.anything()))
    expect(screen.queryByText(DEVICE_SANDBOX_COPY.offTitle)).toBeNull()
  })

  it(`only the owner's switch is enabled; a team owner's only while off`, () => {
    const off = section(false, false, true)
    expect((screen.getByRole(`switch`) as HTMLButtonElement).disabled).toBe(false)
    off.unmount()
    const on = section(true, false, true)
    expect((screen.getByRole(`switch`) as HTMLButtonElement).disabled).toBe(true)
    on.unmount()
    section(false, false, false)
    expect((screen.getByRole(`switch`) as HTMLButtonElement).disabled).toBe(true)
  })

  it(`a team owner's on names their row`, async () => {
    render(
      <DeviceSandboxSection
        deviceId="srv"
        rowId="r1"
        device={{ owner: { id: `u`, name: `Jonas` }, sandbox: false, platform: `linux`, doctor: doctor(`ok`) }}
        owner={false}
        teamOwner
      />
    )
    fireEvent.click(screen.getByRole(`switch`))
    await waitFor(() => expect(calls.setSandbox).toHaveBeenCalledWith({ deviceId: `srv`, sandbox: true, id: `r1` }, expect.anything()))
  })

  it(`no subtitle; the switch alone says on or off`, () => {
    section(true)
    const row = screen.getByRole(`switch`).closest(`label`)!
    expect(row.textContent).toBe(DEVICE_SANDBOX_COPY.toggle)
  })
})

describe(`the first-share confirm`, () => {
  it(`asks only for the first share while the sandbox is off`, () => {
    expect(shareNeedsSandboxConfirm({ sharedTeamIds: [], sandbox: false }, true)).toBe(true)
    expect(shareNeedsSandboxConfirm({ sharedTeamIds: [`t1`], sandbox: false }, true)).toBe(false)
    expect(shareNeedsSandboxConfirm({ sharedTeamIds: [], sandbox: true }, true)).toBe(false)
    expect(shareNeedsSandboxConfirm({ sharedTeamIds: [`t1`], sandbox: false }, false)).toBe(false)
  })

  it(`names the team and shares on confirm`, async () => {
    const onConfirm = vi.fn()
    render(<SandboxShareConfirm team="Acme" open onOpenChange={() => {}} onConfirm={onConfirm} />)
    expect(screen.getByText(DEVICE_SANDBOX_COPY.shareTitle.replace(`{team}`, `Acme`))).toBeTruthy()
    expect(screen.getByText(DEVICE_SANDBOX_COPY.shareBody)).toBeTruthy()
    fireEvent.click(screen.getByTestId(IDS.shareConfirm))
    await waitFor(() => expect(onConfirm).toHaveBeenCalled())
  })
})

describe(`the allowed hosts`, () => {
  for (const c of deviceSandboxFixture.hostCases) {
    it(`hostCases: ${c.name}`, () => {
      const result = sandboxHostsFrom([c.host])
      expect(result.refused).toBe(!c.expected)
      expect(result.hosts).toEqual(c.expected ? [(c as { stored?: string }).stored ?? c.host.toLowerCase()] : [])
    })
  }

  it(`dedupes in input order, at most maxHosts`, () => {
    const many = Array.from({ length: DEVICE_SANDBOX.maxHosts + 3 }, (_, i) => `h${i}.lan:80`)
    expect(sandboxHostsFrom([`A.lan:1`, `a.lan:1`, `b.lan:2`]).hosts).toEqual([`a.lan:1`, `b.lan:2`])
    expect(sandboxHostsFrom(many).hosts).toHaveLength(DEVICE_SANDBOX.maxHosts)
  })

  const group = (onHosts: (hosts: string[]) => void, hosts: string[] = []) =>
    render(<DeviceSandboxGroup checked owner badge={null} hosts={hosts} onToggle={() => {}} onHosts={onHosts} />)
  const type = (text: string) => {
    const field = screen.getByRole(`combobox`)
    fireEvent.change(field, { target: { value: text } })
    fireEvent.keyDown(field, { key: `Enter` })
  }

  it(`an invalid entry is refused inline and never sent`, async () => {
    const onHosts = vi.fn()
    group(onHosts)
    expect(screen.getByText(DEVICE_SANDBOX_COPY.hosts)).toBeTruthy()
    expect(screen.getByRole(`combobox`).getAttribute(`placeholder`)).toBe(DEVICE_SANDBOX_COPY.hostsPlaceholder)
    type(`localhost:22`)
    expect(await screen.findByText(DEVICE_SANDBOX_COPY.hostInvalid)).toBeTruthy()
    expect(onHosts).not.toHaveBeenCalled()
  })

  it(`a valid entry is stored normalised; the refusal clears`, async () => {
    const onHosts = vi.fn()
    group(onHosts)
    type(`127.0.0.1:80`)
    expect(await screen.findByText(DEVICE_SANDBOX_COPY.hostInvalid)).toBeTruthy()
    type(`NAS.Home:443`)
    await waitFor(() => expect(onHosts).toHaveBeenCalledWith([`nas.home:443`]))
    expect(screen.queryByText(DEVICE_SANDBOX_COPY.hostInvalid)).toBeNull()
  })

  it(`the hosts row exists only while on, for the owner`, () => {
    const { unmount } = render(<DeviceSandboxGroup checked={false} owner badge={null} hosts={[]} onToggle={() => {}} onHosts={() => {}} />)
    expect(screen.queryByText(DEVICE_SANDBOX_COPY.hosts)).toBeNull()
    unmount()
    render(<DeviceSandboxGroup checked owner={false} badge={null} hosts={[]} onToggle={() => {}} onHosts={() => {}} />)
    expect(screen.queryByText(DEVICE_SANDBOX_COPY.hosts)).toBeNull()
  })

  it(`the owner's edit goes to setSandboxHosts`, async () => {
    render(
      <DeviceSandboxSection
        deviceId="srv"
        device={{ sharedTeamIds: [`t1`], sandbox: true, sandboxHosts: [], platform: `linux`, doctor: doctor(`ok`) }}
        owner
      />
    )
    type(`registry.lan:5000`)
    await waitFor(() =>
      expect(calls.setSandboxHosts).toHaveBeenCalledWith({ deviceId: `srv`, hosts: [`registry.lan:5000`] }, expect.anything())
    )
  })
})

describe(`the session chip`, () => {
  it(`names the device`, () => {
    render(<SandboxSessionChip device="Acme build server" />)
    expect(badgeText(screen.getByTestId(IDS.chip))).toBe(DEVICE_SANDBOX_COPY.sessionChip.replace(`{device}`, `Acme build server`))
  })
})
