import {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ComponentType,
  type CSSProperties,
  type ReactNode,
} from "react"
import { SEMANTIC_ICONS, type IconConcept, type IconName } from "@exp/icons"
import { DEFAULT_THEME_ID, type NestedNode } from "@exponential_app/eui"
import { ExponentialSurface, useSurface, type HostPlugin, type IconMap } from "@exponential_app/eui-react"
import { BOARD_ICON_COMPONENTS } from "./board-icons"
import { cn } from "./cn"
import { ExponentialLogo } from "./exponential-logo"
import { ICON_COMPONENTS } from "./icons.generated"
import { useColorMode } from "./color-mode"

// #EXP-2696: THE genUI Tabs on the web, hosted like the app's
// `genui-select.tsx` hosts the Select: the host hands in the headers and the value and gets the
// picked value back. ONE Tabs for every app tab bar: `pill` (the default),
// `quiet`, `strip` (flat tabs, `+N` overflow, drag reorder); `count`,
// `fill`, `closable`, `addable`; `separatorBefore` draws the catalog's
// divider, `iconColor` tints a glyph; the indicator slides across the row.
// Header only: the panels stay the host's own content.
//
// Host hooks (no catalog props): `glyphs` = the host's own glyph per icon
// name (a live status mark), `testId` stamped on a tab's header, every
// header carries `data-value` (a press on the ACTIVE tab, a middle click, a
// context menu read it) and the tab's `attrs`, `newTestId` on the +, `strict` = the host's value wins (a press it does
// not take snaps back).

export type GenuiTabsVariant = `quiet` | `pill` | `strip`

export interface GenuiTab {
  value: string
  label: string
  /** An icon name (a concept, a registry or board icon name, a `glyphs` key). */
  icon?: string
  /** Tints the icon only (an agent's colour). */
  iconColor?: string
  /** A divider stands before it. */
  separatorBefore?: boolean
  /** The count after the label (muted). */
  count?: number
  /** Muted and refuses presses (the catalog's `tab.disabled`). */
  disabled?: boolean
  /** Stamped on the tab's header as `data-testid`. */
  testId?: string
  /** More `data-*` stamped on the tab's header (a `menuProps` target). */
  attrs?: Readonly<Record<`data-${string}`, string>>
}

export interface GenuiTabsProps {
  /** One per mounted tabs (the surface's id). */
  surfaceId: string
  tabs: readonly GenuiTab[]
  /** The active tab; a value that is no tab = none selected. */
  value: string
  variant?: GenuiTabsVariant
  onChange: (value: string) => void
  /** Headers span the width. */
  fill?: boolean
  /** A close glyph per tab (`hover`: only while its tab is hovered/focused). */
  closable?: `hover` | `always`
  onClose?: (value: string) => void
  /** The + after the last tab; `anchor` = its box (the host's menu opens there). */
  onNew?: (anchor: DOMRect | null) => void
  /** A strip's drag / keyboard reorder: the tab values in their new order. */
  onReorder?: (order: string[]) => void
  /** A strip's `+N`: the folded tabs' values and the button's box. */
  onMore?: (values: string[], anchor: DOMRect | null) => void
  /** The host's own glyphs by icon name (a tab's `icon` names one). */
  glyphs?: Readonly<Record<string, ReactNode>>
  /** The host's value wins: a press it does not adopt snaps back. */
  strict?: boolean
  /** Stamped on the + as `data-testid`. */
  newTestId?: string
  /** A press on the tab that was ALREADY active (no `change`). */
  onReselect?: (value: string) => void
  className?: string
  "data-testid"?: string
}

export function GenuiTabs({ className, glyphs, newTestId, onReselect, ...rest }: GenuiTabsProps) {
  const box = useRef<HTMLDivElement>(null)
  useTabStamps(box, rest.surfaceId, rest.tabs, newTestId)
  // Was the header under the press already the selected one (read before
  // the press selects it)?
  const pressedActive = useRef(false)
  const headerOf = (target: EventTarget) => (target as HTMLElement).closest?.<HTMLElement>(`[role="tab"][data-value]`) ?? null
  return (
    // A surface is an inline-size container (intrinsic width 0): here the
    // row is as wide as its tabs (`fill`: as wide as its box).
    <div
      ref={box}
      role="presentation"
      data-testid={rest[`data-testid`]}
      onMouseDownCapture={(event) => {
        pressedActive.current = headerOf(event.target)?.getAttribute(`aria-selected`) === `true`
      }}
      onClick={(event) => {
        const header = headerOf(event.target)
        if (!header || !onReselect) return
        // A keyboard press (no mousedown) lands on the tab it focused.
        const active = event.detail === 0 ? header.getAttribute(`aria-selected`) === `true` : pressedActive.current
        pressedActive.current = false
        const value = header.getAttribute(`data-value`)
        if (active && value) onReselect(value)
      }}
      className={cn(
        `flex min-w-0 items-center [&_.xui-container]:![container-type:normal]`,
        rest.fill || rest.variant === `strip` ? `w-full [&>*]:min-w-0 [&>*]:flex-1` : `shrink-0`,
        className
      )}
    >
      <GlyphsContext.Provider value={glyphs ?? NO_GLYPHS}>
        <TabsSurface {...rest} box={box} />
      </GlyphsContext.Provider>
    </div>
  )
}

