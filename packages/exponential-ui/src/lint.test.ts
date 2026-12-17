import { describe, expect, test } from "bun:test"
import { isIconOnlyButton, lintSurface } from "./lint"
import type { NestedNode } from "./types"

const button = (id: string, props: Record<string, unknown>): NestedNode => ({ id, component: `Button`, props })

describe(`lintSurface (#EDE-297)`, () => {
  test(`an icon-only Button without a Tooltip warns`, () => {
    const root: NestedNode = { id: `root`, component: `Stack`, children: [button(`close`, { label: `Close`, icon: `ui-close`, size: `icon` }), button(`add`, { icon: `ui-add` })] }
    expect(lintSurface(root).map((w) => [w.id, w.code])).toEqual([[`close`, `ICON_BUTTON_NO_TOOLTIP`], [`add`, `ICON_BUTTON_NO_TOOLTIP`]])
  })
  test(`a Tooltip around it, at any depth, or a labelled Button: no warning`, () => {
    const root: NestedNode = {
      id: `root`,
      component: `Stack`,
      children: [
        { id: `tip`, component: `Tooltip`, props: { content: `Close` }, children: [button(`close`, { label: `Close`, icon: `ui-close`, size: `icon` })] },
        { id: `menu_tip`, component: `Tooltip`, props: { content: `Power` }, children: [{ id: `menu`, component: `Menu`, props: { items: [] }, children: [button(`power`, { label: `Power`, icon: `ede-power`, size: `icon` })] }] },
        { id: `row`, component: `Row`, props: { title: `Drive` }, slots: { trailing: { id: `eject_tip`, component: `Tooltip`, props: { content: `Eject` }, children: [button(`eject`, { label: `Eject`, icon: `upload`, size: `icon` })] } } },
        button(`save`, { label: `Save`, icon: `ui-check` }),
        button(`plain`, { label: `Cancel` }),
      ],
    }
    expect(lintSurface(root)).toEqual([])
  })
  test(`a slot's icon Button counts too`, () => {
    const root: NestedNode = { id: `row`, component: `Row`, props: { title: `Job` }, slots: { trailing: button(`cancel`, { label: `Cancel`, icon: `ui-close`, size: `icon-xs` }) } }
    expect(lintSurface(root).map((w) => w.id)).toEqual([`cancel`])
  })
  test(`isIconOnlyButton`, () => {
    expect(isIconOnlyButton(button(`a`, { label: `Go`, icon: `ui-add`, size: `sm` }))).toBe(false)
    expect(isIconOnlyButton(button(`b`, { label: ``, icon: `ui-add` }))).toBe(true)
    expect(isIconOnlyButton({ id: `c`, component: `Link`, props: { icon: `ui-add` } })).toBe(false)
  })
})
