// VAPP-87 + round 1 + round 3: Tabs, Segmented (was ToggleGroup), Accordion — Radix behaviour (roving
// tab stop, arrows wrap, Home/End: a11y.json), recipe paint, a bound
// `value` written through (multiple = comma-joined when it came as a
// string, an array when it came as one).

import { Fragment, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type Ref } from "react"
import { useBoundState } from "./bound"
import { Accordion as AccordionPrimitive, Tabs as TabsPrimitive, ToggleGroup as ToggleGroupPrimitive } from "radix-ui"
import { useSurfaceContext } from "../context"
import { IconGlyph } from "../icons"
import type { NativeProps } from "../node-view"
import { NodeView } from "../node-view"
import { bool, BuiltinIcon, num, str, useParts, type PartFn, objects } from "./shared"
import { attachSlidingIndicator, indicatorAttrs, isReorderKey, propColor, segmentedBadge, startStripDrag, startTabSwipe, stripFit, stripKeyMove, tabPage, tabPageStyle, type SlidingIndicator, type TabSwipeDrag } from "@exponential_app/eui/web"

interface Tab {
  label: string
  value: string
  icon?: string
  count?: number
  /** #EXP-2696: the icon's tint (`$color.<name>` or a bound host colour). */
  iconColor?: string
  /** #EXP-2696: the `separator` part before this tab (no tab, no focus stop). */
  separatorBefore?: boolean
  /** #EXP-2696: muted, refuses presses and focus. */
  disabled?: boolean
}

/** #EXP-2696 (round-10 contract §2): THE sliding `indicator` of a Tabs list
 *  or a single Segmented (`@exponential_app/eui/web` sliding-indicator): ONE
 *  element behind the headers placed on the selected one's box after every
 *  render and every resize, sliding there over `$motion.standard`; a swipe's
 *  `drag` carries it with no transition. `layout` re-attaches it when the
 *  list element changes (a variant swap). */
function useSlidingIndicator(on: boolean, layout: string, active: number, drag: TabSwipeDrag | null, rtl: boolean) {
  const ctx = useSurfaceContext()
  const list = useRef<HTMLDivElement | null>(null)
  const indicator = useRef<HTMLDivElement | null>(null)
  const headers = useRef(new Map<number, HTMLElement>())
  const state = useRef({ active, drag, rtl, reduced: ctx.reducedMotion })
  state.current = { active, drag, rtl, reduced: ctx.reducedMotion }
  const ctl = useRef<SlidingIndicator | null>(null)
  useLayoutEffect(() => {
    const el = list.current
    const ind = indicator.current
    if (!on || !el || !ind) return
    const c = attachSlidingIndicator(el, ind, {
      headers: () => {
        const out: (HTMLElement | undefined)[] = []
        for (const [i, h] of headers.current) out[i] = h
        return out
      },
      active: () => state.current.active,
      drag: () => state.current.drag,
      rtl: () => state.current.rtl,
      reduced: () => state.current.reduced,
    })
    ctl.current = c
    return () => {
      c.dispose()
      ctl.current = null
    }
  }, [on, layout])
  useLayoutEffect(() => ctl.current?.sync())
  return {
    list,
    indicator,
    header: (i: number) => (el: HTMLElement | null) => {
      if (el) headers.current.set(i, el)
      else headers.current.delete(i)
    },
  }
}

/** The tab's glyph, `iconColor` tinting the icon only. */
function TabIcon({ tab }: { tab: Tab }) {
  const ctx = useSurfaceContext()
  if (!tab.icon) return null
  const color = propColor(tab.iconColor)
  return <IconGlyph icons={ctx.host.icons} name={tab.icon} className="xui-icon" width={16} height={16} style={color ? { color } : undefined} />
}

/** VAPP-279: a `strip` Tabs' state: the strip order (the live drag
 *  preview), the fit (`stripFit` after every layout change: the folded
 *  tabs stay laid out, out of flow, so their widths keep feeding it), the
 *  reorder drag and the keyboard move (`@exponential_app/eui/web`
 *  tabs-strip, the core's `surface/tabs.rs` twin). */