const CHANGE = `genui-tabs-change`
const CLOSE = `genui-tabs-close`
const NEW = `genui-tabs-new`
const REORDER = `genui-tabs-reorder`
const MORE = `genui-tabs-more`

/** The Assistant's tab glyph: THE brand mark (agent-settings.json
 *  `assistant`: never its stored icon), in the tab's own colour. */
export const ASSISTANT_MARK_ICON = `exp-assistant-mark`
function AssistantMarkGlyph({ className, style }: { className?: string; style?: CSSProperties }) {
  return (
    <span aria-hidden className={className} style={{ display: `inline-flex`, ...style }}>
      <ExponentialLogo variant="light" size={16} className="size-full" />
    </span>
  )
}

const NO_GLYPHS: Readonly<Record<string, ReactNode>> = {}
const GlyphsContext = createContext<Readonly<Record<string, ReactNode>>>(NO_GLYPHS)

/** One stable component per host glyph name: it reads the glyph live. */
type GlyphProps = { className?: string; style?: CSSProperties; width?: number | string; height?: number | string }
const glyphComponents = new Map<string, ComponentType<GlyphProps>>()
function hostGlyph(name: string): ComponentType<GlyphProps> {
  let found = glyphComponents.get(name)
  if (!found) {
    found = function HostGlyph({ className, style, width, height }: GlyphProps) {
      const node = useContext(GlyphsContext)[name]
      return (
        <span
          aria-hidden
          className={className}
          style={{ display: `inline-flex`, alignItems: `center`, justifyContent: `center`, width, height, ...style }}
        >
          {node}
        </span>
      )
    }
    glyphComponents.set(name, found)
  }
  return found
}

/** The app's icons (a concept id or a raw registry name, like the app's
 *  `exponentialUiIcons`) plus the board / agent glyph names (`agentGlyph`)
 *  and the host glyphs (`glyphs`, read live off the context). */
const hostIcons = (name: string): unknown => ICON_COMPONENTS[((SEMANTIC_ICONS[name as IconConcept] as IconName | undefined) ?? name) as IconName]
const tabIcons = (glyphNames: () => Readonly<Record<string, ReactNode>>) =>
  ((name: string) =>
    name === ASSISTANT_MARK_ICON
      ? AssistantMarkGlyph
      : name in glyphNames()
        ? hostGlyph(name)
        : (hostIcons(name) ?? (BOARD_ICON_COMPONENTS as Record<string, unknown>)[name])) as IconMap

/** A tab glyph by name outside a Tabs (the agent and device menus). */
export const genuiTabIcons: IconMap = tabIcons(() => NO_GLYPHS)

/** Sets (or, null, removes) one attribute only when it differs. */
function setAttr(el: HTMLElement, name: string, value: string | null | undefined) {
  if (value === null || value === undefined) {
    if (el.hasAttribute(name)) el.removeAttribute(name)
  } else if (el.getAttribute(name) !== value) el.setAttribute(name, value)
}

/** The headers' `data-value`, `data-testid` and `attrs` (+ the +'s test
 *  id), stamped after every paint and whenever the surface re-renders its
 *  headers on its own. */
function useTabStamps(box: { current: HTMLElement | null }, surfaceId: string, tabs: readonly GenuiTab[], newTestId: string | undefined) {
  const tabsRef = useRef(tabs)
  tabsRef.current = tabs
  const newIdRef = useRef(newTestId)
  newIdRef.current = newTestId
  const stamp = () => {
    const el = box.current
    if (!el) return
    const add = el.querySelector<HTMLElement>(`[data-xui-part="Tabs/new"]`)
    if (add) setAttr(add, `data-testid`, newIdRef.current)
    const list = tabsRef.current
    for (const header of el.querySelectorAll<HTMLElement>(`[data-xui-part="Tabs/tab"]`)) {
      const id = header.getAttribute(`data-xui-id`) ?? ``
      const i = Number(id.slice(id.lastIndexOf(`.`) + 1))
      const tab = id.startsWith(`${surfaceId}.`) && Number.isInteger(i) ? list[i] : undefined
      if (!tab) continue
      setAttr(header, `data-value`, tab.value)
      setAttr(header, `data-testid`, tab.testId)
      for (const [name, value] of Object.entries(tab.attrs ?? {})) setAttr(header, name, value)
    }
  }
  const stampRef = useRef(stamp)
  stampRef.current = stamp
  useLayoutEffect(() => stampRef.current())
  useEffect(() => {
    const el = box.current
    if (!el || typeof MutationObserver === `undefined`) return
    const observer = new MutationObserver(() => stampRef.current())
    observer.observe(el, { childList: true, subtree: true })
    return () => observer.disconnect()
  }, [box])
}

