// #EXP-2628: fixtures/select-picker.json's create row, issue rows and sheet
// title replayed through the rendered DOM of BOTH web renderers (React's
// natives/select.tsx and this one): `createCases` (the row's text, or none),
// a press / Enter on it fires `create {query}` (a single Select closes, a
// multiple one stays open), `matchCases` (the local filter over label,
// identifier and hint), the `identifier` column leading the label (the
// Menu's part), and the phone sheet's `title` row (never the popover's).

import { afterEach, describe, expect, it, vi } from "vitest"
import { act } from "../test/act"
import type { NestedNode } from "@exponential_app/eui"
import fixture from "@exponential_app/eui/fixtures/select-picker.json"
import { renderReact, renderSolidSurface, type ParityCase } from "../test/parity"

type Option = { label: string; value?: string; disabled?: boolean; identifier?: string; hint?: string }
const fx = fixture as unknown as {
  createCases: { name: string; createLabel: string | null; query: string; options: Option[]; expected: string | null }[]
  matchCases: { name: string; option: Option; query: string; expected: boolean }[]
}

vi.setConfig({ testTimeout: 30_000 })

const settle = async () => {
  for (let n = 0; n < 5; n++) await new Promise((res) => setTimeout(res, 0))
}
const sel = (props: Record<string, unknown>) =>
  ({ id: `s`, component: `Select`, props: { label: `Issue`, name: `issue`, ...props }, on: { change: { event: { name: `change` } }, create: { event: { name: `create` } } } }) as unknown as NestedNode
const content = () => document.querySelector<HTMLElement>(`[data-xui-overlay="Select"]`)
const createRow = () => content()?.querySelector<HTMLElement>(`[data-create]`) ?? null
type Fired = { name: string; payload: unknown }

/** Render on one side, open the popup from the keyboard, run `look`. */
async function onBoth<T>(c: ParityCase, look: (root: Element, fired: Fired[]) => T | Promise<T>): Promise<{ react: T; solid: T }> {
  const reactFired: Fired[] = []
  const solidFired: Fired[] = []
  const host = (into: Fired[]) => ({ onAction: (e: { name: string; payload?: unknown }) => void into.push({ name: e.name, payload: e.payload }) })
  const withHosts = { ...c, reactHost: host(reactFired), solidHost: host(solidFired) }
  const open = (root: Element) => root.querySelector(`.xui-Select-trigger`)!.dispatchEvent(new KeyboardEvent(`keydown`, { key: `ArrowDown`, bubbles: true, cancelable: true }))
  const r = await renderReact(withHosts)
  let react: T
  try {
    await act(async () => {
      open(r.root)
      await settle()
    })
    react = await act(async () => look(r.root, reactFired))
  } finally {
    r.cleanup()
  }
  const so = await renderSolidSurface(withHosts)
  try {
    open(so.root)
    await settle()
    return { react, solid: await look(so.root, solidFired) }
  } finally {
    so.cleanup()
  }
}

const type = async (text: string) => {
  const field = content()!.querySelector<HTMLInputElement>(`.xui-Select-searchfield`)!
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, `value`)!.set!.call(field, text)
  field.dispatchEvent(new Event(`input`, { bubbles: true }))
  await settle()
  return field
}
const options = (list: Option[]) => list.map((o, i) => ({ value: `v${i}`, ...o }))
const shownLabels = () => Array.from(content()!.querySelectorAll<HTMLElement>(`[role="option"]:not([data-create])`)).map((el) => el.textContent)