function useTabStrip(tabs: Tab[], value: string, rtl: boolean, on: boolean, emit: NativeProps[`emit`]) {
  const n = tabs.length
  const [preview, setPreview] = useState<number[] | null>(null)
  const [fit, setFit] = useState<number[] | null>(null)
  const list = useRef<HTMLDivElement | null>(null)
  const more = useRef<HTMLButtonElement | null>(null)
  const add = useRef<HTMLButtonElement | null>(null)
  const items = useRef(new Map<number, HTMLElement>())
  const order = preview && preview.length === n ? preview : tabs.map((_, i) => i)
  const shown = (i: number) => fit === null || fit.includes(i)
  const slots = order.filter(shown)
  const hidden = tabs.map((_, i) => i).filter((i) => !shown(i))
  const active = order.findIndex((i) => tabs[i]?.value === value)
  const refit = () => {
    const el = list.current
    if (!el || preview) return
    const els = order.map((i) => items.current.get(i)).filter((x): x is HTMLElement => Boolean(x))
    if (els.length !== order.length) return
    const visible = stripFit(el, els, more.current, add.current, active < 0 ? null : active).map((k) => order[k]!).sort((a, b) => a - b)
    const next = visible.length === n ? null : visible
    setFit((cur) => (cur === next || (cur && next && cur.length === next.length && cur.every((x, k) => x === next[k])) ? cur : next))
  }
  const refitRef = useRef(refit)
  refitRef.current = refit
  useLayoutEffect(() => {
    if (on) refitRef.current()
  })
  useLayoutEffect(() => {
    const el = list.current
    if (!on || !el || typeof ResizeObserver === `undefined`) return
    const observer = new ResizeObserver(() => refitRef.current())
    observer.observe(el)
    return () => observer.disconnect()
  }, [on])
  const fire = (move: { from: number; to: number } | null) => {
    if (move) void emit(`reorder`, { from: move.from, to: move.to, value: tabs[move.from]?.value ?? null })
  }
  return {
    on,
    order,
    hidden,
    shown,
    list,
    more,
    add,
    item: (i: number) => (el: HTMLElement | null) => {
      if (el) items.current.set(i, el)
      else items.current.delete(i)
    },
    pointerDown: (e: PointerEvent, el: HTMLElement, i: number) =>
      startStripDrag(e, el, i, () => ({ order, slots, item: (k) => items.current.get(k) ?? null, rtl }), { preview: setPreview, drop: fire }),
    keyDown: (e: ReactKeyboardEvent, i: number) => {
      if (!isReorderKey(e)) return
      e.preventDefault()
      e.stopPropagation()
      fire(stripKeyMove(slots, i, e.key, rtl))
    },
  }
}

/** FEED-200: a `swipeable` Tabs' pager (`@exponential_app/eui/web`
 *  tabs-swipe, the core's `tab_pages` / `tab_swipe` twin): the live drag
 *  (the sliding indicator follows it); a settle selects like a header press. */
function useTabSwipe(on: boolean, tabs: Tab[], value: string, rtl: boolean, select: (value: string) => void) {
  const [drag, setDrag] = useState<TabSwipeDrag | null>(null)
  const active = Math.max(0, tabs.findIndex((t) => t.value === value))
  return {
    on,
    drag,
    active,
    pointerDown: (e: PointerEvent, pager: HTMLElement) =>
      startTabSwipe(e, pager, () => ({ index: active, count: tabs.length, rtl }), {
        drag: setDrag,
        settle: (i) => {
          const next = tabs[i]?.value
          if (next !== undefined) select(next)
        },
      }),
  }
}

type TabSwipe = ReturnType<typeof useTabSwipe>

/** The `indicator` wears the selected header's recipe (`tab`, `item` on a
 *  strip, a Segmented `item`) so every theme paints it like that header. */
const indicatorPart = (part: PartFn, component: string, header: `tab` | `item`): Record<string, string> => indicatorAttrs(part(`indicator`, `selected`) as Record<string, string>, component, header)

/** The panels: only the ACTIVE one is placed (`<id>.content`); the others
 *  are hidden, but a swipeable Tabs draws the active one's neighbours
 *  (inert, out of flow) inside the clipping `pager`. */
