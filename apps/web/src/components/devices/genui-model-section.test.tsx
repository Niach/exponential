// @vitest-environment jsdom
// #EXP-2524 (genui-model.json LAYOUT): the web genUI block draws the
// reference view (fixture `cases`) and saves both launch-defaults keys.
import fixture from "@exp/domain-contract/fixtures/genui-model.json" with { type: "json" }
import { render, screen } from "@testing-library/react"
import { describe, expect, it } from "vitest"
import {
  GENUI_MODEL_TEST_IDS as IDS,
  genuiModelView,
  type GenuiModelContext,
} from "@exp/domain-contract/genui-model"
import { GenuiModelSection, genuiPickerItems, genuiSavePayload } from "./genui-model-section"

const viewOf = (name: string) => {
  const c = fixture.cases.find((entry) => entry.name === name)
  if (!c) throw new Error(`no fixture case ${name}`)
  return genuiModelView(c.ctx as unknown as GenuiModelContext)
}

/** The row triggers in order (the Picker's `data-testid` lands on its
 *  surface, which is only mounted while open). */
const draw = (name: string) => {
  const { container } = render(
    <GenuiModelSection view={viewOf(name)} onModelChange={() => {}} onFallbackChange={() => {}} />
  )
  return [...container.querySelectorAll<HTMLButtonElement>(`[data-slot="glass-picker-row"]`)]
}

describe(`GenuiModelSection`, () => {
  it(`Off: the model row only, no fallback, no notice`, () => {
    const rows = draw(`the IDE's own device, nothing set: Off, no fallback row`)
    expect(screen.getByTestId(IDS.section).textContent).toContain(fixture.copy.title)
    expect(rows).toHaveLength(1)
    expect(rows[0].textContent).toContain(fixture.copy.model)
    expect(rows[0].textContent).toContain(fixture.copy.off)
    expect(screen.queryByTestId(IDS.notice)).toBeNull()
  })

  it(`a picked model shows the fallback row with its subtitle`, () => {
    const rows = draw(`owner, Claude Haiku: the fallback row shows the default`)
    expect(rows).toHaveLength(2)
    expect(rows[0].textContent).toContain(`Claude Haiku`)
    expect(rows[1].textContent).toContain(fixture.copy.fallback)
    expect(screen.getByTestId(IDS.section).textContent).toContain(fixture.copy.fallbackSubtitle)
  })

  it(`a teammate's device: the notice and both rows disabled`, () => {
    const rows = draw(`a teammate's shared device: read-only notice, both controls disabled`)
    expect(screen.getByTestId(IDS.notice).textContent).toContain(`Only the owner of`)
    expect(rows.length).toBeGreaterThan(0)
    for (const row of rows) expect(row.disabled).toBe(true)
  })

  it(`disabled options carry their reason`, () => {
    const items = genuiPickerItems(
      viewOf(`no Claude login: hosted choices disabled with the reason, the stored pick stays`).model.options
    )
    const haiku = items.find((item) => item.value === `haiku`)
    expect(haiku?.disabled).toBe(true)
    expect(String(haiku?.description)).toMatch(/^Sign in to Claude on /)
    expect(items.find((item) => item.value === `off`)?.description).toBeUndefined()
  })
})

describe(`private local models (#EXP-2302, ctx.peers)`, () => {
  it(`the owner's peer models are listed, disabled until pulled, with the reason`, () => {
    const items = genuiPickerItems(viewOf(`the owner's other devices' private models: listed, Download in Models until pulled`).model.options)
    const peer = items.find((item) => item.value === `local:r6-2b`)
    expect(peer?.disabled).toBe(true)
    expect(peer?.description).toBe(fixture.copy.reasons.notDownloaded)
    expect(items.find((item) => item.value === `local:r6-4b`)?.disabled).toBe(false)
  })
  it(`a teammate's device lists no local model at all`, () => {
    const items = genuiPickerItems(viewOf(`a teammate sees no peer models; a peer pick reads Off`).model.options)
    expect(items.some((item) => item.value.startsWith(`local:`))).toBe(false)
  })
})

describe(`genuiSavePayload`, () => {
  it(`Off clears the model and still sends the fallback`, () => {
    expect(genuiSavePayload(`off`, `sonnet`)).toEqual({ genuiModel: null, genuiFallback: `sonnet` })
    expect(genuiSavePayload(`haiku`, `off`)).toEqual({ genuiModel: `haiku`, genuiFallback: `off` })
  })
})
