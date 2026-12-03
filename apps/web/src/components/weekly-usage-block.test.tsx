import { render, screen } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/weekly-usage.json"
import { WEEKLY_USAGE_TEST_IDS, type WeeklyUsageView } from "@exp/domain-contract/weekly-usage"

vi.mock(`@/components/session-account-switch`, () => ({
  SessionAccountSwitchButton: ({ label }: { label: string }) => <button>{label}</button>,
}))

const { WeeklyLimitAlert, WeeklyUsageBlock } = await import(`@/components/weekly-usage-block`)

// #EXP-2370: the web host draws weekly-usage.json's view as-is.
const view = (name: string) =>
  fixture.cases.find((c) => c.name.startsWith(name))!.expected as unknown as WeeklyUsageView
const session = { id: `s1`, cli: `claude`, account: null, deviceId: `d1`, userId: `u1`, busy: false, shared: false }

describe(`WeeklyUsageBlock`, () => {
  it(`draws a slice and a row per model, the headline and the reset line`, () => {
    const v = view(`S at the limit`)
    render(<WeeklyUsageBlock view={v} />)
    expect(screen.getByTestId(WEEKLY_USAGE_TEST_IDS.section).dataset.blocked).toBe(`true`)
    expect(screen.getByText(`100%`)).toBeTruthy()
    const rows = screen.getAllByTestId(WEEKLY_USAGE_TEST_IDS.row)
    expect(rows.map((row) => row.textContent)).toEqual([`GLM-5.3-Flash72%`, `DeepSeek V4.1 Flash28%`])
    const slices = screen.getByTestId(WEEKLY_USAGE_TEST_IDS.bar).querySelectorAll(`[data-slot=segmented-bar-segment]`)
    expect([...slices].map((slice) => (slice as HTMLElement).style.width)).toEqual([`72%`, `28%`])
    expect(screen.getByText(`Resets Mon 09:00`)).toBeTruthy()
  })
})

describe(`WeeklyLimitAlert`, () => {
  it(`S: Upgrade to M, then Use own account`, () => {
    render(<WeeklyLimitAlert view={view(`S at the limit`)} session={session as never} />)
    const alert = screen.getByTestId(WEEKLY_USAGE_TEST_IDS.alert)
    expect(alert.textContent).toContain(`Weekly limit reached`)
    expect([...alert.querySelectorAll(`a,button`)].map((el) => el.textContent)).toEqual([`Upgrade to M`, `Use own account`])
    expect(alert.querySelector(`a`)?.getAttribute(`href`)).toBe(fixture.upgradeUrl)
  })

  it(`M: only Use own account, with the reset time`, () => {
    render(<WeeklyLimitAlert view={view(`M at the limit`)} session={session as never} />)
    const alert = screen.getByTestId(WEEKLY_USAGE_TEST_IDS.alert)
    expect(alert.textContent).toContain(`Resets Mon 09:00`)
    expect([...alert.querySelectorAll(`a,button`)].map((el) => el.textContent)).toEqual([`Use own account`])
  })

  it(`an own login at the limit: no Alert`, () => {
    const { container } = render(<WeeklyLimitAlert view={view(`at the limit on an own`)} session={session as never} />)
    expect(container.innerHTML).toBe(``)
  })
})