function TabPanels({ node, tabs, value, part, swipe, rtl }: { node: NativeProps[`node`]; tabs: Tab[]; value: string; part: PartFn; swipe: TabSwipe; rtl: boolean }) {
  // #EXP-2696: header only (no children) = no content part at all.
  if (node.children.length === 0) return null
  const panels = tabs.map((tab, i) => {
    const attrs = part(`content`) as Record<string, string>
    if (tab.value !== value) delete attrs[`data-xui-id`]
    const side = swipe.on ? tabPage(i, swipe.active) : null
    if (side === null) {
      return (
        <TabsPrimitive.Content key={tab.value} value={tab.value} {...attrs}>
          {node.children[i] ? <NodeView node={node.children[i]} /> : null}
        </TabsPrimitive.Content>
      )
    }
    const page = side === 0 ? {} : { forceMount: true as const, "data-xui-page": side < 0 ? `prev` : `next`, "aria-hidden": true, inert: true }
    return (
      <TabsPrimitive.Content key={tab.value} value={tab.value} {...attrs} {...page} style={tabPageStyle(side, swipe.drag, rtl)}>
        {node.children[i] ? <NodeView node={node.children[i]} /> : null}
      </TabsPrimitive.Content>
    )
  })
  if (!swipe.on) return <>{panels}</>
  return (
    <div className="xui-Tabs-pager" onPointerDown={(e) => swipe.pointerDown(e.nativeEvent, e.currentTarget)}>
      {panels}
    </div>
  )
}

