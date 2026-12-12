// #EXP-2625: fixtures/select-picker.json replayed through the rendered DOM
// of BOTH web renderers (React's natives/select.tsx and this one): the
// presets over a multiple pick (order, checked, the Menu hairline), a
// preset press's value (the popup stays open), the checked preset's
// trigger label, the search field past 8 options, the avatar column, and
// the phone sheet with Done.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { act } from "../test/act"
import type { NestedNode } from "@exponential_app/eui"
import fixture from "@exponential_app/eui/fixtures/select-picker.json"
import { renderReact, renderSolidSurface, type ParityCase } from "../test/parity"

type Option = { label: string; value: string; image?: string; disabled?: boolean }
type Preset = { label: string; values?: string[]; disabled?: boolean }
const fx = fixture as unknown as {
  presetCases: { name: string; options: Option[]; value: string[]; presets: Preset[]; expected: { checked: boolean; disabled: boolean }[] }[]
  pressCases: { name: string; options: Option[]; value: string[]; presets: Preset[]; preset: number; expected: string[] | null }[]
  searchCases: { name: string; searchable: boolean; count: number; expected: boolean }[]
  avatarCases: { name: string; options: Option[]; expected: { avatar: boolean; src: string | null; initials: string | null }[] }[]
}

// The first case pays both renderers' cold import: a stalled React `act`
// would break every case after it.
vi.setConfig({ testTimeout: 30_000 })

const settle = async () => {
  for (let n = 0; n < 5; n++) await new Promise((res) => setTimeout(res, 0))
}
const sel = (props: Record<string, unknown>) => ({ id: `s`, component: `Select`, props: { label: `Teams`, name: `teams`, ...props }, on: { change: { event: { name: `change` } } } }) as unknown as NestedNode
const content = () => document.querySelector<HTMLElement>(`[data-xui-overlay="Select"]`)

/** Render on one side, open the popup from the keyboard, run `look`. */
async function onBoth<T>(c: ParityCase, look: (root: Element, actions: unknown[]) => T | Promise<T>): Promise<{ react: T; solid: T }> {
  const reactActions: unknown[] = []
  const solidActions: unknown[] = []
  const withHosts = { ...c, reactHost: { onAction: (e: { context: unknown }) => void reactActions.push(e.context) }, solidHost: { onAction: (e: { context: unknown }) => void solidActions.push(e.context) } }
  const open = (root: Element) => root.querySelector(`.xui-Select-trigger`)!.dispatchEvent(new KeyboardEvent(`keydown`, { key: `ArrowDown`, bubbles: true, cancelable: true }))
  const r = await renderReact(withHosts)
  let react: T
  try {
    await act(async () => {
      open(r.root)
      await settle()
    })
    react = await act(async () => look(r.root, reactActions))
  } finally {
    r.cleanup()
  }
  const so = await renderSolidSurface(withHosts)
  try {
    open(so.root)
    await settle()
    return { react, solid: await look(so.root, solidActions) }
  } finally {
    so.cleanup()
  }
}

const presetRows = () => Array.from(content()!.querySelectorAll<HTMLElement>(`[data-preset]`))

