// VAPP-87 + round 1 (contract §3 Select = the combobox; a11y.json Select).
// A plain single Select is Radix's (arrows, type-ahead, Home/End built in).
// `searchable` and/or `multiple` is the COMBOBOX: a trigger
// (role=combobox, aria-expanded/controls) opening a listbox; with
// `searchable` the filter field keeps focus and drives the active option
// through aria-activedescendant, typing fires `search {query}` (150 ms
// debounce). Options come from the `options` prop (bindable: the host
// refills the bound path on `search`, the async source), or from the host's
// `optionSource(source, query)` when `source` names a host list. Local
// filtering applies only to inline, unbound options. `emptyText` (default
// `$string.noResults`) shows when nothing matches. #EXP-1629: a `row`
// `triggerVariant` is a Group row of parts (the label, a spacer, the
// `value` capped at `selectRowValueMaxWidth`, the `Select.chevron` glyph)
// whose popup hangs off the value (web/listbox.ts `selectPopupGeometry`);
// the value and the chevron sit in the `button` part (the IDE picker's ghost
// value button: its hover is theirs too); every popup opens at the top with
// the cursor on the first enabled option (a `multiple` one's on its first
// chosen; the search field focused when searchable) and fades its list's bottom
// while options sit below; an item's `hover` = the cursor, `selected` =
// chosen. A `description` is a muted hint: under a field trigger, in a
// row UNDER the label (the `labels` column; the value and chevron then sit
// in the trailing `control` column). An option's `trailing` reads on after
// its label in the popup row only (the trigger shows the label); `open`
// fires as the popup opens. #EXP-1765: a `pill` trigger is the field
// trigger content-sized, no label part (the label = its `aria-label`), the
// `Select.dropdown` glyph; its popup a hairline outside it, opened by the
// pointer with no cursor (the keyboard keeps it). `loading` fills the list
// with the Skeleton's rows (`<id>.skeleton`); a `mono` option sets its
// label in the mono type and its `trailing` as its own muted sans run
// (aria-hidden: the label alone names the option);
// `searchPlaceholder` hints the filter field; the `searchIcon` part sizes
// its glyph.
// #EXP-1764: a `triggerIcon` row leads its value with the chosen option's
// `icon` (the `valueIcon` part: the IDE Account row's agent mark, in the
// mark's own colour).
// #EXP-2625 (fixtures/select-picker.json; the rules = src/select-picker.ts):
// the search field shows past 8 options too; a `multiple` Select's
// `presets` are radio rows over the options (then the Menu's hairline
// `separator`), a checked one names the trigger; any option with `image`
// leads every row with a 20 px Avatar (`itemAvatar`); on a touch phone the
// popup is the Menu's bottom sheet (`useMenuSheet`), a `multiple` one with
// the full-width `done` Button.
// #EXP-2628: `title` = the phone sheet's title row (the Drawer's `title`);
// `createLabel` adds the `create` row after the options (fires `create
// {query}`; `selectCreateRow`), an option's `identifier` leads its label
// (the Menu's `identifier`), and the local filter is `selectOptionMatches`.

import { Fragment, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react"
import { createPortal } from "react-dom"
import { Popover as PopoverPrimitive, Select as SelectPrimitive } from "radix-ui"
import { nativeRecipeProps, resolveRecipe, selectAvatars, selectCreateRow, selectOptionMatches, selectPresetPress, selectPresetStates, selectReadOnly, selectShowsSearch, selectTriggerText, type SelectPreset, type SelectPickerOption, type UiNode } from "@exponential_app/eui"
import { useSurfaceContext } from "../context"
import { boundPath, propColor, insetPopupNudge, listMoreBelow, openingCursorIndex, revealOption, selectClearSize, selectItemJoins, selectLoadingNode, selectOpensWithoutCursor, selectPopupGeometry, selectSectionHeading, selectSectionOrder, valueAnchorOffsets } from "@exponential_app/eui/web"
import { DEBOUNCE_MS } from "../inputs"
import { FieldErrors, joinIds, useField } from "../form"
import { IconGlyph } from "../icons"
import { NodeView, useRootProps, type NativeProps } from "../node-view"
import { ButtonNative } from "./actions"
import { AvatarNative } from "./media"
import { useDragToDismiss, useMenuSheet } from "./overlays"
import { useBoundState } from "./bound"
import { useListNavigation } from "./listbox"
import { bool, BuiltinIcon, str, useParts, TextPart, objects } from "./shared"

export interface SelectOption {
  label: string
  /** #EXP-2625: the trigger's text once chosen (`Acme › Web`). */
  selectedLabel?: string
  value: string
  icon?: string
  disabled?: boolean
  /** #EXP-1629: reads on after the label in the popup row (`main · default`). */
  trailing?: string
  /** #EXP-1765: the label in the mono type, the `trailing` its own muted run. */
  mono?: boolean
  /** #EXP-1629: a muted second line under the label (the IDE picker's `Offline`). */
  description?: string
  /** #EXP-1629: the glyph's tint (`$color.<name>`, or the host's colour). */
  iconColor?: string
  /** #EXP-1629: a small muted run at the row's end (web's picker hint). */
  hint?: string
  /** #EXP-2161: the heading its run of options sits under (web's picker group). */
  section?: string
  /** #EXP-2625: the row's avatar picture (any `image` key = the avatar column). */
  image?: string
  /** #EXP-2628: a mono id leading the label (`EXP-12`); the search matches it. */
  identifier?: string
}

/** #EXP-2161: the `sectionHeading` over option `i` of the (section-ordered)
 *  `list`: web's picker group heading, never an option. */
const SectionHeading = ({ list, i, part }: { list: SelectOption[]; i: number; part: (name: string) => unknown }) => {
  const heading = selectSectionHeading(list, i)
  return heading === undefined ? null : <div {...(part(`sectionHeading`) as Record<string, string>)} role="presentation">{heading}</div>
}

/** #EXP-2625: the recipe props the presets' Menu `separator` (#EXP-2628:
 *  and an option's `identifier`) paint with. */
const MENU_PROPS = {}

/** #EXP-2628: an option's mono `identifier` leading its label (the Menu's
 *  `identifier` part and recipe; `at` = its dump id). */
const ItemIdentifier = ({ o, at, menuPart }: { o: SelectOption; at: string; menuPart: (name: string) => unknown }) =>
  str(o.identifier) ? <span {...(menuPart(`identifier`) as Record<string, string>)} data-xui-id={at}>{str(o.identifier)}</span> : null

/** #EXP-1629: an option's `trailing` after its label, one space apart (the
 *  item's own style); #EXP-1765: a `mono` option's is its own run instead. */
const trailingText = (o: SelectOption) => (str(o.trailing) && !bool(o.mono) ? ` ${str(o.trailing)}` : ``)

/** #EXP-1765: a `mono` option's `trailing` run (muted, the sans type, the item's gap apart). */
const TrailingRun = ({ o }: { o: SelectOption }) => (bool(o.mono) && str(o.trailing) ? <span className="xui-Select-trailing" aria-hidden="true">{str(o.trailing)}</span> : null)

// VAPP-146 (fixtures/interactions-round1.json `select`): `""` is an ordinary
// option value. Radix's Select.Item refuses it (Radix keeps `""` for "no
// value"), so an empty value crosses the Radix boundary as EMPTY and comes
// back as `""`; the one DOM place Radix writes an item value (the hidden
// native <select> inside a <form>) is set back to `""`, so the DOM stays
// the Solid painter's.
const EMPTY = `\u0000xui-empty`
const toRadix = (value: string): string => (value === `` ? EMPTY : value)
const fromRadix = (value: string): string => (value === EMPTY ? `` : value)

/** Keeps the hidden native <select>'s options free of `EMPTY`; a select
 *  mounted while the value is `""` gets the empty placeholder option first
 *  and keeps it (the Solid painter's `NativeSelect`; Radix only renders it
 *  for an uncontrolled value). */
function useNativeEmptyOption(root: HTMLElement | null, empty: boolean): void {
  const emptyNow = useRef(empty)
  emptyNow.current = empty
  useEffect(() => {
    if (!root || typeof MutationObserver === `undefined`) return
    const seen = new WeakSet<HTMLSelectElement>()
    const fix = () => {
      for (const select of Array.from(root.querySelectorAll<HTMLSelectElement>(`select[aria-hidden]`))) {
        if (!seen.has(select)) {
          seen.add(select)
          if (emptyNow.current) select.insertBefore(document.createElement(`option`), select.firstChild).setAttribute(`value`, ``)
        }
        for (const option of Array.from(select.options)) if (option.getAttribute(`value`) === EMPTY) option.setAttribute(`value`, ``)
      }
    }
    fix()
    const observer = new MutationObserver(fix)
    observer.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: [`value`] })
    return () => observer.disconnect()
  }, [root])
}