export function TabsNative({ node, props, rootProps, emit, scope }: NativeProps) {
  const ctx = useSurfaceContext()
  const part = useParts(node, props)
  const tabs = objects<Tab>(props.tabs)
  const external = str(props.value) || tabs[0]?.value || ``
  const [value, setValue] = useBoundState(node, scope, `value`, external)
  const fill = bool(props.fill)
  // EXP-1259: the close glyph per tab (`closable`; `hover` = only while its
  // tab or itself is hovered or keyboard-focused: the tab LENDS it those
  // states) and the + after the last tab (`addable`).
  const closable = props.closable === `hover` || props.closable === `always`
  const [lent, setLent] = useState<{ index: number; state: `hover` | `focus` } | null>(null)
  const lend = (index: number, state: `hover` | `focus` | null) => setLent((cur) => (state ? { index, state } : cur?.index === index ? null : cur))
  const lending = closable && props.closable === `hover`
  const strip = useTabStrip(tabs, value, ctx.direction === `rtl`, props.variant === `strip`, emit)
  const rtl = ctx.direction === `rtl`
  const select = (next: string) => {
    setValue(next)
    void emit(`change`, { value: next }, { value: next })
  }
  const swipe = useTabSwipe(bool(props.swipeable), tabs, value, rtl, select)
  const active = tabs.findIndex((t) => t.value === value)
  const slide = useSlidingIndicator(true, strip.on ? `strip` : `tabs`, active, swipe.on ? swipe.drag : null, rtl)
  const separator = (tab: Tab) => (bool(tab.separatorBefore) ? <div {...(part(`separator`) as Record<string, string>)} aria-hidden="true" /> : null)
  if (strip.on) {
    const tabOf = (i: number) => tabs[i]!
    return (
      <TabsPrimitive.Root
        {...(rootProps as Record<string, unknown>)}
        value={value}
        onValueChange={select}
        orientation="horizontal"
        activationMode="automatic"
        dir={ctx.direction}
      >
        <TabsPrimitive.List
          ref={(el: HTMLDivElement | null) => {
            strip.list.current = el
            slide.list.current = el
          }}
          {...(part(`list`) as Record<string, string>)}
          data-xui-swipe={swipe.on ? `` : undefined}
          loop
        >
          <div ref={slide.indicator} {...indicatorPart(part, `Tabs`, `item`)} />
          {strip.order.map((i) => {
            const tab = tabOf(i)
            const selected = tab.value === value
            const folded = !strip.shown(i)
            return (
              <Fragment key={tab.value}>
              {separator(tab)}
              <div
                ref={(el) => {
                  strip.item(i)(el)
                  slide.header(i)(el)
                }}
                {...(part.at(`item`, i, selected && `selected`) as Record<string, string>)}
                data-folded={folded ? `` : undefined}
              >
                <TabsPrimitive.Trigger
                  value={tab.value}
                  disabled={folded || tab.disabled === true}
                  {...(part.at(`tab`, i, selected && `selected`, tab.disabled === true && `disabled`) as Record<string, string>)}
                  onPointerEnter={lending ? () => lend(i, `hover`) : undefined}
                  onPointerLeave={lending ? () => lend(i, null) : undefined}
                  onFocus={lending ? (e) => (e.currentTarget.matches(`:focus-visible`) ? lend(i, `focus`) : undefined) : undefined}
                  onBlur={lending ? () => lend(i, null) : undefined}
                  onPointerDown={(e) => strip.pointerDown(e.nativeEvent, e.currentTarget, i)}
                  onKeyDown={(e) => strip.keyDown(e, i)}
                >
                  <span className="xui-Tabs-tab-body">
                    <TabIcon tab={tab} />
                    <span>{str(tab.label)}</span>
                    {tab.count !== undefined ? <span data-count="">{ctx.formatter.number(num(tab.count))}</span> : null}
                  </span>
                </TabsPrimitive.Trigger>
                {closable ? (
                  <button
                    type="button"
                    {...(part.at(`close`, i, lent?.index === i && lent.state) as Record<string, string>)}
                    aria-label={ctx.t(`closeTab`, { name: str(tab.label) })}
                    tabIndex={folded ? -1 : undefined}
                    onPointerEnter={lending ? () => lend(i, `hover`) : undefined}
                    onPointerLeave={lending ? () => lend(i, null) : undefined}
                    onClick={() => void emit(`close`, { value: tab.value })}
                  >
                    <BuiltinIcon slot="Tabs.close" />
                  </button>
                ) : null}
              </div>
              </Fragment>
            )
          })}
          <button
            type="button"
            ref={strip.more}
            {...(part(`more`) as Record<string, string>)}
            data-folded={strip.hidden.length === 0 ? `` : undefined}
            tabIndex={strip.hidden.length === 0 ? -1 : undefined}
            aria-label={ctx.t(`moreTabs`, { count: String(strip.hidden.length) })}
            onClick={() => void emit(`more`, { values: strip.hidden.map((i) => tabOf(i).value) })}
          >
            {ctx.t(`morePictures`, { count: String(strip.hidden.length) })}
          </button>
          {bool(props.addable) ? (
            <button type="button" ref={strip.add} {...(part(`new`) as Record<string, string>)} aria-label={ctx.t(`newTab`)} onClick={() => void emit(`new`)}>
              <BuiltinIcon slot="Tabs.new" />
            </button>
          ) : null}
        </TabsPrimitive.List>
        <TabPanels node={node} tabs={tabs} value={value} part={part} swipe={swipe} rtl={rtl} />
      </TabsPrimitive.Root>
    )
  }
  return (
    <TabsPrimitive.Root
      {...(rootProps as Record<string, unknown>)}
      value={value}
      onValueChange={select}
      orientation="horizontal"
      activationMode="automatic"
      dir={ctx.direction}
    >
      <TabsPrimitive.List ref={slide.list} {...(part(`list`) as Record<string, string>)} data-fill={fill ? `true` : undefined} data-xui-swipe={swipe.on ? `` : undefined} loop>
        <div ref={slide.indicator} {...indicatorPart(part, `Tabs`, `tab`)} />
        {tabs.map((tab, i) => {
          const selected = tab.value === value
          const trigger = (
            <TabsPrimitive.Trigger
              key={closable || tab.separatorBefore ? undefined : tab.value}
              ref={slide.header(i)}
              value={tab.value}
              disabled={tab.disabled === true}
              {...(part.at(`tab`, i, selected && `selected`, tab.disabled === true && `disabled`) as Record<string, string>)}
              onPointerEnter={lending ? () => lend(i, `hover`) : undefined}
              onPointerLeave={lending ? () => lend(i, null) : undefined}
              onFocus={lending ? (e) => (e.currentTarget.matches(`:focus-visible`) ? lend(i, `focus`) : undefined) : undefined}
              onBlur={lending ? () => lend(i, null) : undefined}
            >
              <span className="xui-Tabs-tab-body">
                <TabIcon tab={tab} />
                <span>{str(tab.label)}</span>
                {tab.count !== undefined ? <span data-count="">{ctx.formatter.number(num(tab.count))}</span> : null}
              </span>
            </TabsPrimitive.Trigger>
          )
          if (!closable && !tab.separatorBefore) return trigger
          if (!closable) return (
            <Fragment key={tab.value}>
              {separator(tab)}
              {trigger}
            </Fragment>
          )
          return (
            <Fragment key={tab.value}>
              {separator(tab)}
              {trigger}
              <button
                type="button"
                {...(part.at(`close`, i, lent?.index === i && lent.state) as Record<string, string>)}
                aria-label={ctx.t(`closeTab`, { name: str(tab.label) })}
                onPointerEnter={lending ? () => lend(i, `hover`) : undefined}
                onPointerLeave={lending ? () => lend(i, null) : undefined}
                onClick={() => void emit(`close`, { value: tab.value })}
              >
                <BuiltinIcon slot="Tabs.close" />
              </button>
            </Fragment>
          )
        })}
        {bool(props.addable) ? (
          <button type="button" {...(part(`new`) as Record<string, string>)} aria-label={ctx.t(`newTab`)} onClick={() => void emit(`new`)}>
            <BuiltinIcon slot="Tabs.new" />
          </button>
        ) : null}
      </TabsPrimitive.List>
      <TabPanels node={node} tabs={tabs} value={value} part={part} swipe={swipe} rtl={rtl} />
    </TabsPrimitive.Root>
  )
}