describe(`select-picker.json presetCases: the rows above the options`, () => {
  for (const c of fx.presetCases)
    it(c.name, async () => {
      const { react, solid } = await onBoth({ tree: sel({ multiple: true, options: c.options, value: c.value, presets: c.presets }), theme: `exponential`, mode: `dark` }, () => {
        const list = content()!.querySelector(`[role="listbox"]`)!
        const rows = presetRows()
        return {
          presets: rows.map((el) => ({ label: el.textContent, checked: el.getAttribute(`aria-selected`) === `true` && Boolean(el.querySelector(`.xui-Select-check`)) && (el.getAttribute(`data-xs`) ?? ``).includes(`selected`), disabled: el.getAttribute(`aria-disabled`) === `true` })),
          ids: rows.map((el) => el.getAttribute(`data-xui-id`)),
          // presets, then the Menu's hairline, then the options.
          order: Array.from(list.children).filter((el) => el.getAttribute(`data-xui-part`) !== `Select/sectionHeading`).map((el) => (el.hasAttribute(`data-preset`) ? `preset` : el.getAttribute(`data-xui-part`))),
        }
      })
      expect(solid).toEqual(react)
      expect(react.presets).toEqual(c.presets.map((p, k) => ({ label: p.label, ...c.expected[k]! })))
      expect(react.ids).toEqual(c.presets.map((_, k) => `s.item.preset${k}`))
      expect(react.order).toEqual([...c.presets.map(() => `preset`), `Menu/separator`, ...c.options.map(() => `Select/item`)])
    })
  it(`a single Select ignores presets`, async () => {
    const c = fx.presetCases[0]!
    const { react, solid } = await onBoth({ tree: sel({ options: c.options, value: `t1`, presets: c.presets }) }, () => content()!.querySelectorAll(`[data-preset], .xui-Menu-separator`).length)
    expect(solid).toEqual(react)
    expect(react).toBe(0)
  })
  it(`the search hides the presets while it holds text`, async () => {
    const c = fx.presetCases[0]!
    const { react, solid } = await onBoth({ tree: sel({ multiple: true, searchable: true, options: c.options, value: c.value, presets: c.presets }) }, async () => {
      const field = content()!.querySelector<HTMLInputElement>(`.xui-Select-searchfield`)!
      const before = presetRows().length
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, `value`)!.set!
      setter.call(field, `Acme`)
      field.dispatchEvent(new Event(`input`, { bubbles: true }))
      await settle()
      return [before, presetRows().length, content()!.querySelectorAll(`.xui-Menu-separator`).length]
    })
    expect(solid).toEqual(react)
    expect(react).toEqual([2, 0, 0])
  })
})

describe(`select-picker.json pressCases: a press sets the preset's set`, () => {
  for (const c of fx.pressCases)
    it(c.name, async () => {
      const { react, solid } = await onBoth({ tree: sel({ multiple: true, options: c.options, value: c.value, presets: c.presets }) }, async (_root, actions) => {
        presetRows()[c.preset]!.click()
        await settle()
        return { changes: actions.map((a) => (a as { value: unknown }).value), open: content() !== null }
      })
      expect(solid).toEqual(react)
      expect(react).toEqual({ changes: c.expected === null ? [] : [c.expected], open: true })
    })
  it(`the keyboard reaches the presets before the options; Enter presses one`, async () => {
    const c = fx.pressCases[0]!
    const { react, solid } = await onBoth({ tree: sel({ multiple: true, options: c.options, value: [`t1`], presets: c.presets }) }, async (_root, actions) => {
      const list = content()!.querySelector<HTMLElement>(`[role="listbox"]`)!
      const key = (k: string) => list.dispatchEvent(new KeyboardEvent(`keydown`, { key: k, bubbles: true, cancelable: true }))
      key(`Home`)
      await settle()
      const first = list.getAttribute(`aria-activedescendant`) === presetRows()[0]!.id
      key(`Enter`)
      await settle()
      return { first, changes: actions.map((a) => (a as { value: unknown }).value) }
    })
    expect(solid).toEqual(react)
    expect(react).toEqual({ first: true, changes: [[`t1`, `t2`, `t3`]] })
  })
  it(`a checked preset names the trigger, else the joined labels`, async () => {
    const c = fx.presetCases[0]!
    const label = async (value: string[]) => {
      const { react, solid } = await onBoth({ tree: sel({ multiple: true, options: c.options, value, presets: c.presets }) }, (root) => root.querySelector(`.xui-Select-value`)?.textContent)
      expect(solid).toEqual(react)
      return react
    }
    expect(await label([`t1`, `t2`, `t3`])).toBe(`All teams`)
    expect(await label([`t1`])).toBe(`Only Exponential`)
    expect(await label([`t1`, `t2`])).toBe(`Exponential, Acme`)
  })
})

describe(`select-picker.json searchCases: the field past 8 options`, () => {
  for (const c of fx.searchCases)
    for (const multiple of [false, true])
      it(`${c.name}${multiple ? ` (multiple)` : ``}`, async () => {
        const options = Array.from({ length: c.count }, (_, i) => ({ label: `Option ${i + 1}`, value: `o${i + 1}` }))
        const { react, solid } = await onBoth({ tree: sel({ multiple, searchable: c.searchable, options }) }, () => content()!.querySelector(`.xui-Select-searchfield`) !== null)
        expect(solid).toEqual(react)
        expect(react).toBe(c.expected)
      })
})

