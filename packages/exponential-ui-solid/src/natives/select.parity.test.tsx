// FEED-128: DOM parity of natives/select.tsx with React's (every catalog
// fixture case, forced states, dark + rtl, a placeholder, a Form with the
// hidden native select, invalid, an empty list, host-sourced options).

import { describe, expect, it } from "vitest"
import { act } from "../test/act"
import type { NestedNode } from "@exponential_app/eui"
import { renderReact, renderSolidSurface, type ParityCase } from "../test/parity"
import { expectParity, fixtureCases } from "./inputs-parity"

const STATES = [`hover`, `focus`, `pressed`, `checked`, `open`, `disabled`, `invalid`]
const OPTIONS = [{ label: `Backlog`, value: `backlog`, icon: `star` }, { label: `Sprint`, value: `sprint` }, { label: `Done`, value: `done`, disabled: true }]
// #EXP-2161: the Runs on device picker's options (two team sections).
const SECTIONED = [{ label: `build`, value: `acme:build`, icon: `server`, section: `Acme`, disabled: true }, { label: `mint`, value: `mint`, icon: `monitor` }, { label: `unraid`, value: `acme:unraid`, icon: `server`, section: `Acme` }, { label: `build`, value: `side:build`, icon: `server`, section: `Side project` }]
const sel = (props: Record<string, unknown>) => ({ id: `s`, component: `Select`, props: { label: `Board`, name: `board`, options: OPTIONS, ...props } }) as unknown as NestedNode

describe(`select: catalog fixture cases`, () => {
  for (const c of fixtureCases([`Select`])) it(c.name, async () => expectParity({ tree: c.node, theme: `neutral` }))
})

describe(`select: variants`, () => {
  const example = fixtureCases([`Select`])[0].node
  it(`every forced state`, async () => expectParity({ tree: example, theme: `exponential`, states: STATES }))
  it(`dark + rtl (orange)`, async () => expectParity({ tree: example, theme: `orange`, mode: `dark`, direction: `rtl` }))
  for (const variant of [{}, { multiple: true }, { searchable: true }, { multiple: true, searchable: true }, { triggerVariant: `row` }, { triggerVariant: `row`, searchable: true }, { triggerVariant: `row`, description: `Hint` }, { triggerVariant: `row`, searchable: true, description: `Hint` }, { description: `Hint` }, { searchable: true, description: `Hint` }, { triggerVariant: `row`, options: [{ label: `main`, value: `main`, trailing: `· default` }, ...OPTIONS] }, { triggerVariant: `pill` }, { triggerVariant: `pill`, searchable: true }, { triggerVariant: `pill`, description: `Hint` }, { triggerVariant: `pill`, disabled: true }, { triggerVariant: `button` }, { triggerVariant: `button`, disabled: true }, { triggerVariant: `inline` }, { triggerVariant: `inline`, disabled: true }, { triggerVariant: `row`, popupMinWidth: 168, options: [{ label: `mint`, value: `mint`, icon: `monitor` }, { label: `macbook`, value: `macbook`, icon: `laptop`, description: `Offline` }, ...OPTIONS] }, { triggerVariant: `row`, searchable: true, options: [{ label: `mint`, value: `mint`, icon: `monitor`, description: `Online` }, ...OPTIONS] }, { triggerVariant: `row`, triggerIcon: true, options: [{ label: `In Review`, value: `review`, icon: `status-in-review`, iconColor: `$color.success` }, { label: `Blocked`, value: `blocked`, icon: `status-in-progress`, iconColor: { "@path": `/blocked` } }, ...OPTIONS] }, { triggerVariant: `row`, options: SECTIONED }]) {
    const tag = JSON.stringify(variant)
    it(`${tag}: placeholder (no value)`, async () => expectParity({ tree: sel({ ...variant, placeholder: `Pick one` }) }))
    it(`${tag}: a value not in the options`, async () => expectParity({ tree: sel({ ...variant, value: `nope` }) }))
    it(`${tag}: no options`, async () => expectParity({ tree: sel({ ...variant, options: [], value: `x` }) }))
    it(`${tag}: bound value`, async () => expectParity({ tree: sel({ ...variant, value: { "@path": `/v` } }), data: { v: variant && `multiple` in variant ? [`backlog`, `sprint`] : `sprint` } }))
    it(`${tag}: a comma list value`, async () => expectParity({ tree: sel({ ...variant, value: `backlog,sprint` }) }))
    it(`${tag}: inside a Form, invalid after submit`, async () =>
      expectParity(
        {
          tree: { id: `f`, component: `Form`, children: [{ ...sel({ ...variant, value: { "@path": `/v` } }), "@checks": [{ condition: { "@call": `required`, args: { value: { "@path": `/v` } } }, message: `Pick a board` }] }] } as unknown as NestedNode,
          data: { v: `` },
          theme: `exponential`,
        },
        (root) => {
          root.querySelector(`form`)!.dispatchEvent(new Event(`submit`, { bubbles: true, cancelable: true }))
        }
      ))
    it(`${tag}: inside a Form with a value`, async () => expectParity({ tree: { id: `f`, component: `Form`, children: [sel({ ...variant, value: `sprint` })] } as unknown as NestedNode }))
  }
})