interface Item {
  label: string
  value: string
  icon?: string
  disabled?: boolean
  /** VAPP-162: a `bar` item's count badge. */
  count?: number
}

const joinLike = (raw: unknown, next: string[]): string | string[] => (Array.isArray(raw) ? next : next.join(`,`))

/** Segmented (round 3): ONE row of segments.
 *  `segmented` (default, the pill track) / `toggles` (bare) / `outline`
 *  (joined) = a Radix ToggleGroup (radiogroup single, toolbar of toggle
 *  buttons multiple; roving tab stop, arrows wrap, Home/End). `bar` = the
 *  full-width bottom destinations: role navigation, each item a column
 *  button (icon above a caption label), the selected one
 *  `aria-current="page"`, the same roving keys. Parts: root, item, icon,
 *  label (the selected state rides every part of the selected item).
 *  VAPP-162 (round-5 contract §3): `orientation: vertical` stacks every
 *  variant top to bottom (ArrowUp/ArrowDown move focus); a vertical `bar`
 *  is THE navigation rail (72 px items). A `bar` item's `count` paints the
 *  `badge` at its icon's top-end corner (`99+` above 99, none at 0) and
 *  reads after the label (`Chats, 3`). */
export function SegmentedNative({ node, props, rootProps, emit, scope }: NativeProps) {
  const ctx = useSurfaceContext()
  const part = useParts(node, props)
  const items = objects<Item>(props.items)
  const variant = str(props.variant, `segmented`)
  const bar = variant === `bar`
  const vertical = props.orientation === `vertical`
  const multiple = !bar && props.type === `multiple`
  const externalRaw = props.value
  const external = multiple ? (Array.isArray(externalRaw) ? externalRaw.map(String) : externalRaw ? String(externalRaw).split(`,`) : []) : str(externalRaw)
  const [value, setBound] = useBoundState<string | string[]>(node, scope, `value`, external)
  const setValue = (next: string | string[]) => setBound(Array.isArray(next) ? (joinLike(externalRaw, next) as string[]) : next)
  const isSelected = (item: Item) => (multiple ? asArray(value).includes(item.value) : value === item.value)
  const content = (item: Item, selected: boolean) => {
    const badge = bar ? segmentedBadge(item.count) : null
    return (
    <>
      {item.icon ? (
        <span {...(part(`icon`, selected && `selected`) as Record<string, string>)} aria-hidden="true">
          <IconGlyph icons={ctx.host.icons} name={item.icon} className="xui-icon" width={bar ? 20 : 16} height={bar ? 20 : 16} />
          {badge ? <span {...(part(`badge`, selected && `selected`) as Record<string, string>)}>{badge}</span> : null}
        </span>
      ) : null}
      {item.label ? <span {...(part(`label`, selected && `selected`) as Record<string, string>)}>{str(item.label)}</span> : null}
    </>
    )
  }
  const rtl = ctx.direction === `rtl`
  // #EXP-2696: a single Segmented slides ONE indicator (a `bar` its own).
  const slide = useSlidingIndicator(!bar && !multiple, variant, multiple ? -1 : items.findIndex((item) => item.value === value), null, rtl)
  if (bar) return <SegmentedBar node={node} rootProps={rootProps} vertical={vertical} items={items} value={value as string} part={part} content={content} onPick={(next) => {
    setValue(next)
    void emit(`change`, { value: next }, { value: next })
  }} />
  const body = items.map((item, i) => {
    const selected = isSelected(item)
    // #EXP-1781: a host's forced `<id>.item.<i>` (the item has no placed id).
    return (
      <ToggleGroupPrimitive.Item key={item.value} ref={multiple ? undefined : slide.header(i)} value={item.value} disabled={bool(item.disabled)} aria-label={item.label ? undefined : item.value} {...(part(`item`, selected && `selected`, bool(item.disabled) && `disabled`, ...part.forced(`${part.domId}.item.${i}`)) as Record<string, string>)}>
        {content(item, selected)}
      </ToggleGroupPrimitive.Item>
    )
  })
  if (multiple) {
    return (
      <ToggleGroupPrimitive.Root
        {...(rootProps as Record<string, unknown>)}
        type="multiple"
        value={Array.isArray(value) ? value : asArray(value)}
        loop
        orientation={vertical ? `vertical` : undefined}
        onValueChange={(next: string[]) => {
          setValue(next)
          void emit(`change`, { value: joinLike(externalRaw, next) }, { value: joinLike(externalRaw, next) })
        }}
        dir={ctx.direction}
      >
        {body}
      </ToggleGroupPrimitive.Root>
    )
  }
  return (
    <ToggleGroupPrimitive.Root
      {...(rootProps as Record<string, unknown>)}
      ref={slide.list}
      type="single"
      value={value as string}
      loop
      orientation={vertical ? `vertical` : undefined}
      onValueChange={(next: string) => {
        if (!next) return
        setValue(next)
        void emit(`change`, { value: next }, { value: next })
      }}
      dir={ctx.direction}
    >
      <div ref={slide.indicator} {...indicatorPart(part, `Segmented`, `item`)} />
      {body}
    </ToggleGroupPrimitive.Root>
  )
}