const asList = (raw: unknown): string[] => (Array.isArray(raw) ? raw.map(String) : raw === undefined || raw === null || raw === `` ? [] : String(raw).split(`,`))

export function SelectNative({ node, props, rootProps, emit, scope, domId }: NativeProps) {
  const part = useParts(node, props)
  const ctx = useSurfaceContext()
  const id = useId()
  const listId = `${id}-list`
  const multiple = bool(props.multiple)
  const placeholder = str(props.placeholder) || ctx.t(`choose`)
  const raw = props.value
  const rawIsArray = Array.isArray(raw)
  const [value, setValue] = useBoundState<string | string[]>(node, scope, `value`, multiple ? asList(raw) : str(raw))
  const triggerRef = useRef<HTMLButtonElement | null>(null)
  const f = useField({ node, domId, props, value, focusRef: triggerRef })
  const disabled = bool(props.disabled) || Boolean(f.form?.disabled)
  // #EXP-2625: `open` is bindable (a host opens it: a shortcut).
  const [open, setOpenBound] = useBoundState<boolean>(node, scope, `open`, bool(props.open))
  const setOpen = (next: boolean) => setOpenBound(next)
  const [cursor, setCursor] = useState<string | null>(null)
  const [query, setQuery] = useState(``)
  const source = str(props.source)
  const optionsBound = boundPath(node.props, `options`, scope) !== undefined
  const [sourced, setSourced] = useState<SelectOption[] | null>(null)
  // Every optionSource request is numbered; a response that is not the
  // latest one is dropped (an older query resolving last must not win).
  const request = useRef(0)
  const askSource = (q: string) => {
    if (!source || !ctx.host.optionSource) return
    const mine = ++request.current
    const r = ctx.host.optionSource(source, q)
    const take = (list: SelectOption[] | null | undefined) => {
      if (mine === request.current) setSourced(objects<SelectOption>(list))
    }
    if (r && typeof (r as Promise<SelectOption[]>).then === `function`) void (r as Promise<SelectOption[]>).then(take, () => undefined)
    else take(r as SelectOption[])
  }
  useEffect(
    () => () => {
      request.current++
    },
    []
  )
  const inline = objects<SelectOption>(props.options)
  // #EXP-2161: the unsectioned options first, then each section's run.
  const options = selectSectionOrder(sourced ?? inline)
  // #EXP-2625: the filter field shows past `SELECT_SEARCH_AFTER` options too;
  // #EXP-2628: a `createLabel` shows it (the create row reads its query).
  const searchable = selectShowsSearch(bool(props.searchable) || str(props.createLabel) !== ``, options.length)
  // #EXP-2625: the presets' hairline = the Menu's `separator` recipe;
  // #EXP-2628: an option's `identifier` = the Menu's `identifier`.
  const menuNode = useMemo(() => ({ ...node, component: `Menu`, recipe: undefined }), [node])
  const menuPart = useParts(menuNode, MENU_PROPS)
  // #EXP-2625: on a touch phone the popup is the Menu's bottom sheet.
  const sheet = useMenuSheet(node)
  const hasEmpty = options.some((o) => o.value === ``)
  const [plainRoot, setPlainRoot] = useState<HTMLDivElement | null>(null)
  useNativeEmptyOption(hasEmpty ? plainRoot : null, value === ``)
  const commit = (next: string | string[]) => {
    const out = multiple && !rawIsArray && typeof raw === `string` ? (next as string[]).join(`,`) : next
    setValue(next, out)
    f.change(out)
    f.touch()
    void emit(`change`, { value: out }, { value: out })
  }

  // #EXP-1629: `open` as the popup opens (the IDE picker's lazy fetch).
  useEffect(() => {
    if (open && !bool(props.readOnly)) void emit(`open`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open])

  // `search {query}` debounced; a host source answers the same query.
  useEffect(() => {
    if (!searchable || !open) return
    const t = setTimeout(() => {
      void emit(`search`, { query })
      askSource(query)
    }, DEBOUNCE_MS)
    return () => clearTimeout(t)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, open, searchable, source])
  useEffect(() => {
    if (!source || !ctx.host.optionSource || searchable) return
    askSource(``)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source, ctx.host, searchable])

  // #EXP-1629: a `row` trigger carries its label inside, leading.
  const row = str(props.triggerVariant) === `row`
  // #EXP-1765: a `pill` shows no label (it names the trigger) and no hint;
  // #EXP-1778: nor does a `button` (the same parts, an outline button);
  // #EXP-1629: nor an `inline` one (the same parts, no chrome).
  const pill = [`pill`, `button`, `inline`, `subtle`].includes(str(props.triggerVariant))
  const label = row || pill ? null : <TextPart part={part(`label`)} text={props.label} as="label" htmlFor={id} />
  const description = str(props.description)
  const described = row && description !== ``
  const rowLabel = !row ? null : described ? (
    <div {...(part(`labels`) as Record<string, string>)}>
      <TextPart part={part(`label`)} text={props.label} />
      <TextPart part={part(`description`)} text={description} id={`${id}-d`} />
    </div>
  ) : (
    <TextPart part={part(`label`)} text={props.label} />
  )
  const spacer = row && !described ? <span className="xui-Select-spacer" aria-hidden="true" /> : null
  // #EXP-1629: the row's value button lends its hover to what it holds.
  const [buttonHover, setButtonHover] = useState(false)
  const inButton = row && buttonHover && `hover`
  const button = (children: React.ReactNode) =>
    row ? (
      <span {...(part(`button`) as Record<string, string>)} onPointerEnter={() => setButtonHover(true)} onPointerLeave={() => setButtonHover(false)}>
        {children}
      </span>
    ) : (
      children
    )
  // #EXP-1764: `triggerIcon`: the chosen option's `icon` leads the row's value.
  const chosenIcon = ((row && bool(props.triggerIcon)) || [`button`, `subtle`].includes(str(props.triggerVariant))) && !multiple ? str(options.find((o) => o.value === str(value))?.icon) : ``
  const chosenTint = chosenIcon ? propColor(options.find((o) => o.value === str(value))?.iconColor) : undefined
  const hint: Hint = {
    end: (children) => (described ? <div {...(part(`control`) as Record<string, string>)}>{button(children)}</div> : button(children)),
    valueIcon: chosenIcon ? <IconGlyph icons={ctx.host.icons} name={chosenIcon} {...(part(`valueIcon`, inButton) as Record<string, string>)} style={chosenTint ? { color: chosenTint } : undefined} /> : null,
    field: row || pill ? null : <TextPart part={part(`description`)} text={description} id={`${id}-d`} />,
    describedBy: joinIds(!pill && description && `${id}-d`, f.describedBy),
    ariaLabel: pill ? str(props.label) || undefined : undefined,
  }
  const chevronSlot = row ? `Select.chevron` : pill ? `Select.dropdown` : `Select.trigger`
  // #EXP-1765: how the popup last opened (a pointer-opened pill has no cursor).
  const byPointer = useRef(false)
  const searchPlaceholder = str(props.searchPlaceholder) || ctx.t(`search`)
  const loading = bool(props.loading)
  const skeleton = useMemo(() => selectLoadingNode(node.id), [node.id])
  const triggerStates = (o: boolean) => [o && `open`, disabled && `disabled`, f.invalid && `invalid`] as const

  // #EXP-2668 (select-picker.json (13)): `readOnly` = the trigger's parts at
  // rest without the chevron: no hover, press or focus, never opens; static
  // text named `<label>: <text>`, its `description` the tooltip.
  if (bool(props.readOnly)) {
    const shown = selectReadOnly({
      multiple,
      options: options.map((o) => ({ value: o.value, label: str(o.label), ...(str(o.selectedLabel) ? { selectedLabel: str(o.selectedLabel) } : {}), disabled: bool(o.disabled) })) as SelectPickerOption[],
      value: Array.isArray(value) ? (value as string[]) : str(value) ? [str(value)] : [],
      presets: objects<SelectPreset>(props.presets),
      countLabel: str(props.countLabel) || null,
      placeholder: placeholder || null,
      label: str(props.label) || null,
    })
    const empty = shown.text === (placeholder || ``) && !options.some((o) => (Array.isArray(value) ? (value as string[]) : [str(value)]).includes(o.value))
    const textPart = (name: string) => part.with(name, { disabled: false }) as Record<string, string>
    return (
      <div {...(rootProps as Record<string, unknown>)}>
        {/* The field's label stays (aria-hidden: the name already holds it). */}
        {!row && !pill && str(props.label) ? <span {...(part(`label`) as Record<string, string>)} aria-hidden="true">{str(props.label)}</span> : null}
        <span {...(part(`trigger`) as Record<string, string>)} role="group" style={{ pointerEvents: `none`, cursor: `default` }} aria-label={shown.a11yName} title={str(props.description) || undefined} data-readonly="">
          {row && str(props.label) ? (
            <>
              <span {...(part(`label`) as Record<string, string>)} aria-hidden="true">{str(props.label)}</span>
              <span className="xui-Select-spacer" aria-hidden="true" />
            </>
          ) : null}
          {hint.valueIcon}
          <span {...textPart(empty ? `placeholder` : `value`)} aria-hidden="true">{shown.text}</span>
        </span>
      </div>
    )
  }

  if (!multiple && !searchable && !sheet) {
    const geometry = selectPopupGeometry(props, `--radix-select-trigger-width`)
    return (
      <PlainSelect {...{ node, props, rootProps, part, menuPart, id, options, value, commit, open, setOpen, cursor, setCursor, disabled, triggerRef, label, rowLabel, spacer, chevronSlot, source, placeholder, hasEmpty, setPlainRoot, triggerStates, geometry, hint, inButton, byPointer, loading, skeleton }} field={f} />
    )
  }

  return (
    <Combobox
      {...{ node, props, rootProps, part, menuPart, emit, id, listId, multiple, searchable, placeholder, options, value, commit, open, setOpen, query, setQuery, disabled, triggerRef, label, rowLabel, spacer, chevronSlot, source, hint, inButton, byPointer, loading, skeleton, searchPlaceholder, sheet }}
      localFilter={!optionsBound && !source}
      field={f}
    />
  )
}

/** A `description`: the row's `control` wrapper, the field's hint line, the trigger's describedby. */
interface Hint {
  end: (children: React.ReactNode) => React.ReactNode
  /** #EXP-1764: the chosen option's icon before the value (`triggerIcon`). */
  valueIcon: React.ReactNode
  field: React.ReactNode
  describedBy: string | undefined
  /** #EXP-1765: a pill's label names its trigger. */
  ariaLabel: string | undefined
}

interface PlainSelectProps {
  node: NativeProps[`node`]
  props: Record<string, unknown>
  rootProps: Record<string, unknown>
  part: ReturnType<typeof useParts>
  menuPart: ReturnType<typeof useParts>
  id: string
  options: SelectOption[]
  value: string | string[]
  commit: (next: string | string[]) => void
  open: boolean
  setOpen: (open: boolean) => void
  cursor: string | null
  setCursor: React.Dispatch<React.SetStateAction<string | null>>
  disabled: boolean
  triggerRef: { current: HTMLButtonElement | null }
  label: React.ReactNode
  rowLabel: React.ReactNode
  spacer: React.ReactNode
  hint: Hint
  chevronSlot: string
  source: string
  placeholder: string
  hasEmpty: boolean
  setPlainRoot: (el: HTMLDivElement | null) => void
  triggerStates: (o: boolean) => readonly (string | false)[]
  geometry: ReturnType<typeof selectPopupGeometry>
  inButton: string | false
  /** #EXP-1765: did the pointer open the popup (a pill then has no cursor)? */
  byPointer: { current: boolean }
  loading: boolean
  skeleton: NativeProps[`node`]
  field: ReturnType<typeof useField>
}

/** #EXP-1629: a pill popup lands where `placeInsetOverlay` says (the inset,
 *  the clamp, then whole px from the pill): Radix's popper takes no
 *  middleware and rounds its wrapper to device px, so the content moves
 *  (`translate`) from the wrapper onto that box each time Radix places it
 *  (and as the pill, the popup or the window moves or resizes: a move
 *  under a device px leaves Radix's wrapper where it was). */
function useInsetNudge(content: HTMLElement | null, trigger: { current: HTMLElement | null }, geometry: ReturnType<typeof selectPopupGeometry>): void {
  const { align, sideOffset, collisionPadding, inset } = geometry
  useLayoutEffect(() => {
    const wrapper = content?.closest<HTMLElement>(`[data-radix-popper-content-wrapper]`)
    if (!content || !wrapper || inset === undefined) return
    const apply = () => {
      const t = trigger.current
      // Radix parks an unplaced wrapper at translate(0, -200%).
      const n = t && !wrapper.style.transform.includes(`-200%`) ? insetPopupNudge(t, wrapper, { align, sideOffset, collisionPadding, inset }) : null
      content.style.translate = n && (n.x || n.y) ? `${n.x}px ${n.y}px` : ``
    }
    apply()
    const watch = new MutationObserver(apply)
    watch.observe(wrapper, { attributes: true, attributeFilter: [`style`] })
    const sized = typeof ResizeObserver === `undefined` ? null : new ResizeObserver(apply)
    sized?.observe(wrapper)
    if (trigger.current) sized?.observe(trigger.current)
    const win = wrapper.ownerDocument.defaultView
    win?.addEventListener(`scroll`, apply, { capture: true, passive: true })
    win?.addEventListener(`resize`, apply)
    return () => {
      watch.disconnect()
      sized?.disconnect()
      win?.removeEventListener(`scroll`, apply, { capture: true })
      win?.removeEventListener(`resize`, apply)
    }
  }, [content, trigger, align, sideOffset, collisionPadding, inset])
}

function PlainSelect({ node, props, rootProps, part, menuPart, id, options, value, commit, open, setOpen, cursor, setCursor, disabled, triggerRef, label, rowLabel, spacer, chevronSlot, source, placeholder, hasEmpty, setPlainRoot, triggerStates, geometry, hint, inButton, byPointer, loading, skeleton, field: f }: PlainSelectProps) {
  const ctx = useSurfaceContext()
  const chosen = options.find((o) => o.value === value)
  const chosenLabel = chosen ? str(chosen.selectedLabel) || str(chosen.label) : ``
  const valueRef = useRef<HTMLSpanElement | null>(null)
  const viewportRef = useRef<HTMLDivElement | null>(null)
  // #EXP-1629: Radix anchors its trigger: a row popup moves under the value.
  const [offsets, setOffsets] = useState({ sideOffset: geometry.sideOffset, alignOffset: geometry.alignOffset })
  // Radix focuses the chosen item once placed: a fresh opening takes the
  // first enabled one instead, at the top, until the person moves
  // (#EXP-1765: a pointer-opened pill's none: the content keeps focus).
  const fresh = useRef(false)
  const bare = useRef(false)
  const [moreBelow, setMoreBelow] = useState(false)
  const measure = () => setMoreBelow(listMoreBelow(viewportRef.current))
  useLayoutEffect(() => {
    if (open) measure()
  }, [open, options.length])
  const [content, setContent] = useState<HTMLDivElement | null>(null)
  useInsetNudge(content, triggerRef, geometry)
  return (
      <div ref={hasEmpty ? setPlainRoot : undefined} {...(rootProps as Record<string, unknown>)} data-source={source || undefined}>
        {label}
        <SelectPrimitive.Root
          // With an empty option the Select stays CONTROLLED through every
          // pick (`""` is Radix's controlled "no value": the placeholder
          // state, no item checked, the same DOM); a flip to `undefined`
          // and back would make Radix warn. Without one, an unset value
          // stays `undefined` (the hidden native <select> keeps its empty
          // placeholder option, as Solid's).
          value={hasEmpty ? (value as string) : (value as string) || undefined}
          // The option already holding the value fires nothing (Radix's rule;
          // `""` reads as Radix's "no value", so it is checked here).
          onValueChange={(v) => {
            const next = fromRadix(v)
            if (next !== value) commit(next)
          }} disabled={disabled} open={open} onOpenChange={(o) => {
            if (o) {
              fresh.current = true
              bare.current = selectOpensWithoutCursor(props, byPointer.current)
              const t = triggerRef.current
              const v = valueRef.current
              setOffsets(geometry.anchorValue && t && v ? valueAnchorOffsets(t, v, geometry.align, geometry.sideOffset, ctx.direction === `rtl`) : { sideOffset: geometry.sideOffset, alignOffset: geometry.alignOffset })
            }
            setOpen(o)
            if (!o) setCursor(null)
          }} name={str(props.name, node.id)} dir={ctx.direction}>
          <SelectPrimitive.Trigger ref={triggerRef} id={id} {...(part(`trigger`, ...triggerStates(open)) as Record<string, string>)} aria-invalid={f.invalid || undefined} aria-describedby={hint.describedBy} aria-label={hint.ariaLabel} onPointerDown={() => (byPointer.current = true)} onKeyDown={() => (byPointer.current = false)}>
            {rowLabel}
            {/* #EXP-1629: the chosen label is the `value` part, Radix's
                Select.Value's own span (it drops a className). */}
            {spacer}
            {hint.end(
              <>
                {hint.valueIcon}
                <span ref={valueRef}>{chosen ? <span {...(part.with(`value`, { disabled }, inButton) as Record<string, string>)} style={{ pointerEvents: `none` }}>{chosenLabel}</span> : <span {...(part.with(`placeholder`, { disabled }, inButton) as Record<string, string>)}>{placeholder}</span>}</span>
                <SelectPrimitive.Icon asChild>
                  <BuiltinIcon slot={chevronSlot} part={part(`chevron`, inButton)} />
                </SelectPrimitive.Icon>
              </>
            )}
          </SelectPrimitive.Trigger>
          <SelectPrimitive.Portal container={ctx.portal ?? undefined}>
            <SelectPrimitive.Content
              ref={setContent}
              {...(part(`content`, open && `open`) as Record<string, string>)}
              position="popper"
              align={geometry.align}
              sideOffset={offsets.sideOffset}
              alignOffset={offsets.alignOffset}
              collisionPadding={geometry.collisionPadding}
              data-xui-overlay="Select"
              style={{ minWidth: geometry.minWidth, width: geometry.width }}
              onFocus={(e) => {
                const t = e.target as HTMLElement
                if (!fresh.current || t.getAttribute(`role`) !== `option`) return
                const vp = viewportRef.current
                if (bare.current) {
                  ;(e.currentTarget as HTMLElement).focus({ preventScroll: true })
                  if (vp) vp.scrollTop = 0
                  return
                }
                const first = vp?.querySelector<HTMLElement>(`[role="option"]:not([data-disabled])`)
                if (first && first !== t) first.focus({ preventScroll: true })
                if (vp) vp.scrollTop = 0
              }}
              onKeyDownCapture={() => (fresh.current = false)}
              onPointerMoveCapture={() => (fresh.current = false)}
            >
              <div className="xui-Select-body">
              <SelectPrimitive.Viewport ref={viewportRef} onScroll={measure}>
                {loading ? <NodeView node={skeleton} /> : null}
                {!loading && options.length === 0 ? <div {...(part(`empty`) as Record<string, string>)}>{str(props.emptyText) || ctx.t(`noResults`)}</div> : null}
                {(loading ? [] : options).map((o, i) => (
                  <Fragment key={o.value}>
                  <SectionHeading list={options} i={i} part={part} />
                  {/* #EXP-1629: Radix focuses the cursor's item: that is `hover`. */}
                  <SelectPrimitive.Item value={toRadix(o.value)} disabled={bool(o.disabled)} {...(part(`item`, o.value === value && `selected`, bool(o.disabled) && `disabled`, o.value === cursor && `hover`) as Record<string, string>)} data-mono={bool(o.mono) ? `` : undefined} onFocus={() => setCursor(o.value)} onBlur={() => setCursor((c) => (c === o.value ? null : c))}>
                    {o.icon ? <span {...(part(`itemIcon`) as Record<string, string>)} style={propColor(o.iconColor) ? { color: propColor(o.iconColor) } : undefined}><IconGlyph icons={ctx.host.icons} name={o.icon} /></span> : null}
                    <ItemIdentifier o={o} at={`${part.domId}.itemIdentifier.${i}`} menuPart={menuPart} />
                    {str(o.description) ? (
                      <span {...(part(`itemText`) as Record<string, string>)}>
                        <span {...(part(`itemLabel`) as Record<string, string>)}><SelectPrimitive.ItemText>{str(o.label)}</SelectPrimitive.ItemText>{trailingText(o)}</span>
                        <span {...(part(`itemDescription`) as Record<string, string>)}>{str(o.description)}</span>
                      </span>
                    ) : trailingText(o) ? (
                      <span>
                        <SelectPrimitive.ItemText>{str(o.label)}</SelectPrimitive.ItemText>
                        {trailingText(o)}
                      </span>
                    ) : (
                      <SelectPrimitive.ItemText>{str(o.label)}</SelectPrimitive.ItemText>
                    )}
                    <TrailingRun o={o} />
                    {str(o.hint) ? <span {...(part(`itemHint`) as Record<string, string>)}>{str(o.hint)}</span> : null}
                    <SelectPrimitive.ItemIndicator {...(part(`check`) as Record<string, string>)} className={`${part(`check`).className as string} xui-Select-check`}>
                      <BuiltinIcon slot="Select.check" size={16} />
                    </SelectPrimitive.ItemIndicator>
                  </SelectPrimitive.Item>
                  </Fragment>
                ))}
              </SelectPrimitive.Viewport>
              {moreBelow ? <div {...(part(`fade`) as Record<string, string>)} aria-hidden="true" /> : null}
              </div>
            </SelectPrimitive.Content>
          </SelectPrimitive.Portal>
        </SelectPrimitive.Root>
        {hint.field}
        <FieldErrors part={part} field={f} />
      </div>
  )
}

interface ComboboxProps {
  node: NativeProps[`node`]
  props: Record<string, unknown>
  rootProps: Record<string, unknown>
  part: ReturnType<typeof useParts>
  menuPart: ReturnType<typeof useParts>
  emit: NativeProps[`emit`]
  id: string
  listId: string
  multiple: boolean
  searchable: boolean
  placeholder: string
  options: SelectOption[]
  value: string | string[]
  commit: (next: string | string[]) => void
  open: boolean
  setOpen: (open: boolean) => void
  query: string
  setQuery: (q: string) => void
  disabled: boolean
  triggerRef: { current: HTMLButtonElement | null }
  label: React.ReactNode
  rowLabel: React.ReactNode
  spacer: React.ReactNode
  hint: Hint
  chevronSlot: string
  source: string
  localFilter: boolean
  searchPlaceholder: string
  inButton: string | false
  /** #EXP-1765: did the pointer open the popup (a pill then has no cursor)? */
  byPointer: { current: boolean }
  loading: boolean
  skeleton: NativeProps[`node`]
  field: ReturnType<typeof useField>
  /** #EXP-2625: the Drawer parts while the popup is the phone sheet, else null. */
  sheet: ReturnType<typeof useMenuSheet>
}

/** #EXP-2625: an option row's 20 px avatar (`itemAvatar`): THE Avatar, size
 *  sm, the picture else the label's initials on its stable hue. */
function ItemAvatar({ id, name, src }: { id: string; name: string; src: string | null }) {
  const ctx = useSurfaceContext()
  const node = useMemo<UiNode>(() => ({ id, component: `Avatar`, props: {}, children: [] }), [id])
  const props = useMemo(() => (src ? { name, src, size: `sm` } : { name, size: `sm` }), [name, src])
  const rootProps = useRootProps(node, props)
  return <AvatarNative node={node} props={props} rootProps={{ ...rootProps, "aria-hidden": true, style: { width: 20, height: 20, flexShrink: 0 } }} theme={ctx.theme} mode={ctx.mode} tokens={ctx.theme.tokens} slots={{}} emit={() => undefined} scope="" domId={id} />
}

/** #EXP-2625: the sheet's `done`: THE default Button, full width, closing it. */
function SheetDone({ id, onPress }: { id: string; onPress: () => void }) {
  const ctx = useSurfaceContext()
  const node = useMemo<UiNode>(() => ({ id, component: `Button`, props: {}, children: [] }), [id])
  const props = useMemo(() => ({ label: ctx.t(`done`), variant: `default` }), [ctx])
  const rootProps = useRootProps(node, props)
  return <ButtonNative node={node} props={props} rootProps={{ ...rootProps, style: { alignSelf: `stretch`, flexShrink: 0 } }} theme={ctx.theme} mode={ctx.mode} tokens={ctx.theme.tokens} slots={{}} emit={(event) => (event === `press` ? onPress() : undefined)} scope="" domId={id} />
}

function Combobox({ sheet, props, rootProps, part, menuPart, emit, id, listId, multiple, searchable, placeholder, options, value, commit, open, setOpen, query, setQuery, disabled, triggerRef, label, rowLabel, spacer, chevronSlot, source, hint, inButton, byPointer, loading, skeleton, searchPlaceholder, localFilter, field }: ComboboxProps) {
  const ctx = useSurfaceContext()
  const selected = multiple ? (value as string[]) : value ? [value as string] : []
  const chosen = options.filter((o) => selected.includes(o.value))
  // #EXP-1765: while `loading` the list holds the skeleton, no option.
  // #EXP-2628: the local filter = `selectOptionMatches` (label, identifier, hint).
  const shown = useMemo(() => (loading ? [] : localFilter ? options.filter((o) => selectOptionMatches(o, query)) : options), [options, query, localFilter, loading])
  // #EXP-2625: a multiple Select's presets lead the list while the search
  // is empty (rows 0..P-1, then the options); a checked one names the pick.
  const presets = useMemo(() => (multiple ? objects<SelectPreset>(props.presets) : []), [multiple, props.presets])
  const presetRows = !query.trim() && !loading ? presets : []
  const presetStates = selectPresetStates(presetRows, options, selected)
  const P = presetRows.length
  // #EXP-2628: the create row follows the options (row P + shown.length).
  const createRow = loading ? null : selectCreateRow(str(props.createLabel), query, options)
  const C = P + shown.length
  const count = C + (createRow === null ? 0 : 1)
  const rowDisabled = (i: number) => (i < P ? presetStates[i]!.disabled : i >= C ? false : bool(shown[i - P]?.disabled))
  // #EXP-2625: a checked preset's label, else past one pick `countLabel`.
  const presetLabel = multiple && (presets.length || str(props.countLabel)) ? selectTriggerText(presets, options.map((o) => ({ value: o.value, label: str(o.label), ...(str(o.selectedLabel) ? { selectedLabel: str(o.selectedLabel) } : {}), disabled: bool(o.disabled) })), selected, str(props.countLabel) || null) : null
  // #EXP-2625: any option with `image` = every row leads with an avatar.
  const avatars = useMemo(() => {
    const column = selectAvatars(options)
    return new Map(options.map((o, i) => [o.value, column[i]!]))
  }, [options])
  const listRef = useRef<HTMLDivElement | null>(null)
  const searchRef = useRef<HTMLInputElement | null>(null)
  // #EXP-1765: a pill's search shows a CLEAR button while it holds text.
  const pill = str(props.triggerVariant) === `pill`
  const clear = pill ? selectClearSize(resolveRecipe(ctx.theme, { component: `Select`, part: `searchIcon`, props: nativeRecipeProps(`Select`, props, ctx.extensionDefs) }, ctx.mode).width) : null
  const pick = (i: number) => {
    if (i === C && createRow !== null) {
      // #EXP-2628: `create {query}`; a single Select closes.
      void emit(`create`, { query: query.trim() })
      if (!multiple) setOpen(false)
      return
    }
    if (i < P) {
      // #EXP-2625: the whole set (option order); the popup stays open.
      const next = selectPresetPress(presetRows[i]!, options)
      if (next) commit(next)
      return
    }
    const o = shown[i - P]
    if (!o || bool(o.disabled)) return
    if (multiple) commit(selected.includes(o.value) ? selected.filter((v) => v !== o.value) : [...selected, o.value])
    else {
      commit(o.value)
      setOpen(false)
    }
  }
  const nav = useListNavigation({ count, isDisabled: rowDisabled, labelOf: (i) => (i < P ? presetRows[i]!.label : i >= C ? str(createRow) : str(shown[i - P]?.label)), onPick: pick, typeahead: !searchable })
  useEffect(() => {
    if (open) nav.setActive(selectOpensWithoutCursor(props, byPointer.current) ? -1 : openingCursorIndex(count, rowDisabled, multiple ? (i) => (i < P ? presetStates[i]!.checked : i < C && selected.includes(shown[i - P]!.value)) : undefined))
    else setQuery(``)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open])
  useEffect(() => {
    if (!searchable || !open) return
    nav.setActive(Array.from({ length: count }, (_, i) => i).find((i) => !rowDisabled(i)) ?? -1)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query])
  const optionId = (i: number) => `${listId}-${i}`
  const activeId = nav.active >= 0 && nav.active < count ? optionId(nav.active) : undefined
  // #EXP-1629: the list (never the page) scrolls to the cursor.
  useEffect(() => {
    if (open && activeId) revealOption(listRef.current, listRef.current?.querySelector(`[id="${activeId}"]`))
  }, [activeId, open])
  const [moreBelow, setMoreBelow] = useState(false)
  const measure = () => setMoreBelow(listMoreBelow(listRef.current))
  useLayoutEffect(() => {
    if (open) measure()
  }, [open, count])
  const geometry = selectPopupGeometry(props, `--radix-popover-trigger-width`)
  const drag = useDragToDismiss(`bottom`, !!sheet, () => setOpen(false), ctx.reducedMotion)
  const [content, setContent] = useState<HTMLDivElement | null>(null)
  useInsetNudge(sheet ? null : content, triggerRef, geometry)
  const shownValue = <span>{presetLabel !== null || chosen.length ? <span {...(part.with(`value`, { disabled }, inButton) as Record<string, string>)}>{presetLabel ?? chosen.map((o) => str(o.selectedLabel) || str(o.label)).join(`, `)}</span> : <span {...(part.with(`placeholder`, { disabled }, inButton) as Record<string, string>)}>{placeholder}</span>}</span>
  return (
    <div {...(rootProps as Record<string, unknown>)} data-source={source || undefined}>
      {label}
      <PopoverPrimitive.Root open={open} onOpenChange={setOpen}>
        <PopoverPrimitive.Trigger
          ref={triggerRef}
          id={id}
          {...(part(`trigger`, open && `open`, disabled && `disabled`, field.invalid && `invalid`) as Record<string, string>)}
          disabled={disabled}
          role="combobox"
          aria-haspopup="listbox"
          aria-expanded={open}
          aria-controls={open ? listId : undefined}
          aria-invalid={field.invalid || undefined}
          aria-describedby={hint.describedBy}
          aria-label={hint.ariaLabel}
          onPointerDown={() => (byPointer.current = true)}
          onKeyDown={(e) => {
            byPointer.current = false
            if (!open && (e.key === `ArrowDown` || e.key === `ArrowUp`)) {
              e.preventDefault()
              setOpen(true)
            }
          }}
        >
          {rowLabel}
          {spacer}
          {hint.end(
            <>
              {hint.valueIcon}
              {geometry.anchorValue ? <PopoverPrimitive.Anchor asChild>{shownValue}</PopoverPrimitive.Anchor> : shownValue}
              <BuiltinIcon slot={chevronSlot} part={part(`chevron`, inButton)} />
            </>
          )}
        </PopoverPrimitive.Trigger>
        {sheet && open ? createPortal(<div data-state="open" {...(sheet(`overlay`, `open`) as Record<string, string>)} data-xui-overlay-backdrop="Select" style={{ pointerEvents: `auto` }} aria-hidden="true" />, ctx.portal ?? document.body) : null}
        <PopoverPrimitive.Portal container={ctx.portal ?? undefined}>
          <PopoverPrimitive.Content
            ref={(el: HTMLDivElement | null) => {
              setContent(el)
              drag.panel.current = el
            }}
            {...((sheet ? sheet(`content`, open && `open`) : part(`content`, open && `open`)) as Record<string, string>)}
            dir={ctx.direction}
            {...(sheet ? { side: `bottom` as const, align: `start` as const, avoidCollisions: false, "data-xui-sheet": `` } : { align: geometry.align, sideOffset: geometry.sideOffset, alignOffset: geometry.alignOffset, collisionPadding: geometry.collisionPadding, style: { minWidth: geometry.minWidth, width: geometry.width } })}
            data-xui-overlay="Select"
            onOpenAutoFocus={(e) => {
              if (!searchable) {
                e.preventDefault()
                listRef.current?.focus()
              }
            }}
          >
            {sheet ? <div {...(sheet(`handle`) as Record<string, string>)} aria-hidden="true" {...drag.handlers} /> : null}
            {/* #EXP-2628: the sheet's title row (the Drawer's `title`); never the popover's. */}
            {sheet && str(props.title) ? <div {...(sheet(`title`) as Record<string, string>)} data-xui-id={`${part.domId}.title`} role="heading" aria-level={2}>{str(props.title)}</div> : null}
            {searchable ? (
              // #EXP-1629: the `search` part is the whole box (glyph + field, one hairline).
              <div {...(part(`search`) as Record<string, string>)} className={`${part(`search`).className as string} xui-Select-searchbox`}>
                <BuiltinIcon slot="Select.search" part={part(`searchIcon`)} />
                <input
                  ref={searchRef}
                  className="xui-Select-searchfield"
                  role="combobox"
                  aria-expanded
                  aria-controls={listId}
                  aria-activedescendant={activeId}
                  aria-autocomplete="list"
                  placeholder={searchPlaceholder}
                  aria-label={ctx.t(`search`)}
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={nav.onKeyDown}
                />
                {clear && query ? (
                  <button
                    type="button"
                    className="xui-Select-clear"
                    aria-label={ctx.t(`clearSearch`)}
                    style={{ width: clear.box, height: clear.box }}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => {
                      setQuery(``)
                      searchRef.current?.focus()
                    }}
                  >
                    <BuiltinIcon slot="Select.clear" size={clear.glyph} />
                  </button>
                ) : null}
              </div>
            ) : null}
            <div className="xui-Select-body">
            <div
              ref={listRef}
              onScroll={measure}
              id={listId}
              role="listbox"
              tabIndex={searchable ? -1 : 0}
              aria-multiselectable={multiple || undefined}
              aria-activedescendant={searchable ? undefined : activeId}
              aria-labelledby={id}
              className="xui-Select-listbox"
              onKeyDown={searchable ? undefined : nav.onKeyDown}
            >
              {presetRows.map((preset, k) => {
                const { checked, disabled: off } = presetStates[k]!
                return (
                  <div
                    key={`preset${k}`}
                    id={optionId(k)}
                    role="option"
                    aria-selected={checked}
                    aria-disabled={off || undefined}
                    data-active={k === nav.active ? `` : undefined}
                    data-preset=""
                    {...(part.at(`item`, `preset${k}`, checked && `selected`, off && `disabled`, k === nav.active && `hover`) as Record<string, string>)}
                    onPointerMove={() => nav.setActive(k)}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => pick(k)}
                  >
                    {str(preset.icon) ? <span {...(part(`itemIcon`) as Record<string, string>)}><IconGlyph icons={ctx.host.icons} name={str(preset.icon)} /></span> : null}
                    <span>{str(preset.label)}</span>
                    {checked ? (
                      <span {...(part(`check`) as Record<string, string>)} className={`${part(`check`).className as string} xui-Select-check`}>
                        <BuiltinIcon slot="Select.check" size={16} />
                      </span>
                    ) : null}
                  </div>
                )
              })}
              {P ? <div {...(menuPart(`separator`) as Record<string, string>)} role="separator" data-xui-id={`${part.domId}.separator`} /> : null}
              {loading ? <NodeView node={skeleton} /> : shown.length === 0 && createRow === null ? <div {...(part(`empty`) as Record<string, string>)}>{str(props.emptyText) || ctx.t(`noResults`)}</div> : null}
              {shown.map((o, i) => {
                const isSel = selected.includes(o.value)
                const isActive = P + i === nav.active
                const avatar = avatars.get(o.value)
                return (
                  <Fragment key={o.value}>
                  <SectionHeading list={shown} i={i} part={part} />
                  <div
                    id={optionId(P + i)}
                    role="option"
                    aria-selected={isSel}
                    aria-disabled={bool(o.disabled) || undefined}
                    data-active={isActive ? `` : undefined}
                    {...(part.with(`item`, selectItemJoins(multiple, shown.length, (j) => selected.includes(shown[j]!.value), i, (j) => selectSectionHeading(shown, j) !== undefined), isSel && `selected`, bool(o.disabled) && `disabled`, isActive && `hover`) as Record<string, string>)}
                    data-mono={bool(o.mono) ? `` : undefined}
                    onPointerMove={() => nav.setActive(P + i)}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => pick(P + i)}
                  >
                    {avatar?.avatar ? <ItemAvatar id={`${part.domId}.itemAvatar.${options.indexOf(o)}`} name={str(o.label)} src={avatar.src} /> : o.icon ? <span {...(part(`itemIcon`) as Record<string, string>)} style={propColor(o.iconColor) ? { color: propColor(o.iconColor) } : undefined}><IconGlyph icons={ctx.host.icons} name={o.icon} /></span> : null}
                    <ItemIdentifier o={o} at={`${part.domId}.itemIdentifier.${options.indexOf(o)}`} menuPart={menuPart} />
                    {str(o.description) ? (
                      <span {...(part(`itemText`) as Record<string, string>)}>
                        <span {...(part(`itemLabel`) as Record<string, string>)}>{str(o.label)}{trailingText(o)}</span>
                        <span {...(part(`itemDescription`) as Record<string, string>)}>{str(o.description)}</span>
                      </span>
                    ) : (
                      <span>{str(o.label)}{trailingText(o)}</span>
                    )}
                    <TrailingRun o={o} />
                    {str(o.hint) ? <span {...(part(`itemHint`) as Record<string, string>)}>{str(o.hint)}</span> : null}
                    {isSel ? (
                      <span {...(part(`check`) as Record<string, string>)} className={`${part(`check`).className as string} xui-Select-check`}>
                        <BuiltinIcon slot="Select.check" size={16} />
                      </span>
                    ) : null}
                  </div>
                  </Fragment>
                )
              })}
              {createRow !== null ? (
                <div
                  id={optionId(C)}
                  role="option"
                  aria-selected={false}
                  data-active={C === nav.active ? `` : undefined}
                  data-create=""
                  {...(part.at(`item`, `create`, C === nav.active && `hover`) as Record<string, string>)}
                  onPointerMove={() => nav.setActive(C)}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => pick(C)}
                >
                  <BuiltinIcon slot="Select.create" part={part(`itemIcon`)} />
                  <span>{createRow}</span>
                </div>
              ) : null}
            </div>
            {moreBelow ? <div {...(part(`fade`) as Record<string, string>)} aria-hidden="true" /> : null}
            </div>
            {sheet && multiple ? <SheetDone id={`${part.domId}.done`} onPress={() => setOpen(false)} /> : null}
          </PopoverPrimitive.Content>
        </PopoverPrimitive.Portal>
      </PopoverPrimitive.Root>
      {hint.field}
      <FieldErrors part={part} field={field} />
    </div>
  )
}