describe(`select-picker.json createCases: the create row`, () => {
  for (const c of fx.createCases)
    it(c.name, async () => {
      const { react, solid } = await onBoth({ tree: sel({ options: options(c.options), ...(c.createLabel === null ? { searchable: true } : { createLabel: c.createLabel }) }) }, async () => {
        await type(c.query)
        const row = createRow()
        return row ? { text: row.textContent, id: row.getAttribute(`data-xui-id`), part: row.getAttribute(`data-xui-part`), glyph: row.querySelector(`[data-slot="Select.create"]`) !== null, last: row.parentElement!.lastElementChild === row, empty: content()!.querySelector(`.xui-Select-empty`) !== null } : null
      })
      expect(solid).toEqual(react)
      expect(react?.text ?? null).toBe(c.expected)
      if (react) expect(react).toEqual({ text: c.expected, id: `s.item.create`, part: `Select/item`, glyph: true, last: true, empty: false })
    })
  it(`a createLabel shows the search field`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ options: options([{ label: `Bug` }]), createLabel: `Create "{query}"` }) }, () => content()!.querySelector(`.xui-Select-searchfield`) !== null)
    expect(solid).toEqual(react)
    expect(react).toBe(true)
  })
  for (const multiple of [false, true])
    it(`a press fires create {query}; ${multiple ? `a multiple Select stays open` : `a single Select closes`}`, async () => {
      const { react, solid } = await onBoth({ tree: sel({ multiple, options: options([{ label: `Bug` }]), createLabel: `Create "{query}"` }) }, async (_root, fired) => {
        await type(`  Docs `)
        createRow()!.click()
        await settle()
        return { fired: fired.filter((f) => f.name === `create`).map((f) => f.payload), open: content() !== null }
      })
      expect(solid).toEqual(react)
      expect(react).toEqual({ fired: [{ query: `Docs` }], open: multiple })
    })
  it(`the keyboard reaches it after the options; Enter creates`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ options: options([{ label: `Bug` }, { label: `Bugfix` }]), createLabel: `Create "{query}"` }) }, async (_root, fired) => {
      const field = await type(`bu`)
      const key = (k: string) => field.dispatchEvent(new KeyboardEvent(`keydown`, { key: k, bubbles: true, cancelable: true }))
      key(`End`)
      await settle()
      const onCreate = field.getAttribute(`aria-activedescendant`) === createRow()!.id && createRow()!.hasAttribute(`data-active`)
      key(`Enter`)
      await settle()
      return { onCreate, fired: fired.filter((f) => f.name === `create`).map((f) => f.payload), changes: fired.filter((f) => f.name === `change`).length }
    })
    expect(solid).toEqual(react)
    expect(react).toEqual({ onCreate: true, fired: [{ query: `bu` }], changes: 0 })
  })
})

describe(`select-picker.json matchCases: the local filter`, () => {
  for (const c of fx.matchCases)
    it(c.name, async () => {
      const { react, solid } = await onBoth({ tree: sel({ searchable: true, options: options([c.option]) }) }, async () => {
        await type(c.query)
        return shownLabels().length === 1
      })
      expect(solid).toEqual(react)
      expect(react).toBe(c.expected)
    })
})

describe(`issue rows: the identifier column`, () => {
  const issues = [
    { label: `Fix login`, value: `i1`, identifier: `EXP-12` },
    { label: `Ship the picker`, value: `i2`, identifier: `EXP-13`, hint: `Todo` },
  ]
  for (const variant of [`plain`, `combobox`])
    it(`leads each label (${variant})`, async () => {
      const { react, solid } = await onBoth({ tree: sel({ options: issues, ...(variant === `combobox` ? { searchable: true } : {}) }), theme: `exponential`, mode: `dark` }, () =>
        Array.from(content()!.querySelectorAll<HTMLElement>(`[role="option"]`)).map((row) => {
          const id = row.querySelector<HTMLElement>(`.xui-Menu-identifier`)
          return { text: id?.textContent ?? null, dump: id?.getAttribute(`data-xui-id`) ?? null, part: id?.getAttribute(`data-xui-part`) ?? null, first: row.firstElementChild === id }
        })
      )
      expect(solid).toEqual(react)
      expect(react).toEqual(issues.map((o, i) => ({ text: o.identifier, dump: `s.itemIdentifier.${i}`, part: `Menu/identifier`, first: true })))
    })
  it(`the search matches an identifier`, async () => {
    const { react, solid } = await onBoth({ tree: sel({ searchable: true, options: issues }) }, async () => {
      await type(`exp-13`)
      return shownLabels()
    })
    expect(solid).toEqual(react)
    expect(react).toEqual([`EXP-13Ship the pickerTodo`])
  })
})

describe(`the phone sheet's title`, () => {
  const withMedia = (matches: boolean) => {
    window.matchMedia = ((query: string) => ({ matches: matches && query.includes(`hover: none`), media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false })) as unknown as typeof window.matchMedia
  }
  afterEach(() => void delete (window as unknown as { matchMedia?: unknown }).matchMedia)
  for (const phone of [true, false])
    it(phone ? `a phone: the title row between the handle and the search` : `wide: the popover shows none`, async () => {
      withMedia(phone)
      const { react, solid } = await onBoth({ tree: sel({ title: `Link issue`, searchable: true, options: [{ label: `Fix login`, value: `i1` }] }), theme: `exponential`, mode: `dark` }, () => {
        const el = content()!
        const title = el.querySelector<HTMLElement>(`[data-xui-id="s.title"]`)
        return title ? { text: title.textContent, part: title.getAttribute(`data-xui-part`), role: title.getAttribute(`role`), order: Array.from(el.children).slice(0, 3).map((c) => c.getAttribute(`data-xui-part`)) } : null
      })
      expect(solid).toEqual(react)
      if (phone) expect(react).toEqual({ text: `Link issue`, part: `Drawer/title`, role: `heading`, order: [`Drawer/handle`, `Drawer/title`, `Select/search`] })
      else expect(react).toBeNull()
    })
})
