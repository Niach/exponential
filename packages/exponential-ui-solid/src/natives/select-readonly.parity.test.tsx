// #EXP-2668: fixtures/select-picker.json (12) SUBTLE and (13) READ-ONLY
// replayed through the rendered DOM of BOTH web renderers (React's
// natives/select.tsx and this one): a `readOnly` Select is static text (no
// combobox / button role, no chevron, not a tab stop) reading
// `readOnlyCases`' text, named by their a11yName, its `description` the
// tooltip, never opening on an `open` write; a `subtle` trigger leads a
// single Select's value with the chosen option's icon and shows no label.

import { describe, expect, it, vi } from "vitest"
import { act } from "../test/act"
import type { NestedNode } from "@exponential_app/eui"
import fixture from "@exponential_app/eui/fixtures/select-picker.json"
import { renderReact, renderSolidSurface, type ParityCase } from "../test/parity"

type Option = { label: string; value: string; selectedLabel?: string }
type ReadOnlyCase = { name: string; multiple: boolean; options: Option[]; value: string[]; presets?: { label: string; values?: string[] }[]; countLabel?: string; placeholder?: string; label?: string; expected: { text: string; a11yName: string } }
const fx = fixture as unknown as { readOnlyCases: ReadOnlyCase[] }

vi.setConfig({ testTimeout: 30_000 })

const settle = async () => {
  for (let n = 0; n < 5; n++) await new Promise((res) => setTimeout(res, 0))
}
const sel = (props: Record<string, unknown>) => ({ id: `s`, component: `Select`, props: { name: `s`, ...props }, on: { change: { event: { name: `change` } }, open: { event: { name: `open` } } } }) as unknown as NestedNode

/** Render on both sides, run `look` on each. */
async function onBoth<T>(c: ParityCase, look: (root: Element, fired: string[]) => T | Promise<T>): Promise<{ react: T; solid: T }> {
  const reactFired: string[] = []
  const solidFired: string[] = []
  const host = (into: string[]) => ({ onAction: (e: { name: string }) => void into.push(e.name) })
  const r = await renderReact({ ...c, reactHost: host(reactFired), solidHost: host(solidFired) })
  let react: T
  try {
    react = await act(async () => look(r.root, reactFired))
  } finally {
    r.cleanup()
  }
  const so = await renderSolidSurface({ ...c, reactHost: host(reactFired), solidHost: host(solidFired) })
  try {
    await settle()
    return { react, solid: await look(so.root, solidFired) }
  } finally {
    so.cleanup()
  }
}

const readOnlyLook = (root: Element) => {
  const trigger = root.querySelector<HTMLElement>(`.xui-Select-trigger`)!
  return {
    text: (trigger.querySelector(`.xui-Select-value, .xui-Select-placeholder`)?.textContent ?? ``).trim(),
    name: trigger.getAttribute(`aria-label`),
    chevron: root.querySelector(`.xui-Select-chevron`) !== null,
    roles: root.querySelectorAll(`[role="combobox"], [role="button"], button`).length,
    focusable: root.querySelectorAll(`button, input, select, [tabindex]:not([tabindex="-1"])`).length,
    pointerEvents: trigger.style.pointerEvents,
    opacity: trigger.style.opacity,
  }
}

const fromCase = (c: ReadOnlyCase) => {
  const { name: _n, expected: _e, value, multiple, ...rest } = c
  return sel({ ...rest, multiple, value: multiple ? value : (value[0] ?? ``), readOnly: true })
}

describe(`select-picker.json readOnlyCases: a fixed value`, () => {
  const picks = [fx.readOnlyCases.find((c) => !c.multiple && c.label)!, fx.readOnlyCases.find((c) => c.multiple && c.presets)!, fx.readOnlyCases.find((c) => c.multiple && !c.presets)!]
  for (const c of picks)
    it(c.name, async () => {
      const { react, solid } = await onBoth({ tree: fromCase(c), theme: `exponential`, mode: `dark` }, readOnlyLook)
      expect(solid).toEqual(react)
      expect(solid).toEqual({ text: c.expected.text, name: c.expected.a11yName, chevron: false, roles: 0, focusable: 0, pointerEvents: `none`, opacity: `` })
    })
  it(`a description is its tooltip`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ readOnly: true, triggerVariant: `subtle`, description: `Set by Triage`, value: `a`, options: [{ label: `A`, value: `a` }] }) }, (root) => root.querySelector(`.xui-Select-trigger`)!.getAttribute(`title`))
    expect(solid).toEqual(react)
    expect(solid).toBe(`Set by Triage`)
  })
  it(`an open write is ignored: no popup, no open / change`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ readOnly: true, open: true, value: `a`, options: [{ label: `A`, value: `a` }] }) }, async (_root, fired) => {
      await settle()
      return { popup: document.querySelector(`[data-xui-overlay="Select"]`) !== null, fired: fired.filter((n) => n === `open` || n === `change`) }
    })
    expect(solid).toEqual({ popup: false, fired: [] })
    expect(react).toEqual(solid)
  })
})

describe(`select-picker.json (12): the subtle trigger`, () => {
  it(`a single Select leads with the chosen option's icon; no label part`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ triggerVariant: `subtle`, label: `Agent`, value: `review`, options: [{ label: `In Review`, value: `review`, icon: `status-in-review` }, { label: `Plain`, value: `p` }] }), theme: `exponential`, mode: `dark` }, (root) => ({
      icon: root.querySelector(`.xui-Select-valueIcon`)?.getAttribute(`data-icon`) ?? null,
      label: root.querySelector(`.xui-Select-label`) !== null,
      name: root.querySelector(`.xui-Select-trigger`)!.getAttribute(`aria-label`),
      chevron: root.querySelector(`.xui-Select-chevron`)?.getAttribute(`data-slot`) ?? null,
    }))
    expect(solid).toEqual(react)
    expect(solid).toEqual({ icon: `status-in-review`, label: false, name: `Agent`, chevron: `Select.dropdown` })
  })
  it(`a multiple Select shows no value icon`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ triggerVariant: `subtle`, multiple: true, value: [`review`], options: [{ label: `In Review`, value: `review`, icon: `status-in-review` }] }) }, (root) => root.querySelector(`.xui-Select-valueIcon`) !== null)
    expect(solid).toEqual(react)
    expect(solid).toBe(false)
  })
  it(`a readOnly subtle Select keeps the value icon, drops the chevron`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ triggerVariant: `subtle`, readOnly: true, value: `review`, options: [{ label: `In Review`, value: `review`, icon: `status-in-review` }] }) }, (root) => ({ icon: root.querySelector(`.xui-Select-valueIcon`)?.getAttribute(`data-icon`) ?? null, chevron: root.querySelector(`.xui-Select-chevron`) !== null }))
    expect(solid).toEqual(react)
    expect(solid).toEqual({ icon: `status-in-review`, chevron: false })
  })
})
