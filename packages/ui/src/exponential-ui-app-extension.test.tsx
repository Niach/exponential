import { fireEvent, render } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"
import { reduceSurface, type FlatComponent } from "@exponential_app/eui"
import { ExponentialSurface } from "@exponential_app/eui-react"
import { appExtensionCatalog, appReactExtension } from "./exponential-ui-app-extension"

// VAPP-102: the app's components paint the extension's row natives.
const paint = (components: FlatComponent[], onAction = vi.fn()) => {
  const { root, templates, issues } = reduceSurface(components, {
    catalogId: appExtensionCatalog.id,
    extensions: [appExtensionCatalog],
  })
  expect(issues).toEqual([])
  const view = render(
    <ExponentialSurface root={root} templates={templates} extensions={[appReactExtension]} host={{ onAction }} theme="exponential" mode="dark" />
  )
  return { ...view, onAction }
}

describe(`the app extension painters`, () => {
  it(`LiveDot and IconDisc are the app's two painted natives`, () => {
    expect(Object.keys(appReactExtension.components ?? {}).sort()).toEqual([`IconDisc`, `LiveDot`])
    const { container } = paint([
      { id: `root`, component: `Stack`, children: [`dot`, `disc`] } as FlatComponent,
      { id: `dot`, component: `LiveDot`, tone: `live`, label: `Running` } as FlatComponent,
      { id: `disc`, component: `IconDisc`, icon: `nav-devices` } as FlatComponent,
    ])
    expect(container.textContent).not.toContain(`LiveDot`)
    expect(container.querySelector(`svg`)).toBeTruthy()
  })
})

// #FEED-325: the rest are macros the core paints (so every client draws them).
describe(`the app extension macros`, () => {
  it(`SessionRow is a Row and emits press`, () => {
    const { container, onAction } = paint([
      { id: `root`, component: `SessionRow`, title: `Batch runs`, identifier: `EXP-874`, caption: `In review`, agent: `claude`, markState: `review`, size: `big`, on: { press: { event: { name: `open` } } } } as FlatComponent,
    ])
    expect(container.textContent).toContain(`EXP-874`)
    expect(container.textContent).toContain(`In review`)
    fireEvent.click(container.querySelector(`[role="button"], button`)!)
    expect(onAction).toHaveBeenCalled()
  })

  it(`StackRail = its PrRows over the base-branch row`, () => {
    const { container } = paint([
      { id: `root`, component: `StackRail`, baseBranch: `master`, children: [`a`, `b`] } as FlatComponent,
      { id: `a`, component: `PrRow`, identifier: `EXP-2`, title: `Top`, word: `stack` } as FlatComponent,
      { id: `b`, component: `PrRow`, identifier: `EXP-1`, title: `Bottom`, state: `current` } as FlatComponent,
    ])
    const text = container.textContent ?? ``
    expect(text.indexOf(`Top`)).toBeLessThan(text.indexOf(`Bottom`))
    expect(text.indexOf(`Bottom`)).toBeLessThan(text.indexOf(`master`))
    expect(text).toContain(`stack`)
  })

  it(`RunStatusRow, DiffCounts, DiffFileRow, Diff and ResultTile draw their text`, () => {
    const { container } = paint([
      { id: `root`, component: `Stack`, children: [`run`, `counts`, `file`, `diff`, `result`] } as FlatComponent,
      { id: `run`, component: `RunStatusRow`, caption: `Working`, toolLine: `Edit a.ts`, tone: `emerald` } as FlatComponent,
      { id: `counts`, component: `DiffCounts`, additions: 12, deletions: 2 } as FlatComponent,
      { id: `file`, component: `DiffFileRow`, path: `src/a.ts`, additions: 1, deletions: 0, status: `deleted` } as FlatComponent,
      { id: `diff`, component: `Diff`, path: `src/reducer.ts`, patch: `@@ -1 +1 @@\n-a\n+b` } as FlatComponent,
      { id: `result`, component: `ResultTile`, kind: `text`, label: `Summary`, text: `All **green**` } as FlatComponent,
    ])
    const text = container.textContent ?? ``
    for (const part of [`Working`, `Edit a.ts`, `+12`, `−2`, `src/a.ts`, `src/reducer.ts`, `Summary`, `green`]) expect(text).toContain(part)
    expect(text).not.toMatch(/Unknown component|RunStatusRow|DiffFileRow|ResultTile/)
  })

  // #EXP-2918: `Diff` is the core's since #EDE-358, without the macro's
  // `additions` / `deletions` / `collapsed`: a saved surface that still sends
  // them is reported, and draws its diff all the same.
  it(`a Diff saved with the old macro's props still draws`, () => {
    const { root, templates, issues } = reduceSurface(
      [{ id: `root`, component: `Diff`, path: `src/reducer.ts`, patch: `@@ -1 +1 @@\n-before\n+after`, additions: 1, deletions: 1, collapsed: false } as FlatComponent],
      { catalogId: appExtensionCatalog.id, extensions: [appExtensionCatalog] }
    )
    expect(issues.map((issue) => issue.code)).toContain(`VALIDATION_FAILED`)
    const { container } = render(
      <ExponentialSurface root={root} templates={templates} extensions={[appReactExtension]} host={{ onAction: vi.fn() }} theme="exponential" mode="dark" />
    )
    for (const part of [`src/reducer.ts`, `before`, `after`]) expect(container.textContent).toContain(part)
  })
})