// #EXP-1629: the open popup (the row's start-aligned 262 px under its
// value, an explicit align + popupWidth, the cursor on the FIRST enabled
// option as `hover` (a fresh pick), the chosen one `selected` with the
// check), the same on both. The serialised
// open DOM differs in what jsdom cannot model (focus-scope aria-hidden), so
// this compares the popup's contract, not the whole tree.
describe(`select: open popup`, () => {
  const settle = async () => {
    for (let n = 0; n < 5; n++) await new Promise((res) => setTimeout(res, 0))
  }
  const openIt = (root: Element) => {
    root.querySelector(`.xui-Select-trigger`)!.dispatchEvent(new KeyboardEvent(`keydown`, { key: `ArrowDown`, bubbles: true, cancelable: true }))
  }
  const summary = (root: Element) => {
    const content = root.ownerDocument.querySelector<HTMLElement>(`[data-xui-overlay="Select"]`)!
    const items = Array.from(content.querySelectorAll(`.xui-Select-item`))
    return { align: content.getAttribute(`data-align`), width: content.style.width, minWidth: content.style.minWidth, items: items.map((el) => [el.getAttribute(`data-xs`), Boolean(el.querySelector(`.xui-Select-check`))]) }
  }
  const both = async (c: ParityCase) => {
    const r = await renderReact(c)
    let react: ReturnType<typeof summary>
    try {
      await act(async () => {
        openIt(r.root)
        await settle()
      })
      react = summary(r.root)
    } finally {
      r.cleanup()
    }
    const so = await renderSolidSurface(c)
    try {
      openIt(so.root)
      await settle()
      return { react, solid: summary(so.root) }
    } finally {
      so.cleanup()
    }
  }
  const cases: [Record<string, unknown>, string, string, string][] = [
    [{}, `start`, ``, `var(--radix-select-trigger-width)`],
    [{ searchable: true }, `start`, ``, `var(--radix-popover-trigger-width)`],
    [{ triggerVariant: `row` }, `start`, `262px`, ``],
    [{ triggerVariant: `row`, searchable: true }, `start`, `262px`, ``],
    [{ triggerVariant: `row`, align: `center`, popupWidth: 300 }, `center`, `300px`, ``],
    [{ searchable: true, align: `end`, popupWidth: 200 }, `end`, `200px`, ``],
    [{ triggerVariant: `pill` }, `start`, `262px`, ``],
    [{ triggerVariant: `pill`, searchable: true }, `start`, `262px`, ``],
  ]
  for (const [variant, align, width, minWidth] of cases)
    it(`${JSON.stringify(variant)}: ${align}, ${width || minWidth}, the cursor on the first option`, async () => {
      const { react, solid } = await both({ tree: sel({ ...variant, value: `sprint` }), theme: `exponential`, mode: `dark` })
      expect(solid).toEqual(react)
      expect(react).toEqual({ align, width, minWidth, items: [[`hover`, false], [`selected`, true], [`disabled`, false]] })
    })
  it(`option iconColor tints its glyph and, with triggerIcon, the value's (#EXP-1629)`, async () => {
    const tints = async (render: typeof renderReact | typeof renderSolidSurface, wrap: (f: () => Promise<void>) => Promise<void>) => {
      const c: ParityCase = {
        tree: sel({ triggerVariant: `row`, triggerIcon: true, value: `review`, options: [
          { label: `In Review`, value: `review`, icon: `status-in-review`, iconColor: `$color.success` },
          { label: `Blocked`, value: `blocked`, icon: `status-in-progress`, iconColor: { "@path": `/blocked` } },
          { label: `Do nothing`, value: `none`, icon: `ui-minus` },
        ] }),
        data: { blocked: `#ef4444` },
        theme: `exponential`,
        mode: `dark`,
      }
      const r = await render(c)
      try {
        await wrap(async () => {
          openIt(r.root)
          await settle()
        })
        const content = r.root.ownerDocument.querySelector<HTMLElement>(`[data-xui-overlay="Select"]`)!
        return {
          items: Array.from(content.querySelectorAll<HTMLElement>(`.xui-Select-itemIcon`)).map((el) => el.style.color),
          value: r.root.querySelector<SVGElement>(`.xui-Select-valueIcon`)?.style.color,
        }
      } finally {
        r.cleanup()
      }
    }
    const react = await tints(renderReact, (f) => act(f))
    const solid = await tints(renderSolidSurface, (f) => f())
    expect(solid).toEqual(react)
    expect(react).toEqual({ items: [`var(--xui-color-success)`, `rgb(239, 68, 68)`, ``], value: `var(--xui-color-success)` })
  })
  it(`a button trigger leads with the picked option's icon in its tint, no prop (#EXP-1629)`, async () => {
    const glyph = async (render: typeof renderReact | typeof renderSolidSurface, value: string) => {
      const r = await render({ tree: sel({ triggerVariant: `button`, value, options: [{ label: `In Review`, value: `review`, icon: `status-in-review`, iconColor: `$color.success` }, { label: `Do nothing`, value: `none` }] }), theme: `exponential`, mode: `dark` })
      try {
        const icon = r.root.querySelector<SVGElement>(`.xui-Select-valueIcon`)
        return icon ? [icon.getAttribute(`data-icon`), icon.style.color] : null
      } finally {
        r.cleanup()
      }
    }
    for (const render of [renderReact, renderSolidSurface]) {
      expect(await glyph(render, `review`)).toEqual([`status-in-review`, `var(--xui-color-success)`])
      expect(await glyph(render, `none`)).toBeNull()
    }
  })
  it(`an option's hint is a muted run at the row's end, before the check (#EXP-1629)`, async () => {
    const hints = async (render: typeof renderReact | typeof renderSolidSurface, wrap: (f: () => Promise<void>) => Promise<void>) => {
      const r = await render({ tree: sel({ triggerVariant: `button`, value: `tshirt`, options: [{ label: `T-shirt`, value: `tshirt`, hint: `XS, S, M` }, { label: `Not in use`, value: `none` }] }), theme: `exponential`, mode: `dark` })
      try {
        await wrap(async () => {
          openIt(r.root)
          await settle()
        })
        const content = r.root.ownerDocument.querySelector<HTMLElement>(`[data-xui-overlay="Select"]`)!
        return Array.from(content.querySelectorAll(`.xui-Select-item`)).map((el) => {
          const hint = el.querySelector(`.xui-Select-itemHint`)
          return [hint?.textContent ?? null, hint ? hint.nextElementSibling?.classList.contains(`xui-Select-check`) ?? false : null]
        })
      } finally {
        r.cleanup()
      }
    }
    const react = await hints(renderReact, (f) => act(f))
    const solid = await hints(renderSolidSurface, (f) => f())
    expect(solid).toEqual(react)
    expect(react).toEqual([[`XS, S, M`, true], [null, null]])
  })
  // One case per trigger (#EXP-2167: four open popups on both sides in one
  // test were 1.3 s idle, past the 5 s budget under load).
  const sectionRows = async (render: typeof renderReact | typeof renderSolidSurface, wrap: (f: () => Promise<void>) => Promise<void>, props: Record<string, unknown>) => {
    const r = await render({ tree: sel({ value: `mint`, options: SECTIONED, ...props }), theme: `exponential`, mode: `dark` })
    try {
      await wrap(async () => {
        openIt(r.root)
        await settle()
      })
      const content = r.root.ownerDocument.querySelector<HTMLElement>(`[data-xui-overlay="Select"]`)!
      return Array.from(content.querySelectorAll(`.xui-Select-item, .xui-Select-sectionHeading`)).map((el) =>
        el.classList.contains(`xui-Select-sectionHeading`) ? [`heading`, el.textContent, el.getAttribute(`role`)] : [`option`, el.textContent, el.getAttribute(`data-r-join-top`) ?? null, el.getAttribute(`data-r-join-bottom`) ?? null]
      )
    } finally {
      r.cleanup()
    }
  }
  for (const props of [{ triggerVariant: `row` }, { triggerVariant: `button` }, { searchable: true }, { multiple: true, value: `mint,acme:build,acme:unraid` }])
    it(`option sections ${JSON.stringify(props)}: the unsectioned first, each section's under its heading (#EXP-2161)`, async () => {
      const react = await sectionRows(renderReact, (f) => act(f), props)
      const solid = await sectionRows(renderSolidSurface, (f) => f(), props)
      expect(solid).toEqual(react)
      expect(react.map((r) => r.slice(0, 2))).toEqual([[`option`, `mint`], [`heading`, `Acme`], [`option`, `build`], [`option`, `unraid`], [`heading`, `Side project`], [`option`, `build`]])
    })
  it(`multiple: chosen = selected + check, the cursor (the first CHOSEN option, the IDE's multi picker) = hover`, async () => {
    const { react, solid } = await both({ tree: sel({ multiple: true, value: [`sprint`] }) })
    expect(solid).toEqual(react)
    expect(react.items).toEqual([[null, false], [`selected hover`, true], [`disabled`, false]])
  })
  it(`multiple: a run of adjacent picked SHOWN rows is ONE block (joinTop / joinBottom, #EXP-1629)`, async () => {
    const options = [`a`, `b`, `c`, `d`, `e`].map((v) => ({ label: v.toUpperCase(), value: v, icon: `ui-docs`, description: `About ${v}` }))
    const joins = (root: Element) => Array.from(root.ownerDocument.querySelectorAll(`.xui-Select-item`)).map((el) => [el.getAttribute(`data-r-join-top`), el.getAttribute(`data-r-join-bottom`)])
    for (const searchable of [false, true]) {
      const tree = sel({ triggerVariant: `row`, multiple: true, searchable, value: [`a`, `b`, `c`, `e`], options })
      const r = await renderReact({ tree, theme: `exponential`, mode: `dark` })
      let react: ReturnType<typeof joins>
      try {
        await act(async () => {
          openIt(r.root)
          await settle()
        })
        react = joins(r.root)
      } finally {
        r.cleanup()
      }
      const so = await renderSolidSurface({ tree, theme: `exponential`, mode: `dark` })
      try {
        openIt(so.root)
        await settle()
        expect(joins(so.root)).toEqual(react)
      } finally {
        so.cleanup()
      }
      expect(react).toEqual([[null, `true`], [`true`, `true`], [`true`, null], [null, null], [null, null]])
    }
    // A single Select never joins.
    const r = await renderReact({ tree: sel({ triggerVariant: `row`, searchable: true, value: `backlog` }) })
    try {
      await act(async () => {
        openIt(r.root)
        await settle()
      })
      expect(joins(r.root).flat().every((v) => v === null)).toBe(true)
    } finally {
      r.cleanup()
    }
  })
  it(`an option's trailing reads on after its label in the popup row (#EXP-1629)`, async () => {
    for (const searchable of [false, true]) {
      const tree = sel({ triggerVariant: `row`, searchable, value: `sprint`, options: [{ label: `Backlog`, value: `backlog`, trailing: `· default` }, { label: `Sprint`, value: `sprint` }] })
      const r = await renderReact({ tree })
      let react: string[]
      try {
        await act(async () => {
          openIt(r.root)
          await settle()
        })
        react = Array.from(document.querySelectorAll(`.xui-Select-item`)).map((el) => el.textContent ?? ``)
      } finally {
        r.cleanup()
      }
      const so = await renderSolidSurface({ tree })
      try {
        openIt(so.root)
        await settle()
        expect(Array.from(document.querySelectorAll(`.xui-Select-item`)).map((el) => el.textContent ?? ``)).toEqual(react)
      } finally {
        so.cleanup()
      }
      expect(react).toEqual([`Backlog · default`, `Sprint`])
    }
  })
  // #EXP-1765: the pill's popup, opened by the POINTER, shows no cursor until
  // a key (ArrowDown lands on the first enabled option); the keyboard keeps it.
  const pointerOpen = (root: Element) => {
    const t = root.querySelector(`.xui-Select-trigger`)!
    t.dispatchEvent(Object.assign(new MouseEvent(`pointerdown`, { bubbles: true, cancelable: true, button: 0 }), { pointerType: `mouse`, pointerId: 1 }))
    t.dispatchEvent(new MouseEvent(`click`, { bubbles: true, cancelable: true, button: 0 }))
  }
  const arrowDown = () => (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent(`keydown`, { key: `ArrowDown`, bubbles: true, cancelable: true }))
  const hovers = () => Array.from(document.querySelectorAll(`.xui-Select-item`)).map((el) => el.getAttribute(`data-xs`))
  const pointerThenKey = async (c: ParityCase) => {
    const run = async (open: () => Promise<void>, key: () => Promise<void>) => {
      await open()
      const before = hovers()
      await key()
      return { before, after: hovers() }
    }
    const r = await renderReact(c)
    let react: { before: (string | null)[]; after: (string | null)[] }
    try {
      react = await run(
        () => act(async () => {
          pointerOpen(r.root)
          await settle()
        }),
        () => act(async () => {
          arrowDown()
          await settle()
        })
      )
    } finally {
      r.cleanup()
    }
    const so = await renderSolidSurface(c)
    try {
      const solid = await run(
        async () => {
          pointerOpen(so.root)
          await settle()
        },
        async () => {
          arrowDown()
          await settle()
        }
      )
      return { react, solid }
    } finally {
      so.cleanup()
    }
  }
  for (const searchable of [false, true])
    it(`pill${searchable ? ` searchable` : ``}: opened by the pointer, no cursor until ArrowDown (#EXP-1765)`, async () => {
      const { react, solid } = await pointerThenKey({ tree: sel({ triggerVariant: `pill`, searchable, value: `sprint` }), theme: `exponential` })
      expect(solid).toEqual(react)
      expect(react).toEqual({ before: [null, `selected`, `disabled`], after: [`hover`, `selected`, `disabled`] })
    })
  it(`inline: opened by the pointer keeps the cursor, the field's popup (#EXP-1629)`, async () => {
    const { react, solid } = await pointerThenKey({ tree: sel({ triggerVariant: `inline`, align: `end`, value: `sprint` }), theme: `exponential` })
    expect(solid).toEqual(react)
    expect(react.before).toEqual([`hover`, `selected`, `disabled`])
  })
  it(`button: opened by the pointer keeps the cursor, web's picker (#EXP-1629)`, async () => {
    const { react, solid } = await pointerThenKey({ tree: sel({ triggerVariant: `button`, value: `sprint` }), theme: `exponential` })
    expect(solid).toEqual(react)
    expect(react.before).toEqual([`hover`, `selected`, `disabled`])
  })
  it(`field: opened by the pointer keeps the cursor (only a pill drops it)`, async () => {
    const { react, solid } = await pointerThenKey({ tree: sel({ value: `sprint` }), theme: `exponential` })
    expect(solid).toEqual(react)
    expect(react.before).toEqual([`hover`, `selected`, `disabled`])
  })
  it(`loading: the Skeleton's rows in place of the options (#EXP-1765)`, async () => {
    for (const searchable of [false, true]) {
      const { react, solid } = await both({ tree: sel({ triggerVariant: `pill`, searchable, loading: true, value: `sprint` }) })
      expect(solid).toEqual(react)
      expect(react.items).toEqual([])
      const r = await renderReact({ tree: sel({ triggerVariant: `pill`, searchable, loading: true }) })
      const read = () => ({ rows: document.querySelectorAll(`[data-xui-id="s.skeleton"] .xui-Skeleton-row`).length, empty: document.querySelectorAll(`.xui-Select-empty`).length, search: document.querySelectorAll(`.xui-Select-searchfield`).length })
      let reactDom: ReturnType<typeof read>
      try {
        await act(async () => {
          openIt(r.root)
          await settle()
        })
        reactDom = read()
      } finally {
        r.cleanup()
      }
      const so = await renderSolidSurface({ tree: sel({ triggerVariant: `pill`, searchable, loading: true }) })
      try {
        openIt(so.root)
        await settle()
        expect(read()).toEqual(reactDom)
      } finally {
        so.cleanup()
      }
      expect(reactDom).toEqual({ rows: 3, empty: 0, search: searchable ? 1 : 0 })
    }
  })
  it(`a mono option: the label in the mono type, its trailing its own run; searchPlaceholder + searchIcon (#EXP-1765)`, async () => {
    for (const searchable of [false, true]) {
      const tree = sel({ triggerVariant: `pill`, searchable, searchPlaceholder: `Search branches`, value: `dev`, options: [{ label: `main`, value: `main`, trailing: `default`, mono: true }, { label: `dev`, value: `dev`, trailing: `· old` }] })
      const read = () => ({
        items: Array.from(document.querySelectorAll(`.xui-Select-item`)).map((el) => [el.hasAttribute(`data-mono`), el.querySelector(`.xui-Select-trailing`)?.textContent ?? null, el.querySelector(`.xui-Select-trailing`)?.getAttribute(`aria-hidden`) ?? null, el.textContent]),
        placeholder: document.querySelector<HTMLInputElement>(`.xui-Select-searchfield`)?.placeholder ?? null,
        icon: document.querySelector(`.xui-Select-searchbox > svg`)?.getAttribute(`data-xui-part`) ?? null,
      })
      const r = await renderReact({ tree, theme: `exponential` })
      let react: ReturnType<typeof read>
      try {
        await act(async () => {
          openIt(r.root)
          await settle()
        })
        react = read()
      } finally {
        r.cleanup()
      }
      const so = await renderSolidSurface({ tree, theme: `exponential` })
      try {
        openIt(so.root)
        await settle()
        expect(read()).toEqual(react)
      } finally {
        so.cleanup()
      }
      expect(react.items).toEqual([[true, `default`, `true`, `maindefault`], [false, null, null, `dev · old`]])
      expect(react.placeholder).toBe(searchable ? `Search branches` : null)
      expect(react.icon).toBe(searchable ? `Select/searchIcon` : null)
    }
  })
  it(`pill search: Clear search only with text, a press empties the field and keeps focus (#EXP-1765)`, async () => {
    const tree = sel({ triggerVariant: `pill`, searchable: true })
    const flow = async (wrap: (f: () => Promise<void> | void) => Promise<void>, root: Element) => {
      const out: unknown[] = []
      await wrap(async () => {
        openIt(root)
        await settle()
      })
      const field = () => document.querySelector<HTMLInputElement>(`.xui-Select-searchfield`)!
      out.push(document.querySelector(`.xui-Select-clear`) === null)
      await wrap(async () => {
        const f = field()
        // React tracks the value: set it through the prototype's setter.
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, `value`)!.set!.call(f, `Ba`)
        f.dispatchEvent(new Event(`input`, { bubbles: true }))
        await settle()
      })
      const clear = document.querySelector<HTMLButtonElement>(`.xui-Select-clear`)
      out.push(clear?.getAttribute(`aria-label`) ?? null, clear?.style.width ?? null, clear?.querySelector(`svg`)?.getAttribute(`data-slot`) ?? null, clear?.querySelector(`svg`)?.getAttribute(`width`) ?? null, document.querySelectorAll(`.xui-Select-item`).length)
      await wrap(async () => {
        clear!.dispatchEvent(new MouseEvent(`mousedown`, { bubbles: true, cancelable: true }))
        clear!.click()
        await settle()
      })
      out.push(field().value, document.activeElement === field(), document.querySelector(`.xui-Select-clear`) === null, document.querySelectorAll(`.xui-Select-item`).length)
      return out
    }
    const r = await renderReact({ tree, theme: `exponential` })
    let react: unknown[]
    try {
      react = await flow((f) => act(async () => void (await f())), r.root)
    } finally {
      r.cleanup()
    }
    const so = await renderSolidSurface({ tree, theme: `exponential` })
    try {
      expect(await flow(async (f) => void (await f()), so.root)).toEqual(react)
    } finally {
      so.cleanup()
    }
    expect(react).toEqual([true, `Clear search`, `20px`, `Select.clear`, `12`, 1, ``, true, true, 3])
  })
  it(`a loading Select still opens from the pointer (#EXP-1765)`, async () => {
    for (const searchable of [false, true]) {
      const tree = sel({ triggerVariant: `pill`, searchable, loading: true })
      const read = (root: Element) => [root.querySelector(`.xui-Select-trigger`)!.getAttribute(`aria-expanded`), document.querySelectorAll(`[data-xui-id="s.skeleton"] .xui-Skeleton-row`).length]
      const r = await renderReact({ tree })
      let react: unknown[]
      try {
        await act(async () => {
          pointerOpen(r.root)
          await settle()
        })
        react = read(r.root)
      } finally {
        r.cleanup()
      }
      const so = await renderSolidSurface({ tree })
      try {
        pointerOpen(so.root)
        await settle()
        expect(read(so.root)).toEqual(react)
      } finally {
        so.cleanup()
      }
      expect(react).toEqual([`true`, 3])
    }
  })
  it(`multiple, nothing chosen: no cursor until the arrows reach for the list`, async () => {
    const { react, solid } = await both({ tree: sel({ multiple: true, value: [] }) })
    expect(solid).toEqual(react)
    expect(react.items).toEqual([[null, false], [null, false], [`disabled`, false]])
  })
})