/** The `bar` variant: a navigation landmark of buttons with ONE roving tab
 *  stop (the selected item, else the first enabled one). */
function SegmentedBar({ rootProps, vertical, items, value, part, content, onPick }: { node: NativeProps[`node`]; rootProps: NativeProps[`rootProps`]; vertical: boolean; items: Item[]; value: string; part: PartFn; content: (item: Item, selected: boolean) => ReactNode; onPick: (value: string) => void }) {
  const ctx = useSurfaceContext()
  const refs = useRef<(HTMLButtonElement | null)[]>([])
  const enabled = items.map((item, i) => (bool(item.disabled) ? -1 : i)).filter((i) => i >= 0)
  const selectedIndex = items.findIndex((item) => item.value === value && !bool(item.disabled))
  const [focusIndex, setFocusIndex] = useState<number | null>(null)
  const stop = focusIndex ?? (selectedIndex >= 0 ? selectedIndex : (enabled[0] ?? -1))
  const slide = useSlidingIndicator(true, `bar`, items.findIndex((item) => item.value === value), null, ctx.direction === `rtl`)
  const move = (from: number, key: string) => {
    if (!enabled.length) return
    const at = enabled.indexOf(from)
    const rtl = ctx.direction === `rtl`
    const forward = key === `ArrowDown` || (!vertical && key === (rtl ? `ArrowLeft` : `ArrowRight`))
    const back = key === `ArrowUp` || (!vertical && key === (rtl ? `ArrowRight` : `ArrowLeft`))
    let next: number | null = null
    if (forward) next = enabled[(at + 1) % enabled.length]
    else if (back) next = enabled[(at - 1 + enabled.length) % enabled.length]
    else if (key === `Home`) next = enabled[0]
    else if (key === `End`) next = enabled[enabled.length - 1]
    if (next === null || next === undefined) return false
    setFocusIndex(next)
    refs.current[next]?.focus()
    return true
  }
  return (
    <nav ref={slide.list as unknown as Ref<HTMLElement>} {...(rootProps as Record<string, unknown>)} dir={ctx.direction}>
      <div ref={slide.indicator} {...indicatorPart(part, `Segmented`, `item`)} />
      {items.map((item, i) => {
        const selected = item.value === value
        const disabled = bool(item.disabled)
        return (
          <button
            key={item.value}
            ref={(el) => {
              refs.current[i] = el
              slide.header(i)(el)
            }}
            type="button"
            {...(part(`item`, selected && `selected`, disabled && `disabled`, ...part.forced(`${part.domId}.item.${i}`)) as Record<string, string>)}
            disabled={disabled}
            tabIndex={i === stop ? 0 : -1}
            aria-current={selected ? `page` : undefined}
            aria-label={segmentedBadge(item.count) ? `${str(item.label) || item.value}, ${segmentedBadge(item.count)}` : item.label ? undefined : item.value}
            onFocus={() => setFocusIndex(i)}
            onKeyDown={(e) => {
              if (move(i, e.key)) e.preventDefault()
            }}
            onClick={() => onPick(item.value)}
          >
            {content(item, selected)}
          </button>
        )
      })}
    </nav>
  )
}