function TabsSurface({
  surfaceId,
  tabs,
  value,
  variant = `pill`,
  onChange,
  fill = false,
  closable,
  onClose,
  onNew,
  onReorder,
  onMore,
  strict = false,
  box,
}: Omit<GenuiTabsProps, `className` | `glyphs`> & { box: { current: HTMLElement | null } }) {
  const glyphs = useContext(GlyphsContext)
  // `strict`: a press the host did not adopt remounts the surface on its value.
  const [epoch, setEpoch] = useState(0)
  const tree = useMemo<NestedNode>(
    () => ({
      id: `${surfaceId}-root`,
      component: `Box`,
      style: { display: `flex`, flexDirection: `row`, minWidth: 0 },
      children: [
        {
          id: surfaceId,
          component: `Tabs`,
          ...(fill || variant === `strip` ? { style: { flexGrow: 1, minWidth: 0 } } : {}),
          props: {
            variant,
            value,
            ...(fill ? { fill: true } : {}),
            ...(closable ? { closable } : {}),
            ...(onNew ? { addable: true } : {}),
            tabs: tabs.map((tab) => ({
              value: tab.value,
              label: tab.label,
              ...(tab.icon ? { icon: tab.icon } : {}),
              ...(tab.iconColor ? { iconColor: tab.iconColor } : {}),
              ...(tab.separatorBefore ? { separatorBefore: true } : {}),
              ...(tab.count !== undefined ? { count: tab.count } : {}),
              ...(tab.disabled ? { disabled: true } : {}),
            })),
          },
          on: {
            change: { event: { name: CHANGE } },
            close: { event: { name: CLOSE } },
            new: { event: { name: NEW } },
            reorder: { event: { name: REORDER } },
            more: { event: { name: MORE } },
          },
        },
      ],
    }),
    // `tabs` and the handlers' presence are compared by value.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [surfaceId, variant, value, fill, closable, Boolean(onNew), JSON.stringify(tabs.map(({ testId: _, attrs: __, ...tab }) => tab))]
  )
  const surface = useSurface({ surfaceId, initial: tree, data: {} })
  const { setNested } = surface
  const painted = useRef(tree)
  useEffect(() => {
    if (painted.current === tree) return
    painted.current = tree
    setNested(tree)
  }, [setNested, tree])
  const glyphsRef = useRef(glyphs)
  glyphsRef.current = glyphs
  const live = useRef({ onChange, onClose, onNew, onReorder, onMore, tabs, value, strict })
  live.current = { onChange, onClose, onNew, onReorder, onMore, tabs, value, strict }
  const partBox = (part: string) =>
    box.current?.querySelector<HTMLElement>(`[data-xui-part="Tabs/${part}"]`)?.getBoundingClientRect() ?? null
  const partBoxRef = useRef(partBox)
  partBoxRef.current = partBox
  const host = useMemo<HostPlugin>(
    () => ({
      icons: tabIcons(() => glyphsRef.current),
      onAction: (event) => {
        const on = live.current
        const payload = (event.payload ?? {}) as { value?: unknown; values?: unknown; from?: unknown; to?: unknown }
        switch (event.name) {
          case CHANGE: {
            if (typeof payload.value !== `string`) return
            const picked = payload.value
            on.onChange(picked)
            if (on.strict) {
              setTimeout(() => {
                if (live.current.value !== picked) setEpoch((n) => n + 1)
              }, 0)
            }
            return
          }
          case CLOSE:
            if (typeof payload.value === `string`) on.onClose?.(payload.value)
            return
          case NEW:
            on.onNew?.(partBoxRef.current(`new`))
            return
          case MORE:
            if (Array.isArray(payload.values)) on.onMore?.(payload.values.filter((v): v is string => typeof v === `string`), partBoxRef.current(`more`))
            return
          case REORDER: {
            const { from, to } = payload
            if (typeof from !== `number` || typeof to !== `number`) return
            const order = on.tabs.map((tab) => tab.value)
            const [moved] = order.splice(from, 1)
            if (moved === undefined) return
            order.splice(to, 0, moved)
            on.onReorder?.(order)
            return
          }
        }
      },
    }),
    []
  )
  return <ExponentialSurface key={epoch} surface={surface} host={host} theme={DEFAULT_THEME_ID} mode={useColorMode()} width="auto" />
}