// A row with a picture waits for it (Avatar's 300 ms fallback delay; jsdom
// never loads it): its initials are asserted where there is none.
//
// #EXP-2167: "waits" was a race on the wall clock: a run slower than 300 ms
// between render and read (load) painted the initials on one side only. The
// fallback timers (≥ 300 ms) are held for these cases, so the snapshot is
// the waiting state at any speed; the short timers the settle uses run.
describe(`select-picker.json avatarCases: the avatar column`, () => {
  beforeEach(() => {
    const realWindow = window.setTimeout
    const realGlobal = globalThis.setTimeout
    const hold = (real: typeof setTimeout, self: object) => ((fn: () => void, ms?: number, ...args: unknown[]) => ((ms ?? 0) >= 300 ? 0 : Reflect.apply(real, self, [fn, ms, ...args]))) as unknown as typeof setTimeout
    vi.spyOn(window, `setTimeout`).mockImplementation(hold(realWindow, window))
    if (realGlobal !== realWindow) vi.spyOn(globalThis, `setTimeout`).mockImplementation(hold(realGlobal, globalThis))
  })
  afterEach(() => vi.restoreAllMocks())
  for (const c of fx.avatarCases)
    it(c.name, async () => {
      const { react, solid } = await onBoth({ tree: sel({ multiple: true, options: c.options }) }, () =>
        Array.from(content()!.querySelectorAll<HTMLElement>(`.xui-Select-item`)).map((row) => {
          const avatar = row.querySelector<HTMLElement>(`.xui-Avatar-root`)
          return avatar ? { avatar: true, size: avatar.getAttribute(`data-r-size`), box: [avatar.style.width, avatar.style.height], initials: avatar.querySelector(`.xui-Avatar-fallback`)?.textContent ?? null, id: avatar.getAttribute(`data-xui-id`), first: row.firstElementChild === avatar } : { avatar: false }
        })
      )
      expect(solid).toEqual(react)
      expect(react).toEqual(c.expected.map((e, i) => (e.avatar ? { avatar: true, size: `sm`, box: [`20px`, `20px`], initials: e.src ? null : e.initials, id: `s.itemAvatar.${i}`, first: true } : { avatar: false })))
    })
})

describe(`the phone sheet (sheetCases: a touch phone)`, () => {
  const withMedia = (matches: boolean) => {
    window.matchMedia = ((query: string) => ({ matches: matches && query.includes(`hover: none`), media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false })) as unknown as typeof window.matchMedia
  }
  afterEach(() => void delete (window as unknown as { matchMedia?: unknown }).matchMedia)
  const c = fx.presetCases[0]!
  for (const phone of [true, false])
    for (const multiple of [true, false])
      it(`${phone ? `a phone` : `wide`}, ${multiple ? `multiple` : `single`}`, async () => {
        withMedia(phone)
        const { react, solid } = await onBoth({ tree: sel({ multiple, options: c.options, value: multiple ? c.value : `t1`, presets: c.presets }), theme: `exponential`, mode: `dark` }, async () => {
          const el = content()!
          const scrim = document.querySelector(`[data-xui-overlay-backdrop="Select"]`)
          const done = el.querySelector<HTMLElement>(`[data-xui-id="s.done"]`)
          const shape = {
            sheet: el.hasAttribute(`data-xui-sheet`),
            part: el.getAttribute(`data-xui-part`),
            side: el.getAttribute(`data-side`),
            handle: el.firstElementChild?.getAttribute(`data-xui-part`) ?? null,
            scrim: scrim?.getAttribute(`data-xui-part`) ?? null,
            done: done ? [done.textContent, done.getAttribute(`data-r-variant`), el.lastElementChild === done] : null,
          }
          done?.click()
          await settle()
          return { ...shape, closedByDone: done ? content() === null : null }
        })
        expect(solid).toEqual(react)
        if (phone)
          expect(react).toEqual({ sheet: true, part: `Drawer/content`, side: `bottom`, handle: `Drawer/handle`, scrim: `Drawer/overlay`, done: multiple ? [`Done`, `default`, true] : null, closedByDone: multiple ? true : null })
        else expect(react).toMatchObject({ sheet: false, part: `Select/content`, scrim: null, done: null })
      })
})