interface AccordionItem {
  title: string
  value: string
  count?: number
}

export function AccordionNative({ node, props, rootProps, emit, scope }: NativeProps) {
  const ctx = useSurfaceContext()
  const part = useParts(node, props)
  const items = objects<AccordionItem>(props.items)
  const multiple = props.type === `multiple`
  const raw = props.value
  const external = multiple ? (Array.isArray(raw) ? raw.map(String) : raw ? String(raw).split(`,`) : []) : str(raw)
  const [value, setBound] = useBoundState<string | string[]>(node, scope, `value`, external)
  const setValue = (next: string | string[]) => setBound(Array.isArray(next) ? (joinLike(raw, next) as string[]) : next)
  const body = items.map((item, i) => {
    const open = multiple ? asArray(value).includes(item.value) : value === item.value
    return (
      <AccordionPrimitive.Item key={item.value} value={item.value} {...(part.at(`item`, i, open && `open`) as Record<string, string>)}>
        <AccordionPrimitive.Header asChild>
          <div style={{ display: `flex` }}>
            <AccordionPrimitive.Trigger {...(part.at(`trigger`, i, open && `open`) as Record<string, string>)}>
              <span className="xui-accordion-title">
                {str(item.title)}
                {/* Round 2 §7: the count is its own muted part after the title. */}
                {item.count !== undefined ? <span {...(part.at(`count`, i) as Record<string, string>)}>{ctx.formatter.number(num(item.count))}</span> : null}
              </span>
              <BuiltinIcon slot="Accordion.trigger" size={16} />
            </AccordionPrimitive.Trigger>
          </div>
        </AccordionPrimitive.Header>
        <AccordionPrimitive.Content {...(part.at(`content`, i, open && `open`) as Record<string, string>)}>{node.children[i] ? <NodeView node={node.children[i]} /> : null}</AccordionPrimitive.Content>
      </AccordionPrimitive.Item>
    )
  })
  if (multiple) {
    return (
      <AccordionPrimitive.Root
        {...(rootProps as Record<string, unknown>)}
        type="multiple"
        value={asArray(value)}
        dir={ctx.direction}
        onValueChange={(next: string[]) => {
          setValue(next)
          void emit(`change`, { value: joinLike(raw, next) }, { value: joinLike(raw, next) })
        }}
      >
        {body}
      </AccordionPrimitive.Root>
    )
  }
  return (
    <AccordionPrimitive.Root
      {...(rootProps as Record<string, unknown>)}
      type="single"
      collapsible
      dir={ctx.direction}
      value={value as string}
      onValueChange={(next: string) => {
        setValue(next)
        void emit(`change`, { value: next }, { value: next })
      }}
    >
      {body}
    </AccordionPrimitive.Root>
  )
}

const asArray = (v: string | string[]): string[] => (Array.isArray(v) ? v : v ? v.split(`,`) : [])
